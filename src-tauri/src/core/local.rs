use super::{models::*,Core};
use serde_json::{json,Value};
use std::{path::{Path,PathBuf},process::Stdio,sync::Arc};
use tokio::{io::{AsyncRead,AsyncReadExt},process::Command,sync::mpsc};
use sha2::{Digest,Sha256};

pub(crate) fn shell(command:&str,cwd:&Path)->Command {
    #[cfg(windows)]
    let mut c={let mut c=Command::new("cmd.exe");c.args(["/D","/S","/C"]).raw_arg(format!("\"{command}\""));c.creation_flags(0x08000200);c};
    #[cfg(not(windows))]
    let mut c={let mut c=Command::new("/bin/sh");c.args(["-lc",command]);c.process_group(0);c};
    c.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);c
}
pub async fn hash_file(path:&Path)->Result<(u64,String)> {
    let mut file=tokio::fs::File::open(path).await.map_err(|e|e.to_string())?;
    let mut buffer=vec![0;64*1024];let mut hash=Sha256::new();let mut size=0;
    loop {let n=file.read(&mut buffer).await.map_err(|e|e.to_string())?;if n==0{break;}size+=n as u64;hash.update(&buffer[..n]);}
    Ok((size,hex::encode(hash.finalize())))
}
async fn read_output<R:AsyncRead+Unpin>(mut reader:R,stream:&str,tx:mpsc::Sender<(String,String)>) {
    let mut buffer=[0u8;8192];let mut pending=Vec::new();
    loop {
        match reader.read(&mut buffer).await {
            Ok(0)=>break,
            Ok(n)=>for byte in &buffer[..n] {
                if *byte==b'\n' || *byte==b'\r' || pending.len()>=16384 {
                    if !pending.is_empty(){let line=String::from_utf8_lossy(&pending).into_owned();pending.clear();if tx.send((stream.into(),line)).await.is_err(){return;}}
                } else {pending.push(*byte);}
            },
            Err(_)=>{let _=tx.send(("system".into(),"[输出流读取失败]".into())).await;break;},
        }
    }
    if !pending.is_empty(){let _=tx.send((stream.into(),String::from_utf8_lossy(&pending).into_owned())).await;}
}
impl Core {
    pub fn save_local_task(&self,input:&Value)->Result<Value> {
        let mut task=input.clone();if text(&task,"id").is_empty(){task["id"]=json!(id());}
        required(&task,"name")?;required(&task,"command")?;
        let cwd=PathBuf::from(required(&task,"cwd")?).canonicalize().map_err(|_|"工作目录不存在或无权限")?;
        check(cwd.is_dir(),"工作路径必须是目录")?;
        task["cwd"]=json!(cwd.to_string_lossy());
        let globs=task["artifactGlobs"].as_array().ok_or("产物路径必须是列表")?;
        for pattern in globs {let pattern=pattern.as_str().ok_or("产物路径必须为字符串")?;check(!Path::new(pattern).is_absolute() && !pattern.split(['/', '\\']).any(|s|s==".."),"产物 Glob 必须位于工作目录内，不能使用 ..")?;glob::Pattern::new(pattern).map_err(|_|"产物 Glob 格式错误")?;}
        if !text(&task,"progressPattern").is_empty(){regex::Regex::new(text(&task,"progressPattern")).map_err(|_|"进度匹配正则格式错误")?;}
        self.db.put("local_tasks",&task)?;Ok(task)
    }
    pub async fn start_local_task(self:&Arc<Self>,task_id:&str)->Result<Value> {
        let task=self.db.need("local_tasks",task_id)?;
        let _guard=self.local_start.lock().await;
        check(!self.db.all("build_runs")?.iter().any(|r|text(r,"localTaskId")==task_id && ["running","queued"].contains(&text(r,"status"))),"此本地任务正在运行")?;
        let rid=id();let started=now();
        let (mut child,control)=super::process::spawn(shell(required(&task,"command")?,Path::new(required(&task,"cwd")?)))?;
        let run=json!({"id":rid,"externalId":&rid[..8],"localTaskId":task_id,"sourceType":"local","provider":"local","projectName":task["name"],"title":task["name"],"branch":task["branch"].as_str().unwrap_or("local"),"commitSha":"","status":"running","progress":0,"startedAt":started,"durationMs":0,"logRef":rid});
        if let Err(e)=self.db.put("build_runs",&run){let _=child.start_kill();return Err(e);}
        self.processes.lock().map_err(|e|e.to_string())?.insert(rid.clone(),control);
        self.event("build","info","本地构建已启动",text(&task,"name"),Some(&rid))?;
        let core=self.clone();let current=run.clone();
        tokio::spawn(async move {
            let (tx,mut rx)=mpsc::channel(2048);
            let stdout=child.stdout().take().expect("piped stdout");let stderr=child.stderr().take().expect("piped stderr");
            let out=tokio::spawn(read_output(stdout,"stdout",tx.clone()));let err=tokio::spawn(read_output(stderr,"stderr",tx.clone()));drop(tx);
            let progress=if text(&task,"progressPattern").is_empty(){None}else{regex::Regex::new(text(&task,"progressPattern")).ok()};
            let log_core=core.clone();let log_rid=rid.clone();
            let collector=tokio::spawn(async move {
                let mut batch=vec![];let mut interval=tokio::time::interval(std::time::Duration::from_millis(100));let mut count=0;
                loop {
                    tokio::select! {
                        line=rx.recv()=>match line {
                            Some((stream,line))=>{
                                count+=1;
                                if let Some(percent)=progress.as_ref().and_then(|r|r.captures(&line)).and_then(|c|c.get(1)).and_then(|m|m.as_str().parse::<f64>().ok()) {if let Ok(mut run)=log_core.db.need("build_runs",&log_rid){run["progress"]=json!(percent.clamp(0.,100.));let _=log_core.db.put("build_runs",&run);}}
                                if count<=200000 {batch.push((stream,log_core.secrets.redact(&line)));}else if count==200001{batch.push(("system".into(),"[已达到 200,000 行存储上限，继续运行但不再保存输出]".into()));}
                            },None=>break,
                        },
                        _=interval.tick()=>{if !batch.is_empty(){let _=log_core.db.append_logs(&log_rid,&batch);batch.clear();}},
                    }
                    if batch.len()>=200 {let _=log_core.db.append_logs(&log_rid,&batch);batch.clear();}
                }
                let _=log_core.db.append_logs(&log_rid,&batch);
            });
            let result=child.wait().await;
            let _=tokio::time::timeout(std::time::Duration::from_secs(3),async{let _=out.await;let _=err.await;}).await;
            let _=tokio::time::timeout(std::time::Duration::from_secs(4),collector).await;
            let cancelled=core.cancelled.lock().map(|mut c|c.remove(&rid)).unwrap_or(false);
            let mut run=core.db.need("build_runs",&rid).unwrap_or(current);
            let success=result.as_ref().is_ok_and(|s|s.success()) && !cancelled;
            run["status"]=json!(if cancelled{"cancelled"}else if success{"success"}else{"failed"});
            if let Ok(start)=chrono::DateTime::parse_from_rfc3339(&started){run["durationMs"]=json!((chrono::Utc::now()-start.with_timezone(&chrono::Utc)).num_milliseconds());}
            if success {run["progress"]=json!(100);}
            let _=core.db.put("build_runs",&run);if let Ok(mut p)=core.processes.lock(){p.remove(&rid);}
            if success {if let Err(e)=core.collect_artifacts(&task,&run).await {let _=core.event("artifact","error","产物归集失败",&e,Some(&rid));}}
            let _=core.event("build",if success{"success"}else if cancelled{"warning"}else{"error"},if success{"本地构建完成"}else if cancelled{"本地构建已停止"}else{"本地构建失败"},text(&task,"name"),Some(&rid));
        });
        Ok(run)
    }
    pub fn cancel_local(&self,run_id:&str)->Result<()> {
        let processes=self.processes.lock().map_err(|e|e.to_string())?;
        let control=processes.get(run_id).ok_or("此任务已结束")?;
        self.cancelled.lock().map_err(|e|e.to_string())?.insert(run_id.into());
        control.terminate()?;Ok(())
    }
    pub fn stop_all(&self){if let Ok(p)=self.processes.lock(){for control in p.values(){let _=control.terminate();}}}
    async fn collect_artifacts(&self,task:&Value,run:&Value)->Result<()> {
        let cwd=PathBuf::from(required(task,"cwd")?).canonicalize().map_err(|e|e.to_string())?;
        let mut files=std::collections::BTreeSet::new();
        for pattern in task["artifactGlobs"].as_array().unwrap_or(&vec![]) {
            let pattern=cwd.join(pattern.as_str().unwrap_or("")).to_string_lossy().to_string();
            for entry in glob::glob(&pattern).map_err(|_|"产物 Glob 格式错误")? {
                let path=entry.map_err(|e|e.to_string())?.canonicalize().map_err(|e|e.to_string())?;
                if path.is_file() && path.starts_with(&cwd){files.insert(path);}
                check(files.len()<=1000,"产物超过 1000 个，请缩小 Glob 范围")?;
            }
        }
        for path in files {self.register_artifact(&path,Some(run)).await?;}
        Ok(())
    }
    pub async fn register_artifact(&self,path:&Path,run:Option<&Value>)->Result<Value>{
        let path=path.canonicalize().map_err(|_|"产物文件不存在")?;check(path.is_file(),"只能导入普通文件")?;
        let name=path.file_name().unwrap_or_default().to_string_lossy();let artifact_id=id();
        let folder=self.root.join("artifacts").join(&artifact_id);tokio::fs::create_dir_all(&folder).await.map_err(|e|e.to_string())?;
        let archived=folder.join(super::artifacts::safe_filename(&name));
        tokio::fs::copy(&path,&archived).await.map_err(|e|e.to_string())?;
        let (size,hash)=hash_file(&archived).await?;
        let artifact=json!({"id":artifact_id,"runId":run.map(|v|text(v,"id")),"projectName":run.map(|v|text(v,"projectName")).unwrap_or("本地导入"),"name":name,"kind":artifact_kind(&name),"sizeBytes":size,"sha256":hash,"origin":"local","sourcePath":path.to_string_lossy(),"localPath":archived.to_string_lossy(),"createdAt":now()});
        self.db.put("artifacts",&artifact)?;self.event("artifact","success","产物已归集",&name,run.map(|v|text(v,"id")))?;Ok(artifact)
    }
}
pub fn kill_tree(pid:u32)->Result<()> {
    #[cfg(windows)]
    let status={use std::os::windows::process::CommandExt;std::process::Command::new("taskkill.exe").args(["/PID",&pid.to_string(),"/T","/F"]).creation_flags(0x08000000).stdout(Stdio::null()).stderr(Stdio::null()).status()};
    #[cfg(not(windows))]
    let status=std::process::Command::new("kill").args(["-TERM","--",&format!("-{pid}")]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    check(status.map_err(|e|e.to_string())?.success(),"无法停止进程树，任务可能已经结束")
}
