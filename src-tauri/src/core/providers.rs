use super::{models::*, Core};
use reqwest::{Method, Response};
use serde_json::{json, Value};
use std::{io::Read, sync::Arc};
use base64::Engine;

fn segment(value:&str)->String { url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>().replace('+',"%20") }
fn repo_path(project:&Value)->String { text(project,"fullName").split('/').map(segment).collect::<Vec<_>>().join("/") }
fn project_id(account:&Value,external:&str)->String {format!("{}:{external}",text(account,"id"))}
pub fn base_url(provider:&str,raw:&str)->Result<String> {
    let mut url=url::Url::parse(raw.trim().trim_end_matches('/')).map_err(|_|"实例地址格式错误".to_string())?;
    check(["https","http"].contains(&url.scheme()) && url.host_str().is_some(),"实例地址必须使用 HTTP(S)")?;
    check(url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none(),"实例地址不能含凭据、查询参数或片段")?;
    if provider=="github" {
        if [Some("github.com"),Some("www.github.com")].contains(&url.host_str()) {return Ok("https://api.github.com".into());}
        if url.host_str()!=Some("api.github.com") && (url.path()=="/" || url.path().is_empty()) {url.set_path("/api/v3");}
    }
    Ok(url.to_string().trim_end_matches('/').into())
}
impl Core {
    pub fn provider_url(&self,account:&Value,path:&str)->String {
        let base=text(account,"baseUrl").trim_end_matches('/');
        if text(account,"provider")=="gitlab" {format!("{base}/api/v4/{}",path.trim_start_matches('/'))} else {format!("{base}/{}",path.trim_start_matches('/'))}
    }
    pub async fn api(&self,account:&Value,method:Method,path:&str,body:Option<Value>)->Result<Response> {
        let url=self.provider_url(account,path);
        let token=self.secrets.get(required(account,"secretRef")?)?;
        let mut request=self.client.request(method.clone(),url).header("Accept","application/json");
        request=match text(account,"provider") {
            "jenkins"=>request.basic_auth(text(account,"username"),Some(&token)),
            "gitlab"=>request.header("PRIVATE-TOKEN",&token),
            _=>request.bearer_auth(&token).header("X-GitHub-Api-Version","2022-11-28"),
        };
        if let Some(body)=body {request=request.json(&body);}
        let response=request.send().await.map_err(|e|format!("无法连接实例：{}",if e.is_timeout(){"请求超时"}else{"网络或证书错误"}))?;
        if response.status().is_success() || response.status().is_redirection() {return Ok(response);}
        Err(match response.status().as_u16() {
            401=>"401：凭据失效或用户名错误".into(),403=>"403：权限不足或 API 频率限制，请检查令牌授权".into(),404=>"404：资源不存在或无访问权限".into(),429=>"429：请求过于频繁，请稍后重试".into(),code=>format!("上游 API 返回 {code}"),
        })
    }
    async fn api_json(&self,a:&Value,path:&str)->Result<Value> { self.api(a,Method::GET,path,None).await?.json().await.map_err(|_|"上游返回非预期 JSON".into()) }
    async fn who(&self,a:&Value)->Result<Value> {
        let path=match text(a,"provider") {"github"|"gitlab"=>"user","jenkins"=>"whoAmI/api/json",_=>return Err("当前支持 GitHub、GitLab 和 Jenkins".into())};
        let user=self.api_json(a,path).await?;
        if text(a,"provider")=="jenkins" {check(user["authenticated"].as_bool().unwrap_or(false),"Jenkins 未通过认证")?;} else {check(user["id"].is_number() || user["id"].is_string(),"实例未返回有效账号")?;}
        Ok(user)
    }
    pub async fn save_account(&self,input:&Value)->Result<Value> {
        let provider=required(input,"provider")?;
        check(["github","gitlab","jenkins"].contains(&provider),"暂不支持该平台")?;
        let old=if text(input,"id").is_empty(){None}else{Some(self.db.need("accounts",text(input,"id"))?)};
        if let Some(old)=&old { check(text(old,"provider")==provider,"已有账号不能切换平台，请新增账号")?; }
        let account_id=old.as_ref().map(|v|text(v,"id").to_string()).unwrap_or_else(id);
        let secret_ref=format!("account:{account_id}");
        let previous=self.secrets.get(&secret_ref).ok();
        let token=if text(input,"token").is_empty(){previous.clone().ok_or("请填写访问令牌")?}else{required(input,"token")?.into()};
        let mut a=json!({"id":account_id,"provider":provider,"name":required(input,"name")?,"baseUrl":base_url(provider,required(input,"baseUrl")?)?,"username":text(input,"username"),"authType":if provider=="jenkins"{"basic_token"}else{"pat"},"secretRef":secret_ref,"status":"healthy","lastCheckedAt":now()});
        if provider=="jenkins" {required(&a,"username")?;}
        self.secrets.set(&secret_ref,&token)?;
        let user=match self.who(&a).await {
            Ok(u)=>u,
            Err(e)=>{ if let Some(previous)=previous {self.secrets.set(&secret_ref,&previous)?;}else{self.secrets.remove(&secret_ref)?;} return Err(e); }
        };
        if provider!="jenkins" {a["username"]=json!(user["login"].as_str().or(user["username"].as_str()).unwrap_or(""));}
        a["avatarUrl"]=user["avatar_url"].clone();
        self.db.put("accounts",&a)?;
        self.event("account","success","账号连接成功",text(&a,"name"),None)?;
        Ok(a)
    }
    pub async fn check_account(&self,account_id:&str)->Result<Value> {
        let mut a=self.db.need("accounts",account_id)?;
        let result=self.who(&a).await;
        a["lastCheckedAt"]=json!(now());
        a["status"]=json!(match &result {Ok(_)=>"healthy",Err(e) if e.starts_with("401")=>"expired",Err(e) if e.starts_with("403")=>"unauthorized",_=>"unreachable"});
        self.db.put("accounts",&a)?;
        result.map(|_|a)
    }
    pub async fn discover_projects(&self,account_id:&str)->Result<Value> {
        let a=self.db.need("accounts",account_id)?;
        let mut output=vec![];
        match text(&a,"provider") {
            "github"|"gitlab"=>{
                for page in 1..=20 {
                    let path=if text(&a,"provider")=="github" {format!("user/repos?per_page=100&page={page}&sort=updated&affiliation=owner,collaborator,organization_member")}else{format!("projects?membership=true&per_page=100&page={page}&order_by=last_activity_at")};
                    let data=self.api_json(&a,&path).await?;
                    let items=data.as_array().ok_or("仓库列表格式错误")?;
                    for item in items {
                        let external=item["id"].as_str().map(str::to_string).unwrap_or_else(||item["id"].to_string());
                        let pid=project_id(&a,&external);
                        let old=self.db.get("projects",&pid)?;
                        let p=json!({"id":pid,"accountId":account_id,"externalId":external,"fullName":item["full_name"].as_str().or(item["path_with_namespace"].as_str()).unwrap_or(""),"defaultBranch":item["default_branch"].as_str().unwrap_or("main"),"enabled":old.as_ref().and_then(|v|v["enabled"].as_bool()).unwrap_or(false),"groupTag":old.as_ref().map(|v|text(v,"groupTag")).unwrap_or(""),"webUrl":item["html_url"].as_str().or(item["web_url"].as_str()).unwrap_or("")});
                        self.db.put("projects",&p)?;output.push(p);
                    }
                    if items.len()<100 {break;}
                    if page==20 {self.event("system","warning","仓库发现达到 2000 条上限","可使用专用账号减少无关仓库",None)?;}
                }
            },
            "jenkins"=>{
                let mut queue=vec![(String::new(),String::new(),0)];
                while let Some((api_path,prefix,depth))=queue.pop() {
                    check(depth<20 && output.len()<2000,"Jenkins 目录超过发现限制")?;
                    let data=self.api_json(&a,&format!("{api_path}api/json?tree=jobs[name,_class,color,buildable]")).await?;
                    for item in data["jobs"].as_array().unwrap_or(&vec![]) {
                        let name=required(item,"name")?;
                        let full=if prefix.is_empty(){name.to_string()}else{format!("{prefix}/{name}")};
                        let child_path=format!("{api_path}job/{}/",segment(name));
                        let class=text(item,"_class");
                        if class.contains("Folder") || class.contains("MultiBranch") || class.contains("OrganizationFolder") {queue.push((child_path,full,depth+1));continue;}
                        let pid=project_id(&a,&full);
                        let old=self.db.get("projects",&pid)?;
                        let p=json!({"id":pid,"accountId":account_id,"externalId":full,"fullName":full,"defaultBranch":"main","enabled":old.as_ref().and_then(|v|v["enabled"].as_bool()).unwrap_or(false),"groupTag":"","webUrl":self.provider_url(&a,&child_path)});
                        self.db.put("projects",&p)?;output.push(p);
                    }
                }
            },_=>return Err("不支持的平台".into()),
        }
        Ok(json!(output))
    }
    fn jenkins_path(project:&Value)->String {format!("{}/",text(project,"externalId").split('/').map(|s|format!("job/{}",segment(s))).collect::<Vec<_>>().join("/"))}
    pub async fn list_runs(&self,project_id:&str)->Result<Value> {
        let p=self.db.need("projects",project_id)?;
        let a=self.db.need("accounts",text(&p,"accountId"))?;
        let kind=text(&a,"provider");
        let path=match kind {"github"=>format!("repos/{}/actions/runs?per_page=50",repo_path(&p)),"gitlab"=>format!("projects/{}/pipelines?per_page=50",segment(text(&p,"externalId"))),"jenkins"=>format!("{}api/json?tree=builds[number,displayName,result,building,timestamp,duration,url,actions[lastBuiltRevision[SHA1],parameters[name,value]]]{{0,50}}",Self::jenkins_path(&p)),_=>return Err("不支持的平台".into())};
        let data=self.api_json(&a,&path).await?;
        let items=if kind=="github"{&data["workflow_runs"]}else if kind=="jenkins"{&data["builds"]}else{&data};
        let mut runs=vec![];
        for r in items.as_array().ok_or("构建列表格式错误")? {
            let external=if kind=="jenkins" {r["number"].to_string()}else{r["id"].to_string()}.trim_matches('"').to_string();
            let rid=format!("{project_id}:{external}");
            let old=self.db.get("build_runs",&rid)?;
            let raw_status=if kind=="github" {r["conclusion"].as_str().unwrap_or(text(r,"status"))}else if kind=="jenkins" {if r["building"].as_bool().unwrap_or(false){"running"}else{text(r,"result")}}else{text(r,"status")};
            let started=if kind=="jenkins" {chrono::DateTime::from_timestamp_millis(r["timestamp"].as_i64().unwrap_or(0)).map(|d|d.to_rfc3339()).unwrap_or_else(now)}else{r["run_started_at"].as_str().or(r["created_at"].as_str()).unwrap_or("").to_string()};
            let duration=if kind=="jenkins" {r["duration"].as_i64().unwrap_or(0)}else if let (Ok(start),Ok(end))=(chrono::DateTime::parse_from_rfc3339(&started),chrono::DateTime::parse_from_rfc3339(text(r,"updated_at"))) {(end-start).num_milliseconds().max(0)}else{0};
            let run=json!({"id":rid,"externalId":external,"sourceType":"remote","provider":kind,"accountId":text(&a,"id"),"projectId":project_id,"projectName":text(&p,"fullName"),"title":r["display_title"].as_str().or(r["name"].as_str()).or(r["displayName"].as_str()).unwrap_or("Pipeline"),"branch":r["head_branch"].as_str().or(r["ref"].as_str()).unwrap_or(text(&p,"defaultBranch")),"commitSha":r["head_sha"].as_str().or(r["sha"].as_str()).unwrap_or(""),"status":status(raw_status),"startedAt":started,"durationMs":duration,"logRef":rid,"workflowId":r["workflow_id"].as_u64().map(|v|v.to_string()),"webUrl":r["html_url"].as_str().or(r["web_url"].as_str()).or(r["url"].as_str()),"actor":r["actor"]["login"].as_str().unwrap_or("")});
            self.db.put("build_runs",&run)?;
            if old.as_ref().is_some_and(|v|text(v,"status")!=text(&run,"status")) && ["success","failed"].contains(&text(&run,"status")) {self.event("build",if text(&run,"status")=="success"{"success"}else{"error"},text(&run,"title"),&format!("{} · {}",text(&p,"fullName"),text(&run,"status")),Some(&rid))?;}
            runs.push(run);
        }
        Ok(json!(runs))
    }
    pub async fn refresh(self:&Arc<Self>)->Result<Value> {
        let _guard=self.refreshing.try_lock().map_err(|_|"正在刷新，请稍后".to_string())?;
        let mut errors=vec![];let mut count=0;let mut accounts=0;
        for a in self.db.all("accounts")? {
            let aid=text(&a,"id");
            if let Err(e)=self.check_account(aid).await {errors.push(json!({"accountId":aid,"message":e}));continue;}
            accounts+=1;
            for p in self.db.all("projects")?.iter().filter(|p|text(p,"accountId")==aid && p["enabled"]==true) {
                match self.list_runs(text(p,"id")).await {Ok(v)=>count+=v.as_array().map_or(0,Vec::len),Err(e)=>errors.push(json!({"accountId":aid,"message":format!("{}: {e}",text(p,"fullName"))}))}
            }
        }
        Ok(json!({"accounts":accounts,"runs":count,"errors":errors}))
    }
    pub async fn list_workflows(&self,project_id:&str)->Result<Value> {
        let p=self.db.need("projects",project_id)?;let a=self.db.need("accounts",text(&p,"accountId"))?;
        if text(&a,"provider")!="github" {return Ok(json!([{"id":"pipeline","name":"Default pipeline","path":""}]));}
        let v=self.api_json(&a,&format!("repos/{}/actions/workflows?per_page=100",repo_path(&p))).await?;
        Ok(json!(v["workflows"].as_array().unwrap_or(&vec![]).iter().filter(|w|text(w,"state")=="active").map(|w|json!({"id":w["id"].to_string(),"name":w["name"],"path":w["path"]})).collect::<Vec<_>>()))
    }
    async fn jenkins_post(&self,a:&Value,path:&str)->Result<()> {
        let token=self.secrets.get(text(a,"secretRef"))?;
        let mut req=self.client.post(self.provider_url(a,path)).basic_auth(text(a,"username"),Some(&token));
        match self.api(a,Method::GET,"crumbIssuer/api/json",None).await {
            Ok(r)=>{let crumb:Value=r.json().await.map_err(|_|"Jenkins Crumb 格式错误")?;req=req.header(required(&crumb,"crumbRequestField")?,required(&crumb,"crumb")?);},
            Err(e) if e.starts_with("404")=>(),Err(e)=>return Err(e),
        }
        let r=req.send().await.map_err(|_|"无法连接 Jenkins")?;
        check(r.status().is_success() || r.status()==reqwest::StatusCode::FOUND,"Jenkins 拒绝操作，请检查 Build/Cancel 权限和 Crumb 配置")
    }
    pub async fn trigger(&self,a:&Value)->Result<Value> {
        let p=self.db.need("projects",required(a,"projectId")?)?;
        let account=self.db.need("accounts",text(&p,"accountId"))?;
        let branch=required(a,"branch")?;
        if branch==text(&p,"defaultBranch") {check(a["confirmed"]==true,"主分支操作需要确认")?;}
        let path=match text(&account,"provider") {
            "github"=>format!("repos/{}/actions/workflows/{}/dispatches",repo_path(&p),segment(required(a,"workflowId")?)),
            "gitlab"=>format!("projects/{}/pipeline",segment(text(&p,"externalId"))),
            "jenkins"=>{self.jenkins_post(&account,&format!("{}build",Self::jenkins_path(&p))).await?;String::new()},_=>return Err("不支持的平台".into()),
        };
        if !path.is_empty() {self.api(&account,Method::POST,&path,Some(json!({"ref":branch}))).await?;}
        self.event("build","info","已提交构建请求",text(&p,"fullName"),None)?;Ok(Value::Null)
    }
    pub async fn run_action(&self,a:&Value)->Result<Value> {
        let run=self.db.need("build_runs",required(a,"runId")?)?;
        let action=required(a,"action")?;check(["rerun","cancel"].contains(&action),"未知构建操作")?;
        if text(&run,"sourceType")=="local" {if action=="cancel"{self.cancel_local(text(&run,"id"))?;return Ok(Value::Null);}return Err("请在本地构建页重新启动此任务".into());}
        let p=self.db.need("projects",text(&run,"projectId"))?;let account=self.db.need("accounts",text(&p,"accountId"))?;
        if action=="rerun" && text(&run,"branch")==text(&p,"defaultBranch") {check(a["confirmed"]==true,"主分支重跑需要确认")?;}
        let rid=segment(text(&run,"externalId"));
        let path=match text(&account,"provider") {
            "github"=>format!("repos/{}/actions/runs/{rid}/{}",repo_path(&p),if action=="rerun"{"rerun"}else{"cancel"}),
            "gitlab"=>format!("projects/{}/pipelines/{rid}/{}",segment(text(&p,"externalId")),if action=="rerun"{"retry"}else{"cancel"}),
            "jenkins"=>{self.jenkins_post(&account,&format!("{}{rid}/{}",Self::jenkins_path(&p),if action=="rerun"{"rebuild"}else{"stop"})).await?;String::new()},_=>return Err("不支持的平台".into()),
        };
        if !path.is_empty() {self.api(&account,Method::POST,&path,None).await?;}
        self.event("build","info",if action=="rerun"{"已提交重跑请求"}else{"已提交取消请求"},text(&run,"title"),Some(text(&run,"id")))?;Ok(Value::Null)
    }
    pub async fn fetch_run_details(&self,run_id:&str)->Result<Value> {
        let run=self.db.need("build_runs",run_id)?;
        if text(&run,"sourceType")=="local" {return Ok(Value::Null);}
        let p=self.db.need("projects",text(&run,"projectId"))?;let a=self.db.need("accounts",text(&run,"accountId"))?;
        let rid=segment(text(&run,"externalId"));
        let kind=text(&a,"provider");
        if kind=="github" {
            let data=self.api_json(&a,&format!("repos/{}/actions/runs/{rid}/artifacts?per_page=100",repo_path(&p))).await?;
            for item in data["artifacts"].as_array().unwrap_or(&vec![]) {
                let external=item["id"].to_string();let aid=format!("{}:artifact:{external}",text(&p,"id"));
                let old=self.db.get("artifacts",&aid)?;
                let name=text(item,"name");
                self.db.put("artifacts",&json!({"id":aid,"externalId":external,"accountId":text(&a,"id"),"runId":run_id,"projectId":text(&p,"id"),"projectName":text(&p,"fullName"),"name":format!("{name}.zip"),"kind":"archive","sizeBytes":item["size_in_bytes"],"sha256":old.as_ref().map(|v|text(v,"sha256")).unwrap_or(""),"origin":"remote","localPath":old.as_ref().and_then(|v|v["localPath"].as_str()),"createdAt":item["created_at"],"expiresAt":item["expires_at"]}))?;
            }
            if ["running","queued"].contains(&text(&run,"status")) {return Ok(Value::Null);}
            if self.db.logs(run_id,0,1)?.as_array().is_some_and(|v|!v.is_empty()) {return Ok(Value::Null);}
            let r=self.api(&a,Method::GET,&format!("repos/{}/actions/runs/{rid}/logs",repo_path(&p)),None).await?;
            let bytes=self.download_response(r,&a,40*1024*1024).await?;
            let mut archive=zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_|"日志压缩包格式错误")?;
            let mut lines=vec![];let mut total=0;
            for i in 0..archive.len().min(1000) {
                let mut file=archive.by_index(i).map_err(|_|"无法读取日志文件")?;
                if file.is_dir(){continue;}
                total+=file.size();check(total<=100*1024*1024,"日志解压体积超过 100 MB 安全限制")?;
                let mut s=String::new();file.read_to_string(&mut s).map_err(|_|"日志不是有效 UTF-8 文本")?;
                lines.push(("system".into(),format!("── {} ──",file.name())));
                for line in s.lines() {lines.push(("stdout".into(),self.secrets.redact(line)));if lines.len()>=50000{break;}}
                if lines.len()>=50000{lines.push(("system".into(),"[日志已截断至 50,000 行]".into()));break;}
            }
            self.db.append_logs(run_id,&lines)?;
        } else if kind=="jenkins" {
            let details=self.api_json(&a,&format!("{}{rid}/api/json?tree=artifacts[fileName,relativePath]",Self::jenkins_path(&p))).await?;
            for item in details["artifacts"].as_array().unwrap_or(&vec![]) {
                let external=text(item,"relativePath");let aid=format!("{run_id}:artifact:{external}");let old=self.db.get("artifacts",&aid)?;
                self.db.put("artifacts",&json!({"id":aid,"externalId":external,"accountId":text(&a,"id"),"runId":run_id,"projectId":text(&p,"id"),"projectName":text(&p,"fullName"),"name":item["fileName"],"kind":artifact_kind(text(item,"fileName")),"sizeBytes":old.as_ref().map(|v|v["sizeBytes"].clone()).unwrap_or(json!(0)),"sha256":old.as_ref().map(|v|text(v,"sha256")).unwrap_or(""),"origin":"remote","localPath":old.as_ref().and_then(|v|v["localPath"].as_str()),"createdAt":run["startedAt"]}))?;
            }
            if self.db.logs(run_id,0,1)?.as_array().is_some_and(|v|!v.is_empty()) {return Ok(Value::Null);}
            let r=self.api(&a,Method::GET,&format!("{}{rid}/consoleText",Self::jenkins_path(&p)),None).await?;
            let bytes=self.download_response(r,&a,20*1024*1024).await?;
            self.db.append_logs(run_id,&String::from_utf8_lossy(&bytes).lines().take(50000).map(|l|("stdout".into(),self.secrets.redact(l))).collect::<Vec<_>>())?;
        } else if kind=="gitlab" {
            let jobs=self.api_json(&a,&format!("projects/{}/pipelines/{rid}/jobs?per_page=100",segment(text(&p,"externalId")))).await?;
            let has_logs=self.db.logs(run_id,0,1)?.as_array().is_some_and(|v|!v.is_empty());
            for job in jobs.as_array().unwrap_or(&vec![]) {
                let jid=job["id"].to_string();
                if job["artifacts_file"]["size"].as_u64().unwrap_or(0)>0 {
                    let aid=format!("{run_id}:job:{jid}");let old=self.db.get("artifacts",&aid)?;
                    self.db.put("artifacts",&json!({"id":aid,"externalId":jid,"accountId":text(&a,"id"),"runId":run_id,"projectId":text(&p,"id"),"projectName":text(&p,"fullName"),"name":job["artifacts_file"]["filename"],"kind":"archive","sizeBytes":job["artifacts_file"]["size"],"sha256":old.as_ref().map(|v|text(v,"sha256")).unwrap_or(""),"origin":"remote","localPath":old.as_ref().and_then(|v|v["localPath"].as_str()),"createdAt":job["created_at"]}))?;
                }
                if !has_logs && !["running","queued"].contains(&text(&run,"status")) {
                    let r=self.api(&a,Method::GET,&format!("projects/{}/jobs/{jid}/trace",segment(text(&p,"externalId"))),None).await?;
                    let bytes=self.download_response(r,&a,20*1024*1024).await?;
                    self.db.append_logs(run_id,&String::from_utf8_lossy(&bytes).lines().take(50000).map(|l|("stdout".into(),self.secrets.redact(l))).collect::<Vec<_>>())?;
                }
            }
        }
        Ok(Value::Null)
    }
    pub async fn resolve_download(&self,mut response:Response,account:&Value)->Result<Response> {
        for _ in 0..6 {
            if !response.status().is_redirection(){break;}
            let next=response.headers().get("location").and_then(|v|v.to_str().ok()).ok_or("下载重定向缺少地址")?;
            let next=response.url().join(next).map_err(|_|"下载重定向地址错误")?;
            check(next.scheme()=="https" || next.scheme()=="http" && next.host_str()==response.url().host_str(),"拒绝不安全的下载重定向")?;
            let same_origin=next.origin()==url::Url::parse(text(account,"baseUrl")).map_err(|_|"实例地址错误")?.origin();
            let mut request=self.client.get(next);
            if same_origin {
                let token=self.secrets.get(text(account,"secretRef"))?;
                request=if text(account,"provider")=="jenkins" {request.header("Authorization",format!("Basic {}",base64::engine::general_purpose::STANDARD.encode(format!("{}:{token}",text(account,"username")))))} else if text(account,"provider")=="gitlab" {request.header("PRIVATE-TOKEN",token)}else{request.bearer_auth(token)};
            }
            response=request.send().await.map_err(|_|"下载连接失败")?;
        }
        check(response.status().is_success(),"下载请求失败或重定向过多")?;
        Ok(response)
    }
    pub async fn download_response(&self,response:Response,account:&Value,max:u64)->Result<Vec<u8>> {
        let mut response=self.resolve_download(response,account).await?;
        check(response.content_length().unwrap_or(0)<=max,"下载体积超过限制")?;
        let mut bytes=Vec::new();
        while let Some(chunk)=response.chunk().await.map_err(|_|"下载中断")? {check(bytes.len() as u64+chunk.len() as u64<=max,"下载体积超过限制")?;bytes.extend_from_slice(&chunk);}
        Ok(bytes)
    }
    pub async fn artifact_response(&self,artifact:&Value)->Result<(Response,Value)> {
        let a=self.db.need("accounts",required(artifact,"accountId")?)?;
        let p=self.db.need("projects",required(artifact,"projectId")?)?;
        let external=segment(required(artifact,"externalId")?);
        let path=match text(&a,"provider") {
            "github"=>format!("repos/{}/actions/artifacts/{external}/zip",repo_path(&p)),
            "gitlab"=>format!("projects/{}/jobs/{external}/artifacts",segment(text(&p,"externalId"))),
            "jenkins"=>{let run=self.db.need("build_runs",required(artifact,"runId")?)?;format!("{}{}/artifact/{}",Self::jenkins_path(&p),segment(text(&run,"externalId")),text(artifact,"externalId").split('/').map(segment).collect::<Vec<_>>().join("/"))},
            _=>return Err("不支持的平台".into()),
        };
        let response=self.api(&a,Method::GET,&path,None).await?;Ok((response,a))
    }
    pub async fn publish_release(&self,input:&Value)->Result<Value>{
        let account=self.db.need("accounts",required(input,"accountId")?)?;
        check(text(&account,"provider")=="github","Release 上传目前仅支持 GitHub")?;
        let project=self.db.need("projects",required(input,"projectId")?)?;
        check(text(&project,"accountId")==text(&account,"id"),"账号与目标仓库不匹配")?;
        let tag=required(input,"tag")?;
        let artifacts=input["artifactIds"].as_array().ok_or("请选择产物")?;check(!artifacts.is_empty(),"请选择产物")?;
        let confirmed=input["confirmed"]==true;let draft=input["draft"].as_bool().unwrap_or(true);
        check(draft || confirmed,"发布正式 Release 需要确认")?;
        let repo=format!("repos/{}",repo_path(&project));
        let existing=match self.api(&account,Method::GET,&format!("{repo}/releases/tags/{}",segment(tag)),None).await {Ok(r)=>Some(r.json::<Value>().await.map_err(|_|"Release 响应格式错误")?),Err(e) if e.starts_with("404")=>None,Err(e)=>return Err(e)};
        if existing.is_some(){check(confirmed,"此版本已存在，覆盖 Release 需要确认")?;}
        let mut files=vec![];let mut names=std::collections::HashSet::new();
        for aid in artifacts {
            let artifact=self.db.need("artifacts",aid.as_str().ok_or("产物 ID 错误")?)?;
            let path=std::path::PathBuf::from(required(&artifact,"localPath")?);
            let (size,hash)=super::local::hash_file(&path).await?;
            check(hash==text(&artifact,"sha256"),"产物已被修改，请重新导入后发布")?;
            check(names.insert(text(&artifact,"name").to_string()),"同一次发布不能包含同名产物")?;
            files.push((artifact,path,size));
        }
        let body=json!({"tag_name":tag,"name":input["name"].as_str().filter(|s|!s.is_empty()).unwrap_or(tag),"body":text(input,"body"),"draft":draft,"prerelease":input["prerelease"]==true});
        let release=if let Some(existing)=existing {self.api(&account,Method::PATCH,&format!("{repo}/releases/{}",existing["id"]),Some(body)).await?;existing}else{self.api(&account,Method::POST,&format!("{repo}/releases"),Some(body)).await?.json::<Value>().await.map_err(|_|"Release 响应格式错误")?};
        let upload_base=required(&release,"upload_url")?.split('{').next().unwrap_or("");
        let upload_url=url::Url::parse(upload_base).map_err(|_|"Release 上传地址无效")?;
        let instance=url::Url::parse(text(&account,"baseUrl")).map_err(|_|"实例地址错误")?;
        check(upload_url.scheme()=="https" || upload_url.origin()==instance.origin(),"拒绝不安全的上传地址")?;
        check(upload_url.host_str()==instance.host_str() || instance.host_str()==Some("api.github.com") && upload_url.host_str()==Some("uploads.github.com"),"拒绝向不可信主机发送上传凭据")?;
        for (artifact,path,size) in files {
            if let Some(asset)=release["assets"].as_array().and_then(|v|v.iter().find(|v|text(v,"name")==text(&artifact,"name"))){self.api(&account,Method::DELETE,&format!("{repo}/releases/assets/{}",asset["id"]),None).await?;}
            let mut url=upload_url.clone();url.query_pairs_mut().append_pair("name",text(&artifact,"name"));
            let file=tokio::fs::File::open(path).await.map_err(|e|e.to_string())?;
            let token=self.secrets.get(text(&account,"secretRef"))?;
            let r=self.client.post(url).bearer_auth(token).header("Content-Type","application/octet-stream").header("Content-Length",size).body(reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file))).send().await.map_err(|_|"Release 上传中断，已成功上传的文件仍保留")?;
            check(r.status().is_success(),&format!("Release 上传失败 ({})，已成功上传的文件仍保留",r.status().as_u16()))?;
        }
        self.event("deploy","success",if draft{"Release 草稿已上传"}else{"Release 已发布"},&format!("{} · {tag}",text(&project,"fullName")),None)?;
        Ok(json!(text(&release,"html_url")))
    }
}
