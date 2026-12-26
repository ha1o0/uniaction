use super::{models::*,Core};
use serde_json::{json,Value};
use std::sync::Arc;

impl Core {
    pub fn save_notification_rule(&self,input:&Value)->Result<Value>{
        let mut rule=input.clone();if text(&rule,"id").is_empty(){rule["id"]=json!(id());}
        required(&rule,"name")?;
        check(["system","webhook"].contains(&text(&rule,"channelType")),"不支持的通知渠道")?;
        let reference=format!("webhook:{}",text(&rule,"id"));
        if text(&rule,"channelType")=="webhook" {
            if !text(&rule,"webhookUrl").is_empty(){
                let url=url::Url::parse(text(&rule,"webhookUrl")).map_err(|_|"Webhook 地址无效")?;
                check(url.scheme()=="https" || url.scheme()=="http" && [Some("127.0.0.1"),Some("localhost")].contains(&url.host_str()),"Webhook 须使用 HTTPS")?;
                check(url.username().is_empty() && url.password().is_none(),"Webhook 地址不能包含用户名或密码")?;
                self.secrets.set(&reference,url.as_str())?;
            }else{self.secrets.get(&reference)?;}
            rule["secretRef"]=json!(reference);rule["hasWebhook"]=json!(true);
        }
        rule.as_object_mut().ok_or("无效的通知规则")?.remove("webhookUrl");
        self.db.put("notification_rules",&rule)?;Ok(rule)
    }
    pub fn start_notifications(self:&Arc<Self>){
        let core=self.clone();let mut rx=core.event_sender.subscribe();
        tokio::spawn(async move{loop{match rx.recv().await {
            Ok(event)=>{if event["notification"]==true {continue;}if let Err(e)=core.notify_rules(&event).await {let _=core.event("system","warning","通知发送失败",&e,None);}},
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,Err(_)=>break,
        }}});
    }
    async fn notify_rules(&self,event:&Value)->Result<()> {
        // A delivery error never recursively produces a new notification.
        if text(event,"kind")=="system" {return Ok(());}
        let run=event["runId"].as_str().and_then(|id|self.db.get("build_runs",id).ok().flatten());
        for rule in self.db.all("notification_rules")?.iter().filter(|r|r["enabled"]==true) {
            let f=&rule["filters"];
            let event_key=match (text(event,"kind"),text(event,"level")){("build","success")=>"build.success",("build","error")=>"build.failed",("artifact","success")=>"artifact.ready",("deploy","success")=>"deploy.success",("deploy","error")=>"deploy.failed",("approval","warning")=>"pipeline.waiting_approval",_=>continue};
            if !f["events"].as_array().is_some_and(|v|v.iter().any(|v|v==event_key)){continue;}
            if ["accountId","projectId","branch"].iter().any(|key|!text(f,key).is_empty() && run.as_ref().map(|r|text(r,key)).unwrap_or("")!=text(f,key)){continue;}
            let message=format!("{}\n{}",text(event,"title"),text(event,"detail"));
            if text(rule,"channelType")=="system" {let _=self.event_sender.send(json!({"notification":true,"title":event["title"],"detail":event["detail"]}));continue;}
            let url=self.secrets.get(required(rule,"secretRef")?)?;
            let body=match text(rule,"template") {
                "slack"=>json!({"text":message}),
                "discord"=>json!({"content":message}),
                "feishu"=>json!({"msg_type":"text","content":{"text":message}}),
                "wecom"=>json!({"msgtype":"text","text":{"content":message}}),
                _=>json!({"event":event_key,"title":event["title"],"message":message,"timestamp":event["createdAt"]}),
            };
            let response=self.client.post(url).json(&body).timeout(std::time::Duration::from_secs(15)).send().await.map_err(|_|"Webhook 连接失败，请检查网络和规则配置")?;
            check(response.status().is_success(),&format!("Webhook 返回 {}",response.status().as_u16()))?;
        }
        Ok(())
    }
}
