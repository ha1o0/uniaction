use uniaction_core::core::{Core,models::*};
use serde_json::json;
#[tokio::main]
async fn main(){
    if let Err(error)=run().await{eprintln!("{error}");std::process::exit(1);}
}
async fn run()->Result<()> {
    let root=std::env::var_os("UNIACTION_DATA_DIR").map(std::path::PathBuf::from).unwrap_or_else(||dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("dev.uniaction.hub-server"));
    let port=std::env::var("UNIACTION_PORT").ok().map(|port|port.parse::<u16>().map_err(|_|"UNIACTION_PORT 无效")).transpose()?.unwrap_or(19421);
    if std::env::args().any(|arg|arg=="--print-connection") {
        let token=if let Ok(token)=std::env::var("UNIACTION_DEV_TOKEN"){check(token.len()>=32,"开发会话密钥过短")?;token}else{uniaction_core::core::secrets::Secrets::new().get("service:web")?};
        println!("{}",json!({"url":format!("http://127.0.0.1:{port}"),"sessionToken":token}));return Ok(());
    }
    let core=Core::open(root)?;
    let mut p=core.db.need("preferences","default")?;p["webEnabled"]=json!(true);core.db.put("preferences",&p)?;
    core.server_port.store(port,std::sync::atomic::Ordering::Relaxed);
    core.sync_server().await?;core.start_background();
    let config=core.connection_config("web")?;
    println!("Uniaction server: {}",text(&config,"url"));
    if std::env::var_os("UNIACTION_DEV_TOKEN").is_none(){println!("Use --print-connection locally to retrieve the connection credentials.");}
    tokio::signal::ctrl_c().await.map_err(|e|e.to_string())?;core.stop_all();Ok(())
}
