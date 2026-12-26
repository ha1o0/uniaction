pub mod models;
pub mod db;
pub mod secrets;
pub mod providers;
pub mod projects;
pub mod pipelines;
pub mod agent_server;
pub mod runner;
pub mod artifacts;
pub mod local;
pub mod notifications;
pub mod deploy;
pub mod server;
pub mod mcp;
pub mod process;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod pipeline_tests;
#[cfg(test)]
mod runner_tests;
#[cfg(test)]
mod agent_tests;
use models::*;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{Arc, Mutex}, collections::HashMap};

pub struct Core {
    pub db: db::Db,
    pub secrets: secrets::Secrets,
    pub client: reqwest::Client,
    pub root: PathBuf,
    pub processes: Mutex<HashMap<String,process::ProcessControl>>,
    pub cancelled: Mutex<std::collections::HashSet<String>>,
    pub local_start: tokio::sync::Mutex<()>,
    pub deploy_lock:tokio::sync::Mutex<()>,
    pub server:tokio::sync::Mutex<Option<server::ServerHandle>>,
    pub agent_server:tokio::sync::Mutex<Option<agent_server::AgentServerHandle>>,
    pub pipeline_lock:tokio::sync::Mutex<()>,
    pub server_port:std::sync::atomic::AtomicU16,
    pub approval_lock:tokio::sync::Mutex<()>,
    pub refreshing: tokio::sync::Mutex<()>,
    pub project_loading: tokio::sync::Mutex<()>,
    pub api_locks: Mutex<HashMap<String,Arc<tokio::sync::Mutex<()>>>>,
    pub api_cooldowns: Mutex<HashMap<String,i64>>,
    pub api_backoff: Mutex<HashMap<String,u32>>,
    pub api_last_request: Mutex<HashMap<String,tokio::time::Instant>>,
    pub api_etags: Mutex<HashMap<String,String>>,
    pub event_sender: tokio::sync::broadcast::Sender<Value>,
}
impl Core {
    pub fn open(root: PathBuf) -> Result<Arc<Self>> {
        std::fs::create_dir_all(root.join("artifacts")).map_err(|e| e.to_string())?;
        let db = db::Db::open(&root.join("uniaction.sqlite3"))?;
        let persisted_cooldowns: HashMap<String,i64> = std::fs::read_to_string(root.join("rate_limits.json")).ok().and_then(|s|serde_json::from_str(&s).ok()).unwrap_or_default();
        let now_ts = chrono::Utc::now().timestamp();
        let active_cooldowns = persisted_cooldowns.into_iter().filter(|(_,v)|*v>now_ts).collect();
        let core=Arc::new(Self {
            db, root, secrets: secrets::Secrets::new(),
            project_loading: tokio::sync::Mutex::new(()),
            api_locks: Mutex::new(HashMap::new()),
            api_cooldowns: Mutex::new(active_cooldowns),
            api_backoff: Mutex::new(HashMap::new()),
            api_last_request: Mutex::new(HashMap::new()),
            api_etags: Mutex::new(HashMap::new()),
            client: reqwest::Client::builder().user_agent("Uniaction/0.1.0").redirect(reqwest::redirect::Policy::none()).timeout(std::time::Duration::from_secs(120)).build().map_err(|e|e.to_string())?,
            processes: Mutex::new(HashMap::new()), refreshing: tokio::sync::Mutex::new(()),
            cancelled:Mutex::new(std::collections::HashSet::new()),local_start:tokio::sync::Mutex::new(()),
            deploy_lock:tokio::sync::Mutex::new(()),
            server:tokio::sync::Mutex::new(None),agent_server:tokio::sync::Mutex::new(None),pipeline_lock:tokio::sync::Mutex::new(()),server_port:std::sync::atomic::AtomicU16::new(19421),approval_lock:tokio::sync::Mutex::new(()),
            event_sender: tokio::sync::broadcast::channel(128).0,
        });
        for run in core.db.all("build_runs")? {
            if text(&run,"sourceType")=="local" && ["running","queued"].contains(&text(&run,"status")) {
                let mut run=run; run["status"]=json!("cancelled"); core.db.put("build_runs",&run)?;
            }
        }
        for mut approval in core.db.all("approvals")? {if approval["status"]=="approved"{approval["status"]=json!("failed");approval["result"]=json!("程序退出时操作结果未知，请核对外部状态后重新发起");core.db.put("approvals",&approval)?;}}
        for mut deployment in core.db.all("deployments")?{if deployment["status"]=="running"{deployment["status"]=json!("failed");deployment["output"]=json!("程序中断，请核对目标状态后重新部署");core.db.put("deployments",&deployment)?;}}
        // Warm only known credential references; no secret is ever returned to the renderer.
        for account in core.db.all("accounts")? { let _=core.secrets.get(text(&account,"secretRef")); }
        Ok(core)
    }
    pub fn event(&self,kind:&str,level:&str,title:&str,detail:&str,run_id:Option<&str>) -> Result<()> {
        let e=json!({"id":id(),"kind":kind,"level":level,"title":self.secrets.redact(title),"detail":self.secrets.redact(detail),"createdAt":now(),"runId":run_id});
        self.db.put("events",&e)?;
        let _=self.event_sender.send(e);
        Ok(())
    }
    pub fn snapshot(&self)->Result<Value> {
        let mut approvals=self.db.all("approvals")?;
        for item in &mut approvals { if let Some(o)=item.as_object_mut(){o.remove("args");o.remove("bindings");o.remove("requestKey");} }
        Ok(json!({"accounts":self.db.all("accounts")?,"projects":self.db.all("projects")?,"runs":self.db.all("build_runs")?,"artifacts":self.db.all("artifacts")?,"localTasks":self.db.all("local_tasks")?,"targets":self.db.all("deploy_targets")?,"deployments":self.db.all("deployments")?,"notificationRules":self.db.all("notification_rules")?,"events":self.db.all("events")?,"approvals":approvals,"preferences":self.db.need("preferences","default")?,"pipelines":self.pipeline_snapshot()?}))
    }
    pub fn start_background(self:&Arc<Self>){
        self.start_notifications();let core=self.clone();
        tokio::spawn(async move{loop {
            if let Err(e)=core.sync_server().await{let _=core.event("system","error","本机服务启动失败",&e,None);}
            if let Err(e)=core.sync_agent_server().await{let _=core.event("system","error","执行器监听启动失败",&e,None);}
            if !core.db.all("accounts").unwrap_or_default().is_empty(){let _=core.refresh_inner(true).await;}
            let _=core.reconcile_pipelines().await;
            let interval=core.db.need("preferences","default").ok().and_then(|v|v["pollIntervalSeconds"].as_u64()).unwrap_or(60).clamp(30,3600);
            tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        }});
    }
    pub fn dispatch<'a>(self:&'a Arc<Self>,op:&'a str,args:Value)->std::pin::Pin<Box<dyn std::future::Future<Output=Result<Value>>+Send+'a>> {
        Box::pin(async move {self.handle(op,args).await.map_err(|e|self.secrets.redact(&e))})
    }
    async fn handle(self:&Arc<Self>,op:&str,a:Value)->Result<Value> {
        match op {
            "snapshot"=>self.snapshot(),
            "refresh"=>self.refresh().await,
            "save_account"=>self.save_account(&a["input"]).await,
            "remove_account"=>{let _guard=self.project_loading.lock().await;let account=self.db.need("accounts",required(&a,"id")?)?;self.secrets.remove(text(&account,"secretRef"))?;self.clear_account_rate_state(text(&account,"id"));self.db.delete("accounts",text(&account,"id"))?;Ok(Value::Null)},
            "check_account"=>self.check_account(required(&a,"accountId")?).await,
            "discover_projects"=>self.discover_projects(required(&a,"accountId")?).await,
            "project_page"=>self.project_page(&a).await,
            "set_project_enabled"=>{let mut p=self.db.need("projects",required(&a,"id")?)?;p["enabled"]=json!(a["enabled"].as_bool().unwrap_or(false));self.db.put("projects",&p)?;Ok(Value::Null)},
            "list_runs"=>self.list_runs(required(&a,"projectId")?).await,
            "list_workflows"=>self.list_workflows(required(&a,"projectId")?).await,
            "trigger"=>self.trigger(&a).await,
            "run_action"=>self.run_action(&a).await,
            "fetch_run_details"=>self.fetch_run_details(required(&a,"runId")?).await,
            "logs"=>self.db.logs(required(&a,"runId")?,a["after"].as_i64().unwrap_or(0),a["limit"].as_i64().unwrap_or(1000)),
            "download_artifact"=>self.download_artifact(required(&a,"id")?).await,
            "import_artifact"=>self.register_artifact(std::path::Path::new(required(&a,"path")?),None).await,
            "save_local_task"=>self.save_local_task(&a["task"]),
            "remove_local_task"=>{let id=required(&a,"id")?;check(!self.db.all("build_runs")?.iter().any(|r|text(r,"localTaskId")==id && text(r,"status")=="running"),"请先停止正在运行的本地构建")?;self.db.delete("local_tasks",id)?;Ok(Value::Null)},
            "start_local_task"=>self.start_local_task(required(&a,"id")?).await,
            "publish_release"=>self.publish_release(&a["input"]).await,
            "save_target"=>self.save_target(&a["target"]),
            "remove_target"=>{self.db.delete("deploy_targets",required(&a,"id")?)?;Ok(Value::Null)},
            "deploy"=>self.deploy(required(&a,"artifactId")?,required(&a,"targetId")?,a["confirmed"]==true).await,
            "clear_artifact_cache"=>self.clear_artifact_cache(required(&a,"id")?).await,
            "resolve_approval"=>self.resolve_approval(required(&a,"id")?,a["approve"]==true).await,
            "connection_config"=>self.connection_config(required(&a,"kind")?),
            "reveal"=>{let path=std::path::PathBuf::from(required(&a,"path")?).canonicalize().map_err(|_|"文件不存在")?;check(self.db.all("artifacts")?.iter().any(|v|v["localPath"].as_str().and_then(|p|std::path::Path::new(p).canonicalize().ok()).is_some_and(|p|p==path)),"仅允许打开已登记的产物目录")?;open::that(path.parent().ok_or("文件路径错误")?).map_err(|e|e.to_string())?;Ok(Value::Null)},
            "save_notification_rule"=>self.save_notification_rule(&a["rule"]),
            "save_build_profile"=>self.save_build_profile(&a["profile"]),
            "remove_build_profile"=>{self.db.delete("build_profiles",required(&a,"id")?)?;Ok(Value::Null)},
            "register_build_runner"=>self.register_build_runner(&a["runner"]),
            "update_build_runner"=>self.update_build_runner(required(&a,"id")?,a["disabled"]==true),
            "remove_build_runner"=>{self.db.delete("build_runners",required(&a,"id")?)?;Ok(Value::Null)},
            "create_pipeline_plan"=>self.create_pipeline_plan(&a["plan"]).await,
            "pipeline_detail"=>self.pipeline_detail(required(&a,"id")?),
            "pipeline_action"=>self.pipeline_action(required(&a,"id")?,required(&a,"action")?).await,
            "retry_pipeline_job"=>self.retry_pipeline_job(required(&a,"runId")?,required(&a,"jobId")?),
            "pipeline_logs"=>self.db.pipeline_logs(required(&a,"jobId")?,a["attempt"].as_i64().unwrap_or(1),a["after"].as_i64().unwrap_or(0),a["limit"].as_i64().unwrap_or(1000)),
            "agent_server_status"=>self.agent_server_status(),
            "remove_notification_rule"=>{let rule=self.db.need("notification_rules",required(&a,"id")?)?;if !text(&rule,"secretRef").is_empty(){self.secrets.remove(text(&rule,"secretRef"))?;}self.db.delete("notification_rules",text(&rule,"id"))?;Ok(Value::Null)},
            "save_preferences"=>{
                let mut p=a["preferences"].clone();p["id"]=json!("default");
                check(["light","dark","catppuccin","tokyo","nord","gruvbox"].contains(&text(&p,"theme")),"无效主题")?;
                check((30..=3600).contains(&p["pollIntervalSeconds"].as_i64().unwrap_or(0)),"轮询间隔须为 30–3600 秒")?;
                if let Some(port)=p.get("agentLanPort").and_then(Value::as_i64){check((1024..=65535).contains(&port),"执行器监听端口须为 1024–65535")?;}
                let previous=self.db.need("preferences","default")?;
                self.db.put("preferences",&p)?;
                if let Err(e)=self.sync_server().await{self.db.put("preferences",&previous)?;return Err(e);}
                if let Err(e)=self.sync_agent_server().await{self.db.put("preferences",&previous)?;let _=self.sync_server().await;return Err(e);}
                Ok(p)
            },
            _=>Err(format!("未知操作：{op}")),
        }
    }
}
