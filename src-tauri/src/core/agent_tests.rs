use super::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;

async fn spawn_agent_http(core: Arc<Core>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = agent_server::build_agent_router(core);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await;
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

#[tokio::test]
async fn agent_api_full_lease_log_upload_download_and_expiry_flow() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path().to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets = secrets::Secrets::memory();
    let aid = "acc-a".to_string();
    let pid = format!("{aid}:1");
    let sha = "c".repeat(40);
    core.secrets.set("account:acc-a", "fixture-token-abcdef").unwrap();
    core.db.put("accounts", &json!({
        "id": aid, "provider": "github", "name": "Mock", "baseUrl": "http://127.0.0.1:9",
        "authType": "pat", "secretRef": "account:acc-a", "status": "healthy", "username": "u"
    })).unwrap();
    core.db.put("projects", &json!({
        "id": pid, "accountId": aid, "externalId": "1", "fullName": "acme/demo",
        "defaultBranch": "main", "enabled": true
    })).unwrap();

    // Default agent LAN listener must remain disabled.
    assert_eq!(core.agent_server_status().unwrap()["enabled"], false);

    let (base, server) = spawn_agent_http(core.clone()).await;
    let client = reqwest::Client::new();

    // Register runner and verify invalid token is rejected.
    let reg = core.register_build_runner(&json!({
        "name": "Win Box", "label": "win-local", "platform": "windows"
    })).unwrap();
    let token = text(&reg, "token").to_string();
    let runner_id = text(&reg["runner"], "id").to_string();

    let bad = client.get(format!("{base}/api/v1/build-agent/identity"))
        .bearer_auth("wrong-token-1234567890")
        .send().await.unwrap();
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);

    let ident: Value = client.get(format!("{base}/api/v1/build-agent/identity"))
        .bearer_auth(&token)
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(text(&ident, "id"), runner_id);
    assert!(ident.get("tokenHash").is_none());

    // Heartbeat registers recipe capability.
    let hb = client.post(format!("{base}/api/v1/build-agent/heartbeat"))
        .bearer_auth(&token)
        .json(&json!({ "recipes": [{ "name": "app-win", "acceptsDependencies": false }] }))
        .send().await.unwrap();
    assert_eq!(hb.status(), StatusCode::OK);

    // Seed a queued agent job.
    let profile = core.save_build_profile(&json!({
        "accountId": aid, "projectId": pid, "name": "Win App", "kind": "app",
        "platform": "windows", "repository": "acme/demo", "defaultRef": "main",
        "executor": "agent", "runnerLabel": "win-local", "recipeKey": "app-win", "enabled": true
    })).unwrap();
    let run_id = "run-agent-1";
    let job_id = "job-agent-1";
    core.db.put("pipeline_runs", &json!({
        "id": run_id, "requestId": uuid::Uuid::new_v4().to_string(), "requestHash": "h",
        "mode": "app", "version": "1.0.0", "buildNumber": "7", "createTags": false,
        "status": "running", "createdAt": now()
    })).unwrap();
    core.db.put("pipeline_jobs", &json!({
        "id": job_id, "runId": run_id, "profileId": profile["id"], "profileSnapshot": profile,
        "kind": "app", "platform": "windows", "sourceSha": sha, "tag": "",
        "status": "queued", "attempt": 1, "dependencies": []
    })).unwrap();

    // Claim assigns lease and strips leaseHash.
    let lease: Value = client.post(format!("{base}/api/v1/build-agent/claim"))
        .bearer_auth(&token)
        .json(&json!({}))
        .send().await.unwrap().json().await.unwrap();
    let lease_token = text(&lease, "leaseToken").to_string();
    assert!(lease["job"].get("leaseHash").is_none());
    assert_eq!(text(&lease["spec"], "source_sha"), sha);

    // Single-slot enforcement: second claim returns null.
    let second: Value = client.post(format!("{base}/api/v1/build-agent/claim"))
        .bearer_auth(&token)
        .json(&json!({}))
        .send().await.unwrap().json().await.unwrap();
    assert!(second.is_null());

    // Wrong lease token is rejected with 409.
    let stale = client.post(format!("{base}/api/v1/build-agent/jobs/{job_id}/report"))
        .bearer_auth(&token)
        .json(&json!({ "attempt": 1, "leaseToken": "bad", "status": "running", "logs": [] }))
        .send().await.unwrap();
    assert_eq!(stale.status(), StatusCode::CONFLICT);

    // Running report stores redacted idempotent logs.
    let ok_run = client.post(format!("{base}/api/v1/build-agent/jobs/{job_id}/report"))
        .bearer_auth(&token)
        .json(&json!({
            "attempt": 1, "leaseToken": lease_token, "status": "running",
            "logs": [
                { "seq": 0, "stream": "stdout", "text": "building token=leak-123456" },
                { "seq": 0, "stream": "stdout", "text": "duplicate" }
            ]
        }))
        .send().await.unwrap();
    assert_eq!(ok_run.status(), StatusCode::OK);
    let logs = core.db.pipeline_logs(job_id, 1, -1, 50).unwrap();
    assert_eq!(logs.as_array().unwrap().len(), 1);
    assert!(!text(&logs[0], "text").contains("leak-123456"));
    assert!(text(&logs[0], "text").contains("[REDACTED]"));

    // Final succeeded report without package artifact is rejected.
    let no_pkg = client.post(format!("{base}/api/v1/build-agent/jobs/{job_id}/report"))
        .bearer_auth(&token)
        .json(&json!({ "attempt": 1, "leaseToken": lease_token, "status": "succeeded", "artifacts": [] }))
        .send().await.unwrap();
    assert_eq!(no_pkg.status(), StatusCode::BAD_REQUEST);

    // Final report with package artifact succeeds and registers uploadable artifact.
    let payload_bytes = b"installer-bytes-ok".to_vec();
    let payload_sha = pipelines::sha256_hex("installer-bytes-ok");
    let fin: Value = client.post(format!("{base}/api/v1/build-agent/jobs/{job_id}/report"))
        .bearer_auth(&token)
        .json(&json!({
            "attempt": 1, "leaseToken": lease_token, "status": "succeeded", "logs": [],
            "artifacts": [{
                "name": "app-setup.exe", "role": "package",
                "size": payload_bytes.len(), "sha256": payload_sha, "localPath": "/tmp/app-setup.exe"
            }]
        }))
        .send().await.unwrap().json().await.unwrap();
    assert_eq!(text(&fin, "status"), "succeeded");
    let aid_art = text(&fin["artifacts"][0], "id").to_string();

    // Tampered upload is rejected.
    let bad_up = client.put(format!("{base}/api/v1/build-agent/artifacts/{aid_art}/data"))
        .bearer_auth(&token)
        .body(b"corrupted-bytes-xx".to_vec())
        .send().await.unwrap();
    assert_eq!(bad_up.status(), StatusCode::BAD_REQUEST);

    // Exact upload marks stored=true and download returns identical bytes.
    let good_up = client.put(format!("{base}/api/v1/build-agent/artifacts/{aid_art}/data"))
        .bearer_auth(&token)
        .body(payload_bytes.clone())
        .send().await.unwrap();
    assert_eq!(good_up.status(), StatusCode::OK);
    assert_eq!(core.db.need("artifacts", &aid_art).unwrap()["stored"], true);

    let dl = client.get(format!("{base}/api/v1/build-agent/artifacts/{aid_art}/data"))
        .bearer_auth(&token)
        .send().await.unwrap().bytes().await.unwrap();
    assert_eq!(dl.as_ref(), payload_bytes.as_slice());

    // Run transitions to succeeded.
    assert_eq!(text(&core.db.need("pipeline_runs", run_id).unwrap(), "status"), "succeeded");

    // Disabled runner is denied immediately.
    core.update_build_runner(&runner_id, true).unwrap();
    let denied = client.get(format!("{base}/api/v1/build-agent/identity"))
        .bearer_auth(&token)
        .send().await.unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    // Expired lease transitions running job to interrupted during reconcile.
    core.db.put("pipeline_jobs", &json!({
        "id": "job-exp", "runId": run_id, "profileId": profile["id"], "profileSnapshot": profile,
        "kind": "app", "platform": "windows", "sourceSha": sha, "tag": "",
        "status": "running", "attempt": 1, "runnerId": runner_id,
        "leaseUntil": "2020-01-01T00:00:00.000Z", "dependencies": []
    })).unwrap();
    core.reconcile_pipelines().await.unwrap();
    assert_eq!(text(&core.db.need("pipeline_jobs", "job-exp").unwrap(), "status"), "interrupted");
    server.abort();
}

#[derive(Clone)]
struct MockActions {
    dispatches: Arc<Mutex<Vec<Value>>>,
    ext_status: Arc<Mutex<String>>,
    marker: Arc<Mutex<String>>,
    canceled: Arc<Mutex<bool>>,
}

#[tokio::test]
async fn github_actions_active_polling_serializes_syncs_logs_and_registers_artifacts() {
    let state = MockActions {
        dispatches: Arc::new(Mutex::new(Vec::new())),
        ext_status: Arc::new(Mutex::new("in_progress".into())),
        marker: Arc::new(Mutex::new(String::new())),
        canceled: Arc::new(Mutex::new(false)),
    };

    async fn handle_dispatch(State(s): State<MockActions>, Json(body): Json<Value>) -> impl IntoResponse {
        *s.marker.lock().unwrap() = text(&body["inputs"], "request_id").to_string();
        s.dispatches.lock().unwrap().push(body);
        StatusCode::NO_CONTENT
    }
    async fn handle_runs(State(s): State<MockActions>) -> impl IntoResponse {
        let m = s.marker.lock().unwrap().clone();
        let st = s.ext_status.lock().unwrap().clone();
        let conc = if st == "completed" { json!("success") } else { Value::Null };
        Json(json!({ "workflow_runs": [{ "id": 9001, "display_title": format!("Build {m}"), "status": st, "conclusion": conc, "html_url": "https://github.com/acme/demo/actions/runs/9001" }] }))
    }
    async fn handle_run(State(s): State<MockActions>, Path((_o, _r, _id)): Path<(String, String, String)>) -> impl IntoResponse {
        let m = s.marker.lock().unwrap().clone();
        let st = s.ext_status.lock().unwrap().clone();
        let conc = if st == "completed" { json!("success") } else { Value::Null };
        Json(json!({ "id": 9001, "display_title": format!("Build {m}"), "status": st, "conclusion": conc, "html_url": "https://github.com/acme/demo/actions/runs/9001" }))
    }
    async fn handle_jobs() -> impl IntoResponse {
        Json(json!({ "jobs": [{ "name": "linux-build", "status": "in_progress", "conclusion": null, "steps": [{ "name": "Compile", "status": "in_progress", "conclusion": null }] }] }))
    }
    async fn handle_artifacts() -> impl IntoResponse {
        let digest = format!("sha256:{}", "d".repeat(64));
        Json(json!({ "artifacts": [{ "id": 55, "name": "app-linux.AppImage", "size_in_bytes": 1024, "digest": digest, "expired": false }] }))
    }
    async fn handle_cancel(State(s): State<MockActions>) -> impl IntoResponse {
        *s.canceled.lock().unwrap() = true;
        StatusCode::ACCEPTED
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new()
        .route("/repos/{owner}/{repo}/actions/workflows/{wf}/dispatches", post(handle_dispatch))
        .route("/repos/{owner}/{repo}/actions/workflows/{wf}/runs", get(handle_runs))
        .route("/repos/{owner}/{repo}/actions/runs/{id}", get(handle_run))
        .route("/repos/{owner}/{repo}/actions/runs/{id}/jobs", get(handle_jobs))
        .route("/repos/{owner}/{repo}/actions/runs/{id}/artifacts", get(handle_artifacts))
        .route("/repos/{owner}/{repo}/actions/runs/{id}/cancel", post(handle_cancel))
        .with_state(state.clone());
    let server = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });

    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path().to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets = secrets::Secrets::memory();
    core.secrets.set("account:gh", "fixture-gh-token-123456").unwrap();
    core.db.put("accounts", &json!({
        "id": "gh", "provider": "github", "name": "GH", "baseUrl": format!("http://127.0.0.1:{port}"),
        "authType": "pat", "secretRef": "account:gh", "status": "healthy", "username": "u"
    })).unwrap();
    let pid = "gh:1";
    core.db.put("projects", &json!({
        "id": pid, "accountId": "gh", "externalId": "1", "fullName": "acme/demo",
        "defaultBranch": "main", "enabled": true
    })).unwrap();
    let profile = core.save_build_profile(&json!({
        "accountId": "gh", "projectId": pid, "name": "Linux CI", "kind": "app",
        "platform": "linux", "repository": "acme/demo", "defaultRef": "main",
        "executor": "github", "runnerLabel": "github-linux", "recipeKey": "app-linux",
        "workflow": "build.yml", "workflowRef": "main", "enabled": true
    })).unwrap();

    // Queue 2 jobs on the same runnerLabel -> reconcile dispatches only 1!
    for (rid, jid) in [("run-gh-1", "job-gh-1"), ("run-gh-2", "job-gh-2")] {
        core.db.put("pipeline_runs", &json!({
            "id": rid, "requestId": uuid::Uuid::new_v4().to_string(), "requestHash": "h",
            "mode": "app", "version": "2.0.0", "buildNumber": "1", "createTags": false,
            "status": "running", "createdAt": now()
        })).unwrap();
        core.db.put("pipeline_jobs", &json!({
            "id": jid, "runId": rid, "profileId": profile["id"], "profileSnapshot": profile,
            "kind": "app", "platform": "linux", "sourceSha": "e".repeat(40), "tag": "",
            "status": "queued", "attempt": 1, "dependencies": []
        })).unwrap();
    }

    core.reconcile_pipelines().await.unwrap();
    assert_eq!(state.dispatches.lock().unwrap().len(), 1);
    assert_eq!(text(&core.db.need("pipeline_jobs", "job-gh-1").unwrap(), "status"), "dispatching");
    assert_eq!(text(&core.db.need("pipeline_jobs", "job-gh-2").unwrap(), "status"), "queued");

    // Second reconcile finds run by marker and syncs step progress into pipeline_logs.
    core.reconcile_pipelines().await.unwrap();
    let j1 = core.db.need("pipeline_jobs", "job-gh-1").unwrap();
    assert_eq!(text(&j1, "status"), "running");
    assert_eq!(text(&j1, "externalId"), "9001");
    let logs = core.db.pipeline_logs("job-gh-1", 1, -1, 50).unwrap();
    assert!(logs[0]["text"].as_str().unwrap().contains("Compile"));

    // Mark completed -> remote artifact registered with digest and job succeeds.
    *state.ext_status.lock().unwrap() = "completed".into();
    core.reconcile_pipelines().await.unwrap();
    assert_eq!(text(&core.db.need("pipeline_jobs", "job-gh-1").unwrap(), "status"), "succeeded");
    let arts = core.db.all("artifacts").unwrap();
    let remote = arts.iter().find(|a| text(a, "jobId") == "job-gh-1").unwrap();
    assert_eq!(text(remote, "storageState"), "remote");
    assert_eq!(text(remote, "sha256"), "d".repeat(64));
    core.reconcile_pipelines().await.unwrap();
    assert_eq!(state.dispatches.lock().unwrap().len(), 2); // second queued job now dispatched!

    // Canceling an active GitHub job triggers remote cancel endpoint.
    let mut j2 = core.db.need("pipeline_jobs", "job-gh-2").unwrap();
    j2["status"] = json!("canceling");
    j2["externalId"] = json!("9001");
    core.db.put("pipeline_jobs", &j2).unwrap();
    *state.ext_status.lock().unwrap() = "in_progress".into();
    core.reconcile_pipelines().await.unwrap();
    assert!(*state.canceled.lock().unwrap());
    server.abort();
}
