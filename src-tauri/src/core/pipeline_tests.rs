use super::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
struct MockGit {
    sha: String,
    existing_tag_sha: Arc<Mutex<Option<String>>>,
    created_tags: Arc<Mutex<Vec<(String, String)>>>,
}

async fn mock_commit(State(s): State<MockGit>) -> impl IntoResponse {
    Json(json!({ "sha": s.sha }))
}

async fn mock_get_tag(State(s): State<MockGit>, Path((_owner, _repo, _tag)): Path<(String, String, String)>) -> impl IntoResponse {
    match s.existing_tag_sha.lock().unwrap().clone() {
        Some(sha) => (StatusCode::OK, Json(json!({ "object": { "sha": sha } }))).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn mock_create_ref(State(s): State<MockGit>, Json(body): Json<Value>) -> impl IntoResponse {
    let r = body["ref"].as_str().unwrap_or("").to_string();
    let sha = body["sha"].as_str().unwrap_or("").to_string();
    s.created_tags.lock().unwrap().push((r, sha));
    (StatusCode::CREATED, Json(json!({ "ok": true })))
}

async fn start_mock_git(state: MockGit) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new()
        .route("/repos/{owner}/{repo}/commits/{git_ref}", get(mock_commit))
        .route("/repos/{owner}/{repo}/git/ref/tags/{*tag}", get(mock_get_tag))
        .route("/repos/{owner}/{repo}/git/refs", post(mock_create_ref))
        .with_state(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

fn test_core(base_url: &str) -> (tempfile::TempDir, Arc<Core>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut core = Core::open(dir.path().to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets = secrets::Secrets::memory();
    let aid = "acc-mock".to_string();
    let pid = format!("{aid}:1");
    core.secrets.set("account:acc-mock", "mock-fixture-token-123456").unwrap();
    core.db.put("accounts", &json!({
        "id": aid,
        "provider": "github",
        "name": "Mock",
        "baseUrl": base_url,
        "authType": "pat",
        "secretRef": "account:acc-mock",
        "status": "healthy",
        "username": "tester",
    })).unwrap();
    core.db.put("projects", &json!({
        "id": pid,
        "accountId": aid,
        "externalId": "1",
        "fullName": "acme/demo",
        "defaultBranch": "main",
        "enabled": true,
    })).unwrap();
    (dir, core, aid, pid)
}

#[test]
fn migration_v2_to_v3_preserves_existing_records() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("legacy.sqlite3");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(include_str!("../../migrations/001_initial.sql")).unwrap();
        conn.execute_batch(include_str!("../../migrations/002_project_pages.sql")).unwrap();
        conn.execute(
            "INSERT INTO accounts(id,provider,name,base_url,auth_type,secret_ref,status,data_json) VALUES('a1','github','Personal','https://api.github.com','pat','ref1','healthy','{\"id\":\"a1\",\"provider\":\"github\"}')",
            [],
        ).unwrap();
    }
    let db = db::Db::open(&db_path).unwrap();
    assert_eq!(db.all("accounts").unwrap().len(), 1);
    assert!(db.all("build_profiles").unwrap().is_empty());
    assert!(db.all("pipeline_runs").unwrap().is_empty());
}

#[test]
fn profile_and_tag_validation_rules() {
    assert!(pipelines::validate_profile(&json!({
        "name": "macOS App",
        "kind": "app",
        "platform": "macos",
        "repository": "acme/demo",
        "defaultRef": "main",
        "executor": "agent",
        "runnerLabel": "mac-local",
        "recipeKey": "app-macos",
        "enabled": true,
    })).is_ok());

    assert!(pipelines::validate_profile(&json!({
        "name": "Bad Repo",
        "kind": "app",
        "platform": "macos",
        "repository": "not-a-repo",
        "defaultRef": "main",
        "executor": "agent",
        "runnerLabel": "mac-local",
        "recipeKey": "app-macos",
    })).is_err());

    assert!(pipelines::validate_profile(&json!({
        "name": "Linux CI",
        "kind": "app",
        "platform": "linux",
        "repository": "acme/demo",
        "defaultRef": "main",
        "executor": "github",
        "runnerLabel": "github-linux",
        "recipeKey": "app-linux",
    })).is_err());

    let tag = pipelines::make_build_tag("app", "1.2.3", "42", "12345678-abcd", "macos").unwrap();
    assert_eq!(tag, "builds/app/1.2.3-42/12345678/macos");
    assert!(tag.starts_with("builds/"));
}

#[test]
fn runner_token_is_hashed_and_stripped_from_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().to_path_buf()).unwrap();
    let registered = core.register_build_runner(&json!({
        "name": "Studio Mac",
        "label": "mac-local",
        "platform": "macos",
    })).unwrap();
    let token = registered["token"].as_str().unwrap();
    let rid = registered["runner"]["id"].as_str().unwrap();
    assert!(token.len() >= 32);
    assert!(registered["runner"].get("tokenHash").is_none());

    let stored = core.db.need("build_runners", rid).unwrap();
    assert_eq!(text(&stored, "tokenHash"), pipelines::sha256_hex(token));
    assert_ne!(text(&stored, "tokenHash"), token);

    let snap = core.pipeline_snapshot().unwrap();
    assert!(snap["runners"][0].get("tokenHash").is_none());
}

#[tokio::test]
async fn chain_plan_idempotency_tags_gate_retry_and_logs() {
    let sha = "a".repeat(40);
    let mock = MockGit {
        sha: sha.clone(),
        existing_tag_sha: Arc::new(Mutex::new(None)),
        created_tags: Arc::new(Mutex::new(Vec::new())),
    };
    let (base, server) = start_mock_git(mock.clone()).await;
    let (_dir, core, aid, pid) = test_core(&base);

    let dep_profile = core.save_build_profile(&json!({
        "accountId": aid, "projectId": pid, "name": "macOS Dep", "kind": "dependency",
        "platform": "macos", "repository": "acme/demo", "defaultRef": "main",
        "executor": "agent", "runnerLabel": "mac-local", "recipeKey": "dep-macos", "enabled": true,
    })).unwrap();
    let app_profile = core.save_build_profile(&json!({
        "accountId": aid, "projectId": pid, "name": "macOS App", "kind": "app",
        "platform": "macos", "repository": "acme/demo", "defaultRef": "main",
        "executor": "agent", "runnerLabel": "mac-local", "recipeKey": "app-macos", "enabled": true,
    })).unwrap();

    // Chain mode without matching dependency must fail.
    let bad = core.create_pipeline_plan(&json!({
        "requestId": uuid::Uuid::new_v4().to_string(),
        "mode": "chain", "version": "1.0.0", "buildNumber": "10",
        "createTags": false, "profileIds": [app_profile["id"]],
    })).await;
    assert!(bad.is_err());

    let req_id = uuid::Uuid::new_v4().to_string();
    let plan_input = json!({
        "requestId": req_id,
        "mode": "chain", "version": "1.0.0", "buildNumber": "10",
        "createTags": true,
        "profileIds": [dep_profile["id"], app_profile["id"]],
    });
    let plan = core.create_pipeline_plan(&plan_input).await.unwrap();
    let run_id = text(&plan, "id").to_string();
    assert_eq!(text(&plan, "status"), "draft");
    assert_eq!(plan["jobs"].as_array().unwrap().len(), 2);

    // Same requestId + same payload returns existing run idempotently.
    let again = core.create_pipeline_plan(&plan_input).await.unwrap();
    assert_eq!(text(&again, "id"), run_id);

    // Same requestId + different payload fails with conflict.
    let mut conflict_input = plan_input.clone();
    conflict_input["version"] = json!("1.0.1");
    assert!(core.create_pipeline_plan(&conflict_input).await.is_err());

    // Start creates builds/* tags and queues only dependency jobs first.
    let started = core.pipeline_action(&run_id, "start").await.unwrap();
    assert_eq!(text(&started, "status"), "running");
    assert_eq!(mock.created_tags.lock().unwrap().len(), 2);
    assert!(mock.created_tags.lock().unwrap().iter().all(|(r, _)| r.starts_with("refs/tags/builds/")));
    let jobs = started["jobs"].as_array().unwrap();
    let dep_job = jobs.iter().find(|j| text(j, "kind") == "dependency").unwrap();
    let app_job = jobs.iter().find(|j| text(j, "kind") == "app").unwrap();
    assert_eq!(text(dep_job, "status"), "queued");
    assert_eq!(text(app_job, "status"), "held");

    // Simulate dependency job failure and retry.
    let mut dep_mut = core.db.need("pipeline_jobs", text(dep_job, "id")).unwrap();
    dep_mut["status"] = json!("failed");
    core.db.put("pipeline_jobs", &dep_mut).unwrap();
    let retried = core.retry_pipeline_job(&run_id, text(dep_job, "id")).unwrap();
    let dep_retried = retried["jobs"].as_array().unwrap().iter().find(|j| text(j, "kind") == "dependency").unwrap();
    assert_eq!(dep_retried["attempt"], 2);
    assert_eq!(text(dep_retried, "sourceSha"), sha);

    // Logs are idempotent per (job_id, attempt, seq).
    core.db.append_pipeline_logs(text(dep_job, "id"), 2, &[(1, "stdout".into(), "step 1".into()), (1, "stdout".into(), "dup".into())]).unwrap();
    let logs = core.db.pipeline_logs(text(dep_job, "id"), 2, 0, 50).unwrap();
    assert_eq!(logs.as_array().unwrap().len(), 1);
    assert_eq!(text(&logs[0], "text"), "step 1");

    // Finish dependency job attempt 2 -> refresh puts chain into waiting_approval.
    let mut dep_done = core.db.need("pipeline_jobs", text(dep_job, "id")).unwrap();
    dep_done["status"] = json!("succeeded");
    core.db.put("pipeline_jobs", &dep_done).unwrap();
    let waiting = core.refresh_pipeline_run(&run_id).unwrap();
    assert_eq!(text(&waiting, "status"), "waiting_approval");
    let gate_events: Vec<_> = core.db.all("events").unwrap().into_iter().filter(|e| text(e, "kind") == "approval" && text(e, "level") == "warning").collect();
    assert_eq!(gate_events.len(), 1);
    // Repeated refresh while still waiting must not emit duplicate notifications.
    let _ = core.refresh_pipeline_run(&run_id).unwrap();
    let gate_events_after: Vec<_> = core.db.all("events").unwrap().into_iter().filter(|e| text(e, "kind") == "approval" && text(e, "level") == "warning").collect();
    assert_eq!(gate_events_after.len(), 1);

    // Approving without package artifact fails.
    assert!(core.pipeline_action(&run_id, "approve").await.is_err());

    // Register package artifact for dependency attempt 2 and approve gate.
    core.db.put("artifacts", &json!({
        "id": "art-dep-1", "projectName": "acme/demo", "name": "native-macos.tar.gz",
        "kind": "archive", "role": "package", "jobId": text(dep_job, "id"),
        "attempt": 2, "platform": "macos", "sizeBytes": 128, "sha256": "b".repeat(64),
        "origin": "local", "createdAt": now(),
    })).unwrap();
    let approved = core.pipeline_action(&run_id, "approve").await.unwrap();
    assert_eq!(text(&approved, "status"), "running");
    let app_after = approved["jobs"].as_array().unwrap().iter().find(|j| text(j, "kind") == "app").unwrap();
    assert_eq!(text(app_after, "status"), "queued");
    assert_eq!(app_after["dependencies"].as_array().unwrap().len(), 1);

    // Adopted dependency job cannot be retried even if somehow marked failed.
    let mut dep_fail = core.db.need("pipeline_jobs", text(dep_job, "id")).unwrap();
    dep_fail["status"] = json!("failed");
    core.db.put("pipeline_jobs", &dep_fail).unwrap();
    assert!(core.retry_pipeline_job(&run_id, text(dep_job, "id")).is_err());

    // Cancel marks queued app job as canceled.
    let canceled = core.pipeline_action(&run_id, "cancel").await.unwrap();
    assert_eq!(text(&canceled, "status"), "canceled");
    server.abort();
}
