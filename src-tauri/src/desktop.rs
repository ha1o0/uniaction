use crate::core::{Core,models::*};
use serde_json::Value;
use std::sync::Arc;
use tauri::{Emitter,Manager};

struct DesktopState { tray_available: bool }

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[tauri::command]
async fn execute(app:tauri::AppHandle,state:tauri::State<'_,Arc<Core>>,operation:String,args:Value)->Result<Value> {
    use tauri_plugin_autostart::ManagerExt;
    let old=state.db.need("preferences","default")?;
    let changed=operation=="save_preferences" && old["autostart"]!=args["preferences"]["autostart"];
    if changed {if args["preferences"]["autostart"]==true{app.autolaunch().enable()}else{app.autolaunch().disable()}.map_err(|e|e.to_string())?;}
    let result=state.dispatch(&operation,args).await;
    if result.is_err() && changed {let _=if old["autostart"]==true{app.autolaunch().enable()}else{app.autolaunch().disable()};}
    result
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .invoke_handler(tauri::generate_handler![execute])
        .setup(|app| {
            let root=app.path().app_data_dir()?;
            if let Ok(resources)=app.path().resource_dir(){let packaged=resources.join("_up_/dist");if packaged.exists(){std::env::set_var("UNIACTION_DIST",packaged);}}
            let core=Core::open(root).map_err(std::io::Error::other)?;
            app.manage(core.clone());
            let background=core.clone();tauri::async_runtime::spawn(async move{background.start_background();});
            let handle=app.handle().clone();
            let mut rx=core.event_sender.subscribe();
            tauri::async_runtime::spawn(async move {loop{match rx.recv().await {Ok(event)=>{if event["notification"]==true {use tauri_plugin_notification::NotificationExt;let _=handle.notification().builder().title(text(&event,"title")).body(text(&event,"detail")).show();}else{let _=handle.emit("workspace-changed",&event);}},Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>continue,Err(_)=>break}}});
            let show=tauri::menu::MenuItem::with_id(app,"show","打开 Uniaction",true,None::<&str>)?;
            let quit=tauri::menu::MenuItem::with_id(app,"quit","退出",true,None::<&str>)?;
            let menu=tauri::menu::Menu::with_items(app,&[&show,&quit])?;
            let mut tray=tauri::tray::TrayIconBuilder::new().tooltip("Uniaction · Build & Release Hub").menu(&menu).on_menu_event(|app,event| {
                match event.id.as_ref() {
                    "show"=>show_main_window(app),
                    "quit"=>app.exit(0),_=>(),
                }
            }).on_tray_icon_event(|tray,event| {if matches!(event,tauri::tray::TrayIconEvent::DoubleClick {..}) {show_main_window(tray.app_handle());}});
            if let Some(icon)=app.default_window_icon(){tray=tray.icon(icon.clone());}
            let tray_available = match tray.build(app) {
                Ok(_) => true,
                Err(_) => {
                    let _ = core.event("system", "warning", "系统托盘不可用", "关闭窗口时将退出应用。请检查桌面的托盘支持。", None);
                    false
                }
            };
            app.manage(DesktopState { tray_available });
            // Keychain authorization can pause setup. Start navigation only once the core is ready.
            let main_window = app.config().app.windows.iter().find(|window| window.label == "main")
                .ok_or_else(|| std::io::Error::other("缺少主窗口配置"))?;
            let window = tauri::WebviewWindowBuilder::from_config(app, main_window)?.build()?;
            let _ = window.set_focus();
            Ok(())
        })
        .on_window_event(|window,event| {
            if let tauri::WindowEvent::CloseRequested{api,..}=event {
                let core=window.state::<Arc<Core>>();
                let tray_available = window.state::<DesktopState>().tray_available;
                if tray_available && core.db.need("preferences","default").map(|v|v["closeToTray"]==true).unwrap_or(false) {api.prevent_close();let _=window.hide();}
            }
        })
        .build(tauri::generate_context!()).expect("failed to build Uniaction")
        .run(|app,event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_main_window(app),
            tauri::RunEvent::Exit => app.state::<Arc<Core>>().stop_all(),
            _ => (),
        });
}
