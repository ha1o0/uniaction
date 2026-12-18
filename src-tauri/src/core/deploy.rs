use super::{models::*,Core};
use serde_json::{json,Value};
use std::{path::{Path,PathBuf},process::Stdio};
use tokio::{io::{AsyncReadExt,AsyncWriteExt},process::Command};

fn posix_quote(value:&str)->String {format!("'{}'",value.replace('\'',"'\\''"))}
fn sftp_quote(value:&str)->Result<String>{check(!value.contains(['\n','\r','\0']),"文件路径不能包含换行符")?;Ok(format!("\"{}\"",value.replace('\\',"/").replace('"',"\\\"")))}
impl Core {
    pub fn save_target(&self,input:&Value)->Result<Value>{
        let mut t=input.clone();if text(&t,"id").is_empty(){t["id"]=json!(id());}
        required(&t,"name")?;check(["dev","staging","prod"].contains(&text(&t,"env")),"无效的环境")?;
        let c=&t["config"];
        match text(&t,"type") {
            "release"=>{let a=self.db.need("accounts",required(c,"accountId")?)?;check(text(&a,"provider")=="github","Release 目标须使用 GitHub")?;let p=self.db.need("projects",required(c,"projectId")?)?;check(text(&p,"accountId")==text(&a,"id"),"发布目标仓库与账号不匹配")?;},
            "custom_command"=>{required(c,"command")?;check(Path::new(required(c,"cwd")?).is_dir(),"发布命令工作目录不存在")?;},
            "ssh"=>{
                let host=required(c,"host")?;let username=required(c,"username")?;
                check(regex::Regex::new(r"^[A-Za-z0-9][A-Za-z0-9.:-]*$").unwrap().is_match(host),"主机名格式错误")?;
                check(regex::Regex::new(r"^[A-Za-z0-9_][A-Za-z0-9_.-]*$").unwrap().is_match(username),"SSH 用户名格式错误")?;
                check((1..=65535).contains(&c["port"].as_u64().unwrap_or(22)),"SSH 端口须为 1–65535")?;
                let path=required(c,"remotePath")?;check(path.starts_with('/') && !path.contains(['\n','\r','\0']) && !path.split('/').any(|s|s==".."),"远程路径须为绝对路径且不能包含 .. 或换行符")?;
            },_=>return Err("不支持的发布目标类型".into()),
        }
        // Config schemas intentionally have no password/private-key/token fields.
        check(!["password","privateKey","token","secret"].iter().any(|k|c.get(k).is_some()),"敏感凭据不能写入发布配置，请使用 SSH Agent")?;
        if text(&t,"env")=="prod"{t["requireConfirm"]=json!(true);}
        self.db.put("deploy_targets",&t)?;Ok(t)
    }
    pub async fn deploy(&self,artifact_id:&str,target_id:&str,confirmed:bool)->Result<Value>{
        let _guard=self.deploy_lock.try_lock().map_err(|_|"已有发布任务正在执行，请等待结束")?;
        let artifact=self.db.need("artifacts",artifact_id)?;let target=self.db.need("deploy_targets",target_id)?;
        check(confirmed || text(&target,"env")!="prod" && target["requireConfirm"]!=true,"此部署需要二次确认")?;
        check(text(&target,"type")!="release","Release 目标请使用版本发布表单填写标签与说明")?;
        let path=PathBuf::from(required(&artifact,"localPath")?).canonicalize().map_err(|_|"请先下载产物或检查文件是否存在")?;
        let (_,hash)=super::local::hash_file(&path).await?;check(hash==text(&artifact,"sha256"),"产物内容已改变，请重新导入")?;
        let deploy_id=id();let mut record=json!({"id":deploy_id,"artifactId":artifact_id,"artifactName":artifact["name"],"targetId":target_id,"targetName":target["name"],"env":target["env"],"status":"running","createdAt":now()});
        self.db.put("deployments",&record)?;self.event("deploy","info","部署已启动",&format!("{} → {}",text(&artifact,"name"),text(&target,"name")),artifact["runId"].as_str())?;
        let result=async {
            let c=&target["config"];
            if text(&target,"type")=="custom_command" {
                let mut command=super::local::shell(required(c,"command")?,Path::new(required(c,"cwd")?));
                command.env("UNIACTION_ARTIFACT",dunce::simplified(&path)).env("UNIACTION_ARTIFACT_SHA256",hash).env("UNIACTION_ENV",text(&target,"env"));
                self.capture_command(command,&deploy_id,None).await
            }else{
                let host=required(c,"host")?;let host=if host.contains(':'){format!("[{host}]")}else{host.into()};let destination=format!("{}@{host}",required(c,"username")?);
                let remote=format!("{}/{}",required(c,"remotePath")?.trim_end_matches('/'),super::artifacts::safe_filename(text(&artifact,"name")));
                let port=c["port"].as_u64().unwrap_or(22).to_string();
                let mut sftp=Command::new("sftp");sftp.args(["-b","-","-P",&port,"-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","-o","ConnectTimeout=20","--",&destination]);
                let batch=format!("put {} {}\n",sftp_quote(&dunce::simplified(&path).to_string_lossy())?,sftp_quote(&remote)?);
                let mut output=self.capture_command(sftp,&deploy_id,Some(batch)).await?;
                if !text(c,"command").is_empty(){
                    let remote_command=format!("UNIACTION_ARTIFACT={} UNIACTION_ENV={} sh -lc {}",posix_quote(&remote),posix_quote(text(&target,"env")),posix_quote(text(c,"command")));
                    let mut ssh=Command::new("ssh");ssh.args(["-p",&port,"-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","-o","ConnectTimeout=20","--",&destination,&remote_command]);
                    output.push_str(&self.capture_command(ssh,&deploy_id,None).await?);
                }
                Ok(output)
            }
        }.await;
        record["status"]=json!(if result.is_ok(){"success"}else{"failed"});record["finishedAt"]=json!(now());
        record["output"]=json!(self.secrets.redact(result.as_ref().map(|s|s.as_str()).unwrap_or_else(|e|e.as_str())));self.db.put("deployments",&record)?;
        self.event("deploy",if result.is_ok(){"success"}else{"error"},if result.is_ok(){"部署成功"}else{"部署失败"},&format!("{} → {} · {}",text(&artifact,"name"),text(&target,"name"),if result.is_ok(){"已完成"}else{result.as_ref().err().map(String::as_str).unwrap_or("")}),artifact["runId"].as_str())?;
        result.map(|_|json!(deploy_id))
    }
    async fn capture_command(&self,mut command:Command,operation_id:&str,input:Option<String>)->Result<String>{
        command.stdin(if input.is_some(){Stdio::piped()}else{Stdio::null()}).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)] command.creation_flags(0x08000200);
        #[cfg(not(windows))] command.process_group(0);
        let (mut child,control)=super::process::spawn(command)?;
        self.processes.lock().map_err(|e|e.to_string())?.insert(operation_id.into(),control);
        if let Some(input)=input{if let Some(mut stdin)=child.stdin().take(){stdin.write_all(input.as_bytes()).await.map_err(|e|e.to_string())?;}}
        async fn bounded_read<R:tokio::io::AsyncRead+Unpin>(mut r:R)->String {let mut buffer=[0;8192];let mut out=Vec::new();while let Ok(n)=r.read(&mut buffer).await {if n==0{break;}if out.len()<1024*1024 {let take=n.min(1024*1024-out.len());out.extend_from_slice(&buffer[..take]);}}String::from_utf8_lossy(&out).into_owned()}
        let out=tokio::spawn(bounded_read(child.stdout().take().unwrap()));let err=tokio::spawn(bounded_read(child.stderr().take().unwrap()));
        let result=tokio::time::timeout(std::time::Duration::from_secs(600),child.wait()).await;
        let success=match result {Ok(Ok(status))=>status.success(),_=>{let _=child.start_kill();false}};
        if let Ok(mut p)=self.processes.lock(){p.remove(operation_id);}
        let logs=tokio::time::timeout(std::time::Duration::from_secs(5),async{format!("{}\n{}",out.await.unwrap_or_default(),err.await.unwrap_or_default())}).await.unwrap_or_else(|_|"输出流未正常关闭".into());
        let logs=self.secrets.redact(&logs);if success{Ok(logs)}else{Err(format!("发布命令失败或超时：{}",logs.chars().take(4000).collect::<String>()))}
    }
    pub async fn clear_artifact_cache(&self,artifact_id:&str)->Result<Value>{
        let mut artifact=self.db.need("artifacts",artifact_id)?;
        check(text(&artifact,"origin")=="remote","仅支持清理工作台下载缓存，不删除源项目产物")?;
        let path=PathBuf::from(required(&artifact,"localPath")?);
        if path.exists(){let resolved=path.canonicalize().map_err(|e|e.to_string())?;let root=self.root.join("artifacts").canonicalize().map_err(|e|e.to_string())?;check(resolved.starts_with(&root) && resolved.is_file(),"拒绝清理管理目录之外的文件")?;tokio::fs::remove_file(resolved).await.map_err(|e|e.to_string())?;}
        artifact.as_object_mut().unwrap().remove("localPath");self.db.put("artifacts",&artifact)?;Ok(Value::Null)
    }
}
