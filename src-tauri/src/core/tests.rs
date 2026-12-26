use super::*;
use serde_json::json;

#[test]
fn schema_is_idempotent_and_accounts_are_isolated(){
    let dir=tempfile::tempdir().unwrap();let db=db::Db::open(&dir.path().join("test.sqlite")).unwrap();
    for aid in ["personal","work"] {
        db.put("accounts",&json!({"id":aid,"provider":"github","name":aid,"baseUrl":"https://api.github.com","authType":"pat","secretRef":aid,"status":"healthy"})).unwrap();
        db.put("projects",&json!({"id":format!("{aid}:42"),"accountId":aid,"externalId":"42","fullName":"owner/repo","enabled":true})).unwrap();
    }
    assert_eq!(db.all("projects").unwrap().len(),2);
    db.delete("accounts","personal").unwrap();
    assert_eq!(db.all("projects").unwrap().len(),1);
    assert_eq!(db.all("projects").unwrap()[0]["accountId"],"work");
    drop(db);assert_eq!(db::Db::open(&dir.path().join("test.sqlite")).unwrap().all("accounts").unwrap().len(),1);
}
#[test]
fn log_cursor_preserves_stream_and_order(){
    let dir=tempfile::tempdir().unwrap();let db=db::Db::open(&dir.path().join("test.sqlite")).unwrap();
    db.put("build_runs",&json!({"id":"run","sourceType":"local","status":"running","startedAt":now()})).unwrap();
    db.append_logs("run",&[("stdout".into(),"one".into()),("stderr".into(),"error: test".into())]).unwrap();
    db.append_logs("run",&[("stdout".into(),"three".into())]).unwrap();
    let logs=db.logs("run",1,1).unwrap();assert_eq!(logs[0]["seq"],2);assert_eq!(logs[0]["stream"],"stderr");
    assert!(db.logs("missing",0,100).unwrap().as_array().unwrap().is_empty());
}
#[test]
fn credentials_are_redacted_and_not_in_metadata(){
    let secrets=secrets::Secrets::memory();secrets.set("account","fixture-sensitive-value").unwrap();
    let text=secrets.redact("fixture-sensitive-value token=private-value ghp_123456abcdef");
    assert!(!text.contains("fixture-sensitive-value"));assert!(!text.contains("private-value"));assert!(!text.contains("ghp_"));
}
#[test]
fn urls_and_artifact_names_are_validated(){
    assert_eq!(providers::base_url("github","https://github.com").unwrap(),"https://api.github.com");
    assert_eq!(providers::base_url("github","https://git.company.test").unwrap(),"https://git.company.test/api/v3");
    assert!(providers::base_url("github","https://token:secret@github.com").is_err());
    assert!(providers::base_url("github","file:///etc/passwd").is_err());
    assert!(!artifacts::safe_filename("../../escape.exe").contains('/'));
    assert_eq!(models::status("FAILURE"),"failed");assert_eq!(models::status("in_progress"),"running");
}

#[tokio::test]
async fn github_two_accounts_refresh_logs_and_download_end_to_end(){
    use axum::{routing::any,Router,extract::Request,http::StatusCode,response::{IntoResponse,Response}};
    use std::io::Write;
    async fn upstream(request:Request)->Response {
        let path=request.uri().path().strip_prefix("/api/v3").unwrap_or(request.uri().path());let auth=request.headers().get("authorization").and_then(|h|h.to_str().ok()).unwrap_or("");
        if auth=="Bearer expired-fixture" {return StatusCode::UNAUTHORIZED.into_response();}
        if !auth.starts_with("Bearer "){return StatusCode::FORBIDDEN.into_response();}
        let body=match path {
            "/user"=>json!({"id":1,"login":"fixture-user"}),
            "/user/repos"=>json!([{"id":42,"full_name":"owner/repo","default_branch":"main"}]),
            "/repos/owner/repo/actions/runs"=>json!({"workflow_runs":[{"id":123,"display_title":"Fixture build","head_branch":"main","head_sha":"abcdef0","status":"completed","conclusion":"failure","created_at":"2026-12-17T10:00:00Z","updated_at":"2026-12-17T10:01:00Z"}]}),
            "/repos/owner/repo/actions/runs/123/artifacts"=>json!({"artifacts":[{"id":77,"name":"release","size_in_bytes":7,"created_at":"2026-12-17T10:00:00Z"}]}),
            "/repos/owner/repo/actions/runs/123/logs"=>{
                let mut zip=zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));zip.start_file("build.txt",zip::write::SimpleFileOptions::default()).unwrap();zip.write_all(b"Compiling app\nerror: failed with token=private-secret\n").unwrap();return zip.finish().unwrap().into_inner().into_response();
            },
            "/repos/owner/repo/actions/artifacts/77/zip"=>return b"fixture".to_vec().into_response(),
            _=>return StatusCode::NOT_FOUND.into_response(),
        };
        axum::Json(body).into_response()
    }
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=listener.local_addr().unwrap();
    let server=tokio::spawn(async move{axum::serve(listener,Router::new().fallback(any(upstream))).await.unwrap();});
    let dir=tempfile::tempdir().unwrap();let mut core=Core::open(dir.path().to_path_buf()).unwrap();Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();
    for name in ["Personal","Organization"] {
        let a=core.save_account(&json!({"provider":"github","name":name,"baseUrl":format!("http://{addr}"),"token":"fixture-good-token"})).await.unwrap();
        assert!(a.get("token").is_none());
        let projects=core.discover_projects(text(&a,"id")).await.unwrap();
        let mut p=projects[0].clone();p["enabled"]=json!(true);core.db.put("projects",&p).unwrap();
    }
    let result=core.refresh().await.unwrap();assert_eq!(result["accounts"],2);assert_eq!(result["runs"],2);
    let runs=core.db.all("build_runs").unwrap();assert_ne!(runs[0]["id"],runs[1]["id"]);
    let run=&runs[0];
    assert!(core.trigger(&json!({"projectId":run["projectId"],"branch":"main","workflowId":"42","confirmed":false})).await.unwrap_err().contains("确认"));
    core.fetch_run_details(text(run,"id")).await.unwrap();
    let logs=core.db.logs(text(run,"id"),0,100).unwrap();assert!(logs.to_string().contains("[REDACTED]"));assert!(!logs.to_string().contains("private-secret"));
    let artifacts=core.db.all("artifacts").unwrap();let artifact=core.download_artifact(text(&artifacts[0],"id")).await.unwrap();
    assert_eq!(std::fs::read(text(&artifact,"localPath")).unwrap(),b"fixture");assert_eq!(text(&artifact,"sha256").len(),64);
    let second=core.db.all("accounts").unwrap()[1].clone();core.secrets.set(text(&second,"secretRef"),"expired-fixture").unwrap();
    let result=core.refresh().await.unwrap();assert_eq!(result["accounts"],1);assert_eq!(result["errors"].as_array().unwrap().len(),1);
    assert_eq!(core.db.need("accounts",text(&second,"id")).unwrap()["status"],"expired");
    server.abort();
}

#[tokio::test]
async fn local_processes_stream_collect_and_cancel_without_deleting_sources(){
    let dir=tempfile::tempdir().unwrap();let work=dir.path().join("work");std::fs::create_dir_all(&work).unwrap();
    let core=Core::open(dir.path().join("state")).unwrap();
    #[cfg(windows)] let command="echo fixture-artifact> result.bin & echo stdout-ready & echo error: fixture-stderr 1>&2";
    #[cfg(not(windows))] let command="printf fixture-artifact > result.bin; echo stdout-ready; echo 'error: fixture-stderr' >&2";
    let task=core.save_local_task(&json!({"id":"","name":"Fixture local","cwd":work,"command":command,"branch":"local","artifactGlobs":["*.bin"]})).unwrap();
    let run=core.start_local_task(text(&task,"id")).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10),async {loop {if core.db.all("artifacts").unwrap().len()==1{break;}tokio::time::sleep(std::time::Duration::from_millis(25)).await;}}).await.unwrap();
    assert_eq!(core.db.need("build_runs",text(&run,"id")).unwrap()["status"],"success");
    let logs=core.db.logs(text(&run,"id"),0,100).unwrap();assert!(logs.to_string().contains("stdout-ready"));assert!(logs.as_array().unwrap().iter().any(|v|v["stream"]=="stderr"));
    let artifact=core.db.all("artifacts").unwrap()[0].clone();assert_eq!(text(&artifact,"sha256").len(),64);assert!(work.join("result.bin").exists());
    let bad=core.save_local_task(&json!({"name":"escape","cwd":work,"command":"echo no","artifactGlobs":["../*.bin"]}));assert!(bad.is_err());
    #[cfg(windows)] let wait_command="ping -n 30 127.0.0.1 > nul";
    #[cfg(not(windows))] let wait_command="sleep 30";
    let task=core.save_local_task(&json!({"name":"Cancel fixture","cwd":work,"command":wait_command,"artifactGlobs":[]})).unwrap();
    let run=core.start_local_task(text(&task,"id")).await.unwrap();assert!(core.start_local_task(text(&task,"id")).await.is_err());
    core.cancel_local(text(&run,"id")).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10),async{loop{if core.db.need("build_runs",text(&run,"id")).unwrap()["status"]=="cancelled"{break;}tokio::time::sleep(std::time::Duration::from_millis(25)).await;}}).await.unwrap();
    assert!(work.join("result.bin").exists());
}

#[cfg(windows)]
#[tokio::test]
async fn windows_process_job_cancels_descendants_after_the_leader_exits(){
    let dir=tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("child.cmd"),"@echo off\necho ready>child-ready.txt\nping -n 30 127.0.0.1 >nul\necho unexpected>orphan-finished.txt\n").unwrap();
    let command=super::local::shell("start \"\" /B cmd.exe /D /C child.cmd",dir.path());
    let (mut child,control)=super::process::spawn(command).unwrap();
    let leader=tokio::time::timeout(std::time::Duration::from_secs(10),child.inner_mut().wait()).await.unwrap().unwrap();assert!(leader.success());
    tokio::time::timeout(std::time::Duration::from_secs(10),async{while !dir.path().join("child-ready.txt").exists(){tokio::time::sleep(std::time::Duration::from_millis(25)).await;}}).await.unwrap();
    assert!(child.try_wait().unwrap().is_none());control.terminate().unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5),child.wait()).await.unwrap().unwrap();assert!(child.try_wait().unwrap().is_some());assert!(!dir.path().join("orphan-finished.txt").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn unix_process_group_cancels_descendants_after_the_leader_exits(){
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("child.sh"), "echo ready > child-ready.txt\nsleep 2\necho unexpected > orphan-finished.txt\n").unwrap();
    let command = super::local::shell("sh child.sh &", dir.path());
    let (mut child, control) = super::process::spawn(command).unwrap();
    let leader = tokio::time::timeout(std::time::Duration::from_secs(5), child.inner_mut().wait()).await.unwrap().unwrap();
    assert!(leader.success());
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !dir.path().join("child-ready.txt").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    control.terminate().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2200)).await;
    assert!(!dir.path().join("orphan-finished.txt").exists(), "The descendant must stop before it can write its output");
}

#[tokio::test]
async fn release_streams_verified_file_and_webhook_is_filtered(){
    use axum::{Router,routing::any,extract::{Request,State},http::StatusCode,response::{IntoResponse,Response}};
    #[derive(Clone)] struct Fixture{base:String,received:Arc<Mutex<Vec<(String,Vec<u8>)>>>}
    async fn handler(State(f):State<Fixture>,r:Request)->Response {
        let path=r.uri().path().to_string();let method=r.method().clone();let data=axum::body::to_bytes(r.into_body(),1048576).await.unwrap().to_vec();
        f.received.lock().unwrap().push((format!("{method} {path}"),data));
        match (method.as_str(),path.as_str()) {
            ("GET","/api/v3/repos/o/r/releases/tags/v1")=>StatusCode::NOT_FOUND.into_response(),
            ("POST","/api/v3/repos/o/r/releases")=>axum::Json(json!({"id":1,"upload_url":format!("{}/upload{{?name}}",f.base),"html_url":format!("{}/release/v1",f.base),"assets":[]})).into_response(),
            ("POST","/upload") | ("POST","/webhook")=>axum::Json(json!({"ok":true})).into_response(),
            _=>StatusCode::NOT_FOUND.into_response(),
        }
    }
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());let received=Arc::new(Mutex::new(vec![]));let f=Fixture{base:base.clone(),received:received.clone()};
    let server=tokio::spawn(async move{axum::serve(listener,Router::new().fallback(any(handler)).with_state(f)).await.unwrap();});
    let dir=tempfile::tempdir().unwrap();let mut core=Core::open(dir.path().join("state")).unwrap();Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();core.secrets.set("fixture","not-a-real-token").unwrap();
    core.db.put("accounts",&json!({"id":"a","provider":"github","name":"fixture","baseUrl":format!("{base}/api/v3"),"authType":"pat","secretRef":"fixture","status":"healthy"})).unwrap();
    core.db.put("projects",&json!({"id":"p","accountId":"a","externalId":"1","fullName":"o/r","defaultBranch":"main","enabled":true})).unwrap();
    let file=dir.path().join("app.bin");std::fs::write(&file,b"release-fixture").unwrap();let artifact=core.register_artifact(&file,None).await.unwrap();
    let mut input=json!({"artifactIds":[artifact["id"]],"accountId":"a","projectId":"p","tag":"v1","draft":false,"confirmed":false});
    assert!(core.publish_release(&input).await.is_err());assert!(received.lock().unwrap().is_empty());
    input["draft"]=json!(true);core.publish_release(&input).await.unwrap();
    assert_eq!(received.lock().unwrap().iter().find(|(p,_)|p=="POST /upload").unwrap().1,b"release-fixture");
    std::fs::write(&file,b"rebuilt-source").unwrap();assert_eq!(std::fs::read(text(&artifact,"localPath")).unwrap(),b"release-fixture");
    std::fs::write(text(&artifact,"localPath"),b"tampered").unwrap();assert!(core.publish_release(&input).await.unwrap_err().contains("修改"));
    core.save_notification_rule(&json!({"name":"failures","enabled":true,"channelType":"webhook","template":"slack","webhookUrl":format!("{base}/webhook"),"filters":{"events":["build.failed"]}})).unwrap();
    assert!(!json!(core.db.all("notification_rules").unwrap()).to_string().contains("/webhook"));
    core.start_notifications();core.event("build","success","ignored","fixture",None).unwrap();core.event("build","error","failure fixture","reason",None).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3),async{loop{if received.lock().unwrap().iter().any(|(p,_)|p=="POST /webhook"){break;}tokio::time::sleep(std::time::Duration::from_millis(25)).await;}}).await.unwrap();
    assert_eq!(received.lock().unwrap().iter().filter(|(p,_)|p=="POST /webhook").count(),1);server.abort();
}

#[tokio::test]
async fn production_deploy_requires_confirmation_and_cache_cleanup_stays_contained(){
    let dir=tempfile::tempdir().unwrap();let core=Core::open(dir.path().join("state")).unwrap();
    let source=dir.path().join("app.bin");std::fs::write(&source,b"deploy fixture").unwrap();let artifact=core.register_artifact(&source,None).await.unwrap();
    #[cfg(windows)] let command="copy /Y \"%UNIACTION_ARTIFACT%\" deployed.bin";
    #[cfg(not(windows))] let command="cp \"$UNIACTION_ARTIFACT\" deployed.bin";
    let target=core.save_target(&json!({"name":"Production fixture","type":"custom_command","env":"prod","requireConfirm":false,"config":{"command":command,"cwd":dir.path()}})).unwrap();
    assert_eq!(target["requireConfirm"],true);assert!(core.deploy(text(&artifact,"id"),text(&target,"id"),false).await.is_err());assert!(!dir.path().join("deployed.bin").exists());
    core.deploy(text(&artifact,"id"),text(&target,"id"),true).await.unwrap();assert_eq!(std::fs::read(dir.path().join("deployed.bin")).unwrap(),b"deploy fixture");assert_eq!(core.db.all("deployments").unwrap()[0]["status"],"success");
    assert!(core.clear_artifact_cache(text(&artifact,"id")).await.is_err());assert!(source.exists());
    let mut remote=artifact.clone();remote["id"]=json!("remote");remote["origin"]=json!("remote");remote["localPath"]=json!(source);core.db.put("artifacts",&remote).unwrap();assert!(core.clear_artifact_cache("remote").await.is_err());assert!(source.exists());
    let cache=core.root.join("artifacts/cache.bin");std::fs::write(&cache,b"cache").unwrap();remote["localPath"]=json!(cache);core.db.put("artifacts",&remote).unwrap();core.clear_artifact_cache("remote").await.unwrap();assert!(!cache.exists());assert!(source.exists());assert_eq!(std::fs::read(text(&artifact,"localPath")).unwrap(),b"deploy fixture");
    assert!(core.save_target(&json!({"name":"bad","type":"ssh","env":"dev","config":{"host":"-oProxyCommand=bad","username":"deploy","remotePath":"/srv"}})).is_err());
}

#[tokio::test]
async fn gitlab_and_nested_jenkins_jobs_share_the_provider_contract(){
    use axum::{Router,routing::any,extract::Request,http::StatusCode,response::{IntoResponse,Response}};
    async fn handler(r:Request)->Response{
        let p=r.uri().path();let v=match p {
            "/api/v4/user"=>json!({"id":1,"username":"fixture"}),
            "/api/v4/projects"=>json!([{"id":9,"path_with_namespace":"team/repo","default_branch":"main"}]),
            "/api/v4/projects/9/pipelines"=>json!([{"id":8,"name":"GitLab build","ref":"feature/test","sha":"abcdef0","status":"success","created_at":"2026-12-17T10:00:00Z","updated_at":"2026-12-17T10:02:00Z"}]),
            "/whoAmI/api/json"=>json!({"authenticated":true,"name":"fixture"}),
            "/api/json"=>json!({"jobs":[{"name":"Folder","_class":"com.cloudbees.hudson.plugins.folder.Folder"}]}),
            "/job/Folder/api/json"=>json!({"jobs":[{"name":"Application","_class":"org.jenkinsci.plugins.workflow.multibranch.WorkflowMultiBranchProject"}]}),
            "/job/Folder/job/Application/api/json"=>json!({"jobs":[{"name":"feature%2Ftest","_class":"org.jenkinsci.plugins.workflow.job.WorkflowJob"}]}),
            "/job/Folder/job/Application/job/feature%252Ftest/api/json"=>json!({"builds":[{"number":7,"displayName":"Nested Jenkins build","result":"SUCCESS","building":false,"timestamp":1797501600000_i64,"duration":50000}]}),
            _=>return StatusCode::NOT_FOUND.into_response(),
        };axum::Json(v).into_response()
    }
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let base=format!("http://{}",listener.local_addr().unwrap());let server=tokio::spawn(async move{axum::serve(listener,Router::new().fallback(any(handler))).await.unwrap();});
    let dir=tempfile::tempdir().unwrap();let mut core=Core::open(dir.path().to_path_buf()).unwrap();Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();
    for provider in ["gitlab","jenkins"]{
        let a=core.save_account(&json!({"provider":provider,"name":provider,"baseUrl":base,"username":"fixture","token":"fixture-token"})).await.unwrap();
        let mut result=core.project_page(&json!({"accountId":a["id"]})).await.unwrap();
        let mut projects=result["items"].as_array().unwrap().clone();
        while result["hasNext"]==true {result=core.project_page(&json!({"accountId":a["id"],"page":result["page"].as_u64().unwrap()+1})).await.unwrap();projects.extend(result["items"].as_array().unwrap().clone());}
        assert_eq!(projects.len(),1);
        let runs=core.list_runs(text(&projects[0],"id")).await.unwrap();assert_eq!(runs[0]["status"],"success");assert_eq!(runs[0]["provider"],provider);
        if provider=="jenkins"{assert_eq!(projects[0]["fullName"],"Folder/Application/feature%2Ftest");}
    }
    server.abort();
}

#[tokio::test]
async fn mcp_http_enforces_auth_origin_desktop_approval_and_idempotency(){
    let dir=tempfile::tempdir().unwrap();let mut core=Core::open(dir.path().to_path_buf()).unwrap();Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();core.server_port.store(0,std::sync::atomic::Ordering::Relaxed);
    let mut prefs=core.db.need("preferences","default").unwrap();prefs["mcpEnabled"]=json!(true);prefs["webEnabled"]=json!(true);core.db.put("preferences",&prefs).unwrap();core.sync_server().await.unwrap();
    let config=core.connection_config("mcp").unwrap();let url=config["mcpServers"]["uniaction"]["url"].as_str().unwrap();let auth=config["mcpServers"]["uniaction"]["headers"]["Authorization"].as_str().unwrap();
    let request=json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}});
    assert_eq!(core.client.post(url).json(&request).send().await.unwrap().status(),401);
    assert_eq!(core.client.post(url).header("Authorization",auth).header("Origin","https://evil.example").json(&request).send().await.unwrap().status(),403);
    let initialized:serde_json::Value=core.client.post(url).header("Authorization",auth).json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}})).send().await.unwrap().json().await.unwrap();assert_eq!(initialized["result"]["protocolVersion"],"2025-11-25");
    let listed:Value=core.client.post(url).header("Authorization",auth).json(&request).send().await.unwrap().json().await.unwrap();assert!(listed["result"]["tools"].as_array().unwrap().len()>=10);
    let modern=json!({"jsonrpc":"2.0","id":2,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}});
    assert_eq!(core.client.post(url).header("Authorization",auth).header("MCP-Protocol-Version","2026-07-28").json(&modern).send().await.unwrap().status(),400);
    let discovery:Value=core.client.post(url).header("Authorization",auth).header("MCP-Protocol-Version","2026-07-28").header("Mcp-Method","server/discover").json(&modern).send().await.unwrap().json().await.unwrap();assert_eq!(discovery["result"]["resultType"],"complete");
    let marker=dir.path().join("mcp-ran.txt");let task=core.save_local_task(&json!({"name":"Approved fixture","cwd":dir.path(),"command":"echo approved> mcp-ran.txt","artifactGlobs":[]})).unwrap();
    let call=json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"run_local_build","arguments":{"taskId":task["id"],"requestKey":"one-operation"}}});
    let blocked:Value=core.client.post(url).header("Authorization",auth).json(&call).send().await.unwrap().json().await.unwrap();assert_eq!(blocked["result"]["isError"],true);assert!(!marker.exists());
    prefs["mcpAllowWrites"]=json!(true);core.db.put("preferences",&prefs).unwrap();
    let accepted:Value=core.client.post(url).header("Authorization",auth).json(&call).send().await.unwrap().json().await.unwrap();let accepted:Value=serde_json::from_str(accepted["result"]["content"][0]["text"].as_str().unwrap()).unwrap();let approval_id=accepted["approvalId"].as_str().unwrap();assert!(!marker.exists());assert_eq!(accepted["status"],"pending");
    let snapshot=core.snapshot().unwrap();assert!(snapshot["approvals"][0].get("args").is_none());assert!(snapshot["approvals"][0].get("bindings").is_none());
    let repeated:Value=core.client.post(url).header("Authorization",auth).json(&call).send().await.unwrap().json().await.unwrap();assert!(repeated["result"]["content"][0]["text"].as_str().unwrap().contains(approval_id));assert_eq!(core.db.all("approvals").unwrap().len(),1);
    let web=core.connection_config("web").unwrap();let execute=format!("{}/api/execute",web["url"].as_str().unwrap());
    assert_eq!(core.client.post(url).bearer_auth(web["sessionToken"].as_str().unwrap()).json(&request).send().await.unwrap().status(),401);
    assert_eq!(core.client.post(&execute).header("Authorization",auth).json(&json!({"operation":"snapshot"})).send().await.unwrap().status(),401);
    assert_eq!(core.client.post(url).header("Authorization",auth).header("Host","other.example").json(&request).send().await.unwrap().status(),403);
    let snapshot:Value=core.client.post(&execute).bearer_auth(web["sessionToken"].as_str().unwrap()).json(&json!({"operation":"snapshot"})).send().await.unwrap().json().await.unwrap();assert!(snapshot["result"]["accounts"].is_array());
    let mut elevated=prefs.clone();elevated["mcpAllowWrites"]=json!(false);assert_eq!(core.client.post(&execute).bearer_auth(web["sessionToken"].as_str().unwrap()).json(&json!({"operation":"save_preferences","args":{"preferences":elevated}})).send().await.unwrap().status(),403);assert_eq!(core.db.need("preferences","default").unwrap()["mcpAllowWrites"],true);
    assert_eq!(core.client.post(&execute).bearer_auth(web["sessionToken"].as_str().unwrap()).json(&json!({"operation":"resolve_approval","args":{"id":approval_id,"approve":true}})).send().await.unwrap().status(),403);assert!(!marker.exists());
    core.resolve_approval(approval_id,true).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5),async{while !marker.exists(){tokio::time::sleep(std::time::Duration::from_millis(20)).await;}}).await.unwrap();assert!(core.resolve_approval(approval_id,true).await.is_err());
    core.stop_all();prefs["mcpEnabled"]=json!(false);prefs["webEnabled"]=json!(false);core.db.put("preferences",&prefs).unwrap();core.sync_server().await.unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=4)]
async fn mcp_approval_rejects_configuration_changes_and_expiry_without_execution(){
    async fn call(core:&Arc<Core>,url:&str,auth:&str,name:&str,args:Value)->Value {
        let response:Value=core.client.post(url).header("Authorization",auth).json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).send().await.unwrap().json().await.unwrap();
        assert_eq!(response["result"]["isError"],false,"{response}");serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
    let dir=tempfile::tempdir().unwrap();let mut core=Core::open(dir.path().join("state")).unwrap();Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();core.server_port.store(0,std::sync::atomic::Ordering::Relaxed);
    let mut prefs=core.db.need("preferences","default").unwrap();prefs["mcpEnabled"]=json!(true);prefs["mcpAllowWrites"]=json!(true);core.db.put("preferences",&prefs).unwrap();core.sync_server().await.unwrap();
    let config=core.connection_config("mcp").unwrap();let url=config["mcpServers"]["uniaction"]["url"].as_str().unwrap();let auth=config["mcpServers"]["uniaction"]["headers"]["Authorization"].as_str().unwrap();
    let marker=dir.path().join("guarded.txt");let mut task=core.save_local_task(&json!({"name":"Guarded fixture","cwd":dir.path(),"command":"echo approved> guarded.txt","artifactGlobs":[]})).unwrap();
    let malformed:Value=core.client.post(url).header("Authorization",auth).json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"publish_artifact","arguments":{"artifactId":"missing","accountId":"missing","projectId":"missing","tag":"v1","draft":"true","requestKey":"malformed"}}})).send().await.unwrap().json().await.unwrap();assert_eq!(malformed["result"]["isError"],true);assert!(malformed["result"]["content"][0]["text"].as_str().unwrap().contains("argument type"));assert!(core.db.all("approvals").unwrap().is_empty());
    let args=json!({"taskId":task["id"],"requestKey":"same-concurrent-request"});
    let requests=(0..16).map(|_|call(&core,url,auth,"run_local_build",args.clone()));let responses=futures_util::future::join_all(requests).await;
    assert_eq!(core.db.all("approvals").unwrap().len(),1);let approval_id=text(&responses[0],"approvalId");assert!(responses.iter().all(|r|text(r,"approvalId")==approval_id));assert!(!marker.exists());
    task["command"]=json!("echo changed> guarded.txt");core.save_local_task(&task).unwrap();
    assert!(core.resolve_approval(approval_id,true).await.unwrap_err().contains("配置已变化"));assert!(!marker.exists());core.resolve_approval(approval_id,false).await.unwrap();
    let response=call(&core,url,auth,"run_local_build",json!({"taskId":task["id"],"requestKey":"expired-request"})).await;let expired_id=text(&response,"approvalId");
    let mut expired=core.db.need("approvals",expired_id).unwrap();expired["createdAt"]=json!((chrono::Utc::now()-chrono::Duration::minutes(31)).to_rfc3339());core.db.put("approvals",&expired).unwrap();
    assert!(core.resolve_approval(expired_id,true).await.unwrap_err().contains("30 分钟"));assert!(!marker.exists());assert_eq!(core.resolve_approval(expired_id,false).await.unwrap()["status"],"rejected");
    let response=call(&core,url,auth,"run_local_build",json!({"taskId":task["id"],"requestKey":"writes-revoked"})).await;
    prefs["mcpAllowWrites"]=json!(false);core.db.put("preferences",&prefs).unwrap();assert!(core.resolve_approval(text(&response,"approvalId"),true).await.is_err());assert!(!marker.exists());
    prefs["mcpEnabled"]=json!(false);core.db.put("preferences",&prefs).unwrap();core.sync_server().await.unwrap();
}

#[tokio::test]
async fn rate_limit_protections_etag_backoff_low_quota_and_persistence() {
    use axum::{extract::{Request, State}, http::StatusCode, response::{IntoResponse, Response}, routing::any, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Clone, Default)]
    struct Mock {
        calls: Arc<Mutex<Vec<(String, Option<String>)>>>,
        mode: Arc<Mutex<String>>,
        runs_etag: Arc<AtomicUsize>,
    }
    async fn handler(State(s): State<Mock>, req: Request) -> Response {
        let path = req.uri().path().to_string();
        let inm = req.headers().get("if-none-match").and_then(|v| v.to_str().ok()).map(str::to_string);
        s.calls.lock().unwrap().push((path.clone(), inm.clone()));
        let mode = s.mode.lock().unwrap().clone();
        if mode == "secondary" {
            return (StatusCode::FORBIDDEN, axum::Json(json!({"message":"Secondary rate limit"}))).into_response();
        }
        if mode == "gitlab_resettime" {
            let reset = (chrono::Utc::now() + chrono::Duration::seconds(180)).to_rfc2822();
            return (StatusCode::TOO_MANY_REQUESTS, [("ratelimit-resettime", reset)], axum::Json(json!({"message":"Too Many Requests"}))).into_response();
        }
        let etag = format!("\"runs-{}\"", s.runs_etag.load(Ordering::SeqCst));
        if path.ends_with("/actions/runs") && inm.as_deref() == Some(&etag) {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        let mut resp = if path.ends_with("/user") {
            axum::Json(json!({"id":1,"login":"u"})).into_response()
        } else {
            axum::Json(json!({"workflow_runs":[{"id":1,"display_title":"CI","head_branch":"main","head_sha":"abc","status":"completed","conclusion":"success","created_at":"2026-12-26T00:00:00Z","updated_at":"2026-12-26T00:01:00Z"}]})).into_response()
        };
        if path.ends_with("/actions/runs") {
            resp.headers_mut().insert("etag", etag.parse().unwrap());
            if mode == "low_quota" {
                resp.headers_mut().insert("x-ratelimit-limit", "5000".parse().unwrap());
                resp.headers_mut().insert("x-ratelimit-remaining", "20".parse().unwrap());
                resp.headers_mut().insert("x-ratelimit-reset", (chrono::Utc::now().timestamp() + 300).to_string().parse().unwrap());
            }
        }
        resp
    }
    let mock = Mock::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router_mock = mock.clone();
    let server = tokio::spawn(async move { axum::serve(listener, Router::new().fallback(any(handler)).with_state(router_mock)).await.unwrap(); });

    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path().to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets = secrets::Secrets::memory();
    core.secrets.set("s", "fixture-tok").unwrap();
    core.db.put("accounts", &json!({"id":"a","provider":"github","name":"GH","baseUrl":format!("{base}/api/v3"),"username":"u","authType":"pat","secretRef":"s","status":"healthy","lastCheckedAt":now()})).unwrap();
    core.db.put("projects", &json!({"id":"a:1","accountId":"a","externalId":"1","fullName":"u/r1","defaultBranch":"main","enabled":true})).unwrap();
    core.db.put("projects", &json!({"id":"a:2","accountId":"a","externalId":"2","fullName":"u/r2","defaultBranch":"main","enabled":true})).unwrap();

    // 1. Healthy recently-checked account skips redundant GET /user and caches ETag for list_runs.
    let r1 = core.refresh_inner(true).await.unwrap();
    assert_eq!(r1["runs"], 2);
    assert!(mock.calls.lock().unwrap().iter().all(|(p, _)| !p.ends_with("/user")), "healthy recent account must skip redundant GET /user");

    // 2. Second refresh sends If-None-Match and receives 304 without dropping DB rows.
    let r2 = core.refresh_inner(true).await.unwrap();
    assert_eq!(r2["runs"], 0);
    assert_eq!(core.db.all("build_runs").unwrap().len(), 2);
    assert!(mock.calls.lock().unwrap().iter().any(|(p, inm)| p.contains("u/r1/actions/runs") && inm.as_deref() == Some("\"runs-0\"")));

    // 3. Low quota pauses background refresh but allows explicit manual refresh.
    mock.runs_etag.store(1, Ordering::SeqCst);
    *mock.mode.lock().unwrap() = "low_quota".into();
    let _ = core.refresh_inner(true).await.unwrap();
    assert!(core.is_background_throttled("a").is_some());
    let before = mock.calls.lock().unwrap().len();
    let _ = core.refresh_inner(true).await.unwrap();
    assert_eq!(mock.calls.lock().unwrap().len(), before, "background refresh must pause under low quota");
    let _ = core.refresh_inner(false).await.unwrap();
    assert!(mock.calls.lock().unwrap().len() > before, "manual refresh remains available under soft low-quota reserve");

    // 4. Exponential backoff on repeated secondary 403 rate limits.
    core.clear_account_rate_state("a");
    *mock.mode.lock().unwrap() = "secondary".into();
    let e1 = core.list_runs("a:1").await.unwrap_err();
    assert!(e1.contains("60"), "first secondary backoff should be 60s, got {e1}");
    core.api_cooldowns.lock().unwrap().clear();
    let e2 = core.list_runs("a:1").await.unwrap_err();
    assert!(e2.contains("120"), "second secondary backoff should double to 120s, got {e2}");

    // 5. GitLab RateLimit-ResetTime persists across restart & refresh breaks immediately on rate limit.
    core.clear_account_rate_state("a");
    *mock.mode.lock().unwrap() = "gitlab_resettime".into();
    let before = mock.calls.lock().unwrap().len();
    let r = core.refresh().await.unwrap();
    assert_eq!(r["errors"].as_array().unwrap().len(), 1, "refresh must break immediately after rate limit error");
    assert_eq!(mock.calls.lock().unwrap().len(), before + 1);
    drop(core);
    let reopened = Core::open(dir.path().to_path_buf()).unwrap();
    assert!(reopened.is_background_throttled("a").is_some(), "persisted cooldown must survive restart");

    server.abort();
}
