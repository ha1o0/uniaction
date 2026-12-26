use super::{models::*,Core};
use axum::{Router,Json,extract::{State,Request,DefaultBodyLimit},middleware::{self,Next},response::{Response,IntoResponse},routing::post,http::{StatusCode,header}};
use serde_json::{json,Value};
use std::{sync::Arc,path::PathBuf};

pub struct ServerHandle {pub shutdown:tokio::sync::oneshot::Sender<()>,pub port:u16}
#[derive(Clone)]struct HttpState{core:Arc<Core>,port:u16,web_token:String,mcp_token:String,dev:bool}
fn equals(a:&str,b:&str)->bool {if a.len()!=b.len(){return false;}a.bytes().zip(b.bytes()).fold(0u8,|d,(x,y)|d|(x^y))==0}
async fn guard(State(s):State<HttpState>,r:Request,next:Next)->Response {
    let headers=r.headers();let host=headers.get(header::HOST).and_then(|v|v.to_str().ok()).unwrap_or("");
    if host!=format!("127.0.0.1:{}",s.port) && host!=format!("localhost:{}",s.port){return StatusCode::FORBIDDEN.into_response();}
    if let Some(origin)=headers.get(header::ORIGIN) {
        let origin=origin.to_str().unwrap_or("");
        if origin!=format!("http://127.0.0.1:{}",s.port) && origin!=format!("http://localhost:{}",s.port) && !(s.dev && origin=="http://127.0.0.1:1420"){return StatusCode::FORBIDDEN.into_response();}
    }
    let path=r.uri().path();
    if path.starts_with("/api/") || path=="/mcp" {
        let prefs=match s.core.db.need("preferences","default"){Ok(v)=>v,Err(_)=>return StatusCode::INTERNAL_SERVER_ERROR.into_response()};
        if path=="/mcp" && prefs["mcpEnabled"]!=true || path.starts_with("/api/") && prefs["webEnabled"]!=true {return StatusCode::NOT_FOUND.into_response();}
        let expected=if path=="/mcp"{&s.mcp_token}else{&s.web_token};
        let auth=headers.get(header::AUTHORIZATION).and_then(|v|v.to_str().ok()).and_then(|v|v.strip_prefix("Bearer ")).unwrap_or("");
        if !equals(auth,expected){return (StatusCode::UNAUTHORIZED,Json(json!({"error":"会话密钥无效"}))).into_response();}
    }
    let mut response=next.run(r).await;
    response.headers_mut().insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));
    response.headers_mut().insert("x-content-type-options",header::HeaderValue::from_static("nosniff"));
    response.headers_mut().insert("referrer-policy",header::HeaderValue::from_static("no-referrer"));
    response.headers_mut().insert("content-security-policy",header::HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' data: https:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'"));
    response
}
async fn execute(State(s):State<HttpState>,Json(input):Json<Value>)->Response {
    let op=text(&input,"operation");
    if ["resolve_approval","connection_config","register_build_runner","remove_build_runner"].contains(&op){return (StatusCode::FORBIDDEN,Json(json!({"error":"该操作仅允许在桌面工作台执行"}))).into_response();}
    if op=="save_preferences" {let old=s.core.db.need("preferences","default").unwrap_or(Value::Null);if ["mcpEnabled","mcpAllowWrites","autostart","agentLanEnabled","agentLanPort"].iter().any(|key|old[*key]!=input["args"]["preferences"][*key]) {return (StatusCode::FORBIDDEN,Json(json!({"error":"MCP 权限、开机启动与执行器监听只允许在桌面端修改"}))).into_response();}}
    match s.core.dispatch(op,input["args"].clone()).await {
        Ok(v)=>Json(json!({"result":v})).into_response(),Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response(),
    }
}
async fn mcp(State(s):State<HttpState>,headers:header::HeaderMap,Json(input):Json<Value>)->Response {s.core.mcp_http(headers,input).await}
impl Core {
    fn service_token(&self,kind:&str)->Result<String>{
        if kind=="web" {if let Ok(token)=std::env::var("UNIACTION_DEV_TOKEN"){check(token.len()>=32,"开发会话密钥过短")?;return Ok(token);}}
        let key=format!("service:{kind}");
        if let Ok(token)=self.secrets.get(&key){return Ok(token);}
        let token=format!("{}{}",id().replace('-',""),id().replace('-',""));self.secrets.set(&key,&token)?;Ok(token)
    }
    pub async fn sync_server(self:&Arc<Self>)->Result<()> {
        let mut handle=self.server.lock().await;let p=self.db.need("preferences","default")?;
        if p["webEnabled"]!=true && p["mcpEnabled"]!=true {if let Some(h)=handle.take(){let _=h.shutdown.send(());}return Ok(());}
        if handle.is_some(){return Ok(());}
        let port=self.server_port.load(std::sync::atomic::Ordering::Relaxed);
        let listener=tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST,port)).await.map_err(|e|format!("无法启动本机服务（端口 {port}）：{e}"))?;
        let port=listener.local_addr().map_err(|e|e.to_string())?.port();self.server_port.store(port,std::sync::atomic::Ordering::Relaxed);
        let state=HttpState {core:self.clone(),port,web_token:self.service_token("web")?,mcp_token:self.service_token("mcp")?,dev:std::env::var_os("UNIACTION_DEV_TOKEN").is_some()};
        let dist=std::env::var_os("UNIACTION_DIST").map(PathBuf::from).or_else(||{
            std::env::current_exe().ok().and_then(|exe|exe.parent().map(|parent|parent.join("_up_/dist"))).filter(|dir|dir.join("index.html").is_file())
        }).unwrap_or_else(||PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist"));
        let routes=Router::new().route("/api/execute",post(execute)).route("/mcp",post(mcp)).fallback_service(tower_http::services::ServeDir::new(&dist).not_found_service(tower_http::services::ServeFile::new(dist.join("index.html"))))
            .layer(DefaultBodyLimit::max(2*1024*1024)).layer(middleware::from_fn_with_state(state.clone(),guard)).with_state(state);
        let (tx,rx)=tokio::sync::oneshot::channel();*handle=Some(ServerHandle{shutdown:tx,port});
        let core=self.clone();tokio::spawn(async move {let result=axum::serve(listener,routes).with_graceful_shutdown(async{let _=rx.await;}).await;if let Err(e)=result{let _=core.event("system","error","本机服务异常退出",&e.to_string(),None);}});
        Ok(())
    }
    pub fn connection_config(&self,kind:&str)->Result<Value>{
        check(["web","mcp"].contains(&kind),"未知连接类型")?;
        let port=self.server_port.load(std::sync::atomic::Ordering::Relaxed);let token=self.service_token(kind)?;
        if kind=="mcp"{Ok(json!({"mcpServers":{"uniaction":{"url":format!("http://127.0.0.1:{port}/mcp"),"headers":{"Authorization":format!("Bearer {token}")}}}}))}
        else{Ok(json!({"url":format!("http://127.0.0.1:{port}"),"sessionToken":token}))}
    }
}
