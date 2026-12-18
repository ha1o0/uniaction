use super::{models::*,Core};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use tokio::io::AsyncWriteExt;

pub fn safe_filename(name:&str)->String {
    let clean:String=name.chars().map(|c|if c.is_control() || "<>:\"/\\|?*".contains(c){'_'}else{c}).take(160).collect();
    let clean=clean.trim_matches(['.',' ']);if clean.is_empty(){"artifact.bin".into()}else{clean.into()}
}
impl Core {
    pub async fn download_artifact(&self,artifact_id:&str)->Result<Value> {
        let mut artifact=self.db.need("artifacts",artifact_id)?;
        if let Some(path)=artifact["localPath"].as_str() {if std::path::Path::new(path).is_file(){return Ok(artifact);}}
        if let Some(expires)=artifact["expiresAt"].as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()) {check(expires>chrono::Utc::now(),"此产物已过期，请重新构建")?;}
        let folder=self.root.join("artifacts").join(hex::encode(Sha256::digest(artifact_id.as_bytes())));
        tokio::fs::create_dir_all(&folder).await.map_err(|e|e.to_string())?;
        let target=folder.join(safe_filename(text(&artifact,"name")));
        let temp=folder.join(format!("{}.part",id()));
        let result=async {
            let (response,account)=self.artifact_response(&artifact).await?;
            // Authenticated redirects are handled without forwarding credentials to storage hosts.
            let mut response=self.resolve_download(response,&account).await?;
            check(response.content_length().unwrap_or(0)<=2*1024*1024*1024,"产物超过 2 GB 下载限制")?;
            let mut file=tokio::fs::File::create(&temp).await.map_err(|e|e.to_string())?;
            let mut hash=Sha256::new();let mut size=0u64;
            while let Some(chunk)=response.chunk().await.map_err(|_|"下载中断")? {
                size+=chunk.len() as u64;check(size<=2*1024*1024*1024,"产物超过 2 GB 下载限制")?;
                hash.update(&chunk);file.write_all(&chunk).await.map_err(|e|e.to_string())?;
            }
            file.sync_all().await.map_err(|e|e.to_string())?;drop(file);
            let hash=hex::encode(hash.finalize());
            if !text(&artifact,"sha256").is_empty(){check(text(&artifact,"sha256")==hash,"SHA-256 校验失败，未保存文件")?;}
            tokio::fs::rename(&temp,&target).await.map_err(|e|e.to_string())?;
            artifact["localPath"]=json!(target.to_string_lossy());artifact["sha256"]=json!(hash);artifact["sizeBytes"]=json!(size);
            self.db.put("artifacts",&artifact)?;
            self.event("artifact","success","产物下载完成",text(&artifact,"name"),artifact["runId"].as_str())?;
            Ok(artifact)
        }.await;
        if result.is_err(){let _=tokio::fs::remove_file(&temp).await;}
        result
    }
}
