use super::{
    models::*,
    pipelines::{is_terminal_pipeline_status, sha256_hex, strip_job_secret, strip_runner_secret},
    runner::{is_allowed_lan_ip, AttemptSpec},
    secrets::redact_with,
    Core,
};
use axum::{
    body::Body,
    extract::{ConnectInfo, DefaultBodyLimit, Path, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, sync::Arc};
use tokio::io::AsyncWriteExt;

const MAX_ARTIFACT_UPLOAD_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const LEASE_DURATION_SECONDS: i64 = 90;

pub struct AgentServerHandle {
    pub shutdown: tokio::sync::oneshot::Sender<()>,
    pub port: u16,
}

#[derive(Clone)]
struct AgentState {
    core: Arc<Core>,
}

fn constant_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn lan_ip_strings(port: u16) -> Vec<String> {
    let mut urls = vec![format!("http://127.0.0.1:{port}")];
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        // Connect never sends packets; it only queries the OS routing table for the local LAN IP.
        if sock.connect("192.0.2.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip();
                if !ip.is_loopback() && is_allowed_lan_ip(ip) {
                    urls.push(format!("http://{ip}:{port}"));
                }
            }
        }
    }
    urls
}

async fn agent_auth_guard(
    State(state): State<AgentState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: axum::extract::Request,
    next: Next,
) -> Response {
    if !is_allowed_lan_ip(peer.ip()) {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "仅允许局域网或回环地址访问执行器接口" }))).into_response();
    }
    let bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .trim();
    if bearer.len() < 16 {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "缺少有效执行器令牌" }))).into_response();
    }
    let token_hash = sha256_hex(bearer);
    let runner = match state.core.db.runner_by_token_hash(&token_hash) {
        Ok(Some(r)) if r["disabled"] != true && constant_eq(text(&r, "tokenHash"), &token_hash) => r,
        _ => return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "执行器令牌无效或已停用" }))).into_response(),
    };
    req.extensions_mut().insert(runner);
    let mut res = next.run(req).await;
    res.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    res.headers_mut().insert("x-content-type-options", header::HeaderValue::from_static("nosniff"));
    res
}

async fn handle_identity(req: axum::extract::Request) -> impl IntoResponse {
    let runner = req.extensions().get::<Value>().cloned().unwrap_or(Value::Null);
    Json(strip_runner_secret(runner))
}

async fn handle_heartbeat(
    State(state): State<AgentState>,
    req: axum::extract::Request,
) -> Response {
    let mut runner = match req.extensions().get::<Value>() {
        Some(r) => r.clone(),
        None => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let body_bytes = match axum::body::to_bytes(req.into_body(), 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "请求体无效" }))).into_response(),
    };
    let payload: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
    if let Some(recipes) = payload.get("recipes") {
        if recipes.is_array() {
            runner["recipes"] = recipes.clone();
        }
    }
    runner["lastSeenAt"] = json!(now());
    if let Err(e) = state.core.db.put("build_runners", &runner) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
    }
    Json(strip_runner_secret(runner)).into_response()
}

async fn handle_claim(
    State(state): State<AgentState>,
    req: axum::extract::Request,
) -> Response {
    let runner = match req.extensions().get::<Value>() {
        Some(r) => r.clone(),
        None => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let body_bytes = match axum::body::to_bytes(req.into_body(), 256 * 1024).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "请求体无效" }))).into_response(),
    };
    let payload: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
    let requested_job = text(&payload, "jobId");
    let requested_attempt = payload["attempt"].as_i64().unwrap_or(1);

    match state.core.claim_pipeline_job(&runner, requested_job, requested_attempt).await {
        Ok(Some(lease)) => Json(lease).into_response(),
        Ok(None) => Json(Value::Null).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_report(
    State(state): State<AgentState>,
    Path(job_id): Path<String>,
    req: axum::extract::Request,
) -> Response {
    let runner = match req.extensions().get::<Value>() {
        Some(r) => r.clone(),
        None => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let body_bytes = match axum::body::to_bytes(req.into_body(), 4 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "上报体过大或无效" }))).into_response(),
    };
    let payload: Value = match serde_json::from_slice(&body_bytes) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "上报 JSON 无效" }))).into_response(),
    };
    match state.core.report_pipeline_job(&runner, &job_id, &payload) {
        Ok(res) => Json(res).into_response(),
        Err(e) => {
            let status = if e.contains("stale_lease") { StatusCode::CONFLICT } else { StatusCode::BAD_REQUEST };
            (status, Json(json!({ "error": e }))).into_response()
        }
    }
}

async fn handle_upload_artifact(
    State(state): State<AgentState>,
    Path(artifact_id): Path<String>,
    req: axum::extract::Request,
) -> Response {
    let runner = match req.extensions().get::<Value>() {
        Some(r) => r.clone(),
        None => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let mut artifact = match state.core.db.get("artifacts", &artifact_id) {
        Ok(Some(a)) => a,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(json!({ "error": "产物记录不存在" }))).into_response(),
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response(),
    };
    if text(&artifact, "runnerId") != text(&runner, "id") {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "仅所属执行器可上传此产物" }))).into_response();
    }
    let expected_size = artifact["sizeBytes"].as_u64().unwrap_or(0);
    let expected_sha = text(&artifact, "sha256").to_string();
    if expected_size > MAX_ARTIFACT_UPLOAD_BYTES || expected_sha.len() != 64 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "产物元数据无效" }))).into_response();
    }

    let folder = state.core.root.join("artifacts").join(&artifact_id);
    if let Err(e) = tokio::fs::create_dir_all(&folder).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    let safe_name = super::artifacts::safe_filename(text(&artifact, "name"));
    let final_path = folder.join(&safe_name);
    let tmp_path = folder.join(format!("{safe_name}.uploading"));
    let mut file = match tokio::fs::File::create(&tmp_path).await {
        Ok(f) => f,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response(),
    };

    let mut stream = req.into_body().into_data_stream();
    let mut hasher = Sha256::new();
    let mut written = 0u64;
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(_) => {
                let _ = tokio::fs::remove_file(&tmp_path).await;
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": "上传流中断" }))).into_response();
            }
        };
        written = written.saturating_add(bytes.len() as u64);
        if written > expected_size || written > MAX_ARTIFACT_UPLOAD_BYTES {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return (StatusCode::PAYLOAD_TOO_LARGE, Json(json!({ "error": "上传体积超过声明大小" }))).into_response();
        }
        hasher.update(&bytes);
        if let Err(e) = file.write_all(&bytes).await {
            let _ = tokio::fs::remove_file(&tmp_path).await;
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
        }
    }
    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    if written != expected_size || actual_sha != expected_sha {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "产物大小或 SHA-256 校验失败" }))).into_response();
    }
    if let Err(e) = tokio::fs::rename(&tmp_path, &final_path).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))).into_response();
    }
    artifact["stored"] = json!(true);
    artifact["storageState"] = json!("local");
    artifact["localPath"] = json!(final_path.to_string_lossy());
    if let Err(e) = state.core.db.put("artifacts", &artifact) {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e }))).into_response();
    }
    Json(json!({ "id": artifact_id, "stored": true, "sha256": actual_sha, "size": written })).into_response()
}

async fn handle_download_artifact(
    State(state): State<AgentState>,
    Path(artifact_id): Path<String>,
    req: axum::extract::Request,
) -> Response {
    let _runner = match req.extensions().get::<Value>() {
        Some(r) => r,
        None => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let artifact = match state.core.db.get("artifacts", &artifact_id) {
        Ok(Some(a)) => a,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    if artifact["stored"] != true {
        return (StatusCode::CONFLICT, Json(json!({ "error": "产物尚未同步至控制面" }))).into_response();
    }
    let path = match artifact["localPath"].as_str() {
        Some(p) => std::path::PathBuf::from(p),
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub fn build_agent_router(core: Arc<Core>) -> Router {
    let state = AgentState { core };
    Router::new()
        .route("/api/v1/build-agent/identity", get(handle_identity))
        .route("/api/v1/build-agent/heartbeat", post(handle_heartbeat))
        .route("/api/v1/build-agent/claim", post(handle_claim))
        .route("/api/v1/build-agent/jobs/{job_id}/report", post(handle_report))
        .route(
            "/api/v1/build-agent/artifacts/{artifact_id}/data",
            put(handle_upload_artifact).get(handle_download_artifact),
        )
        .layer(DefaultBodyLimit::max(MAX_ARTIFACT_UPLOAD_BYTES as usize))
        .layer(middleware::from_fn_with_state(state.clone(), agent_auth_guard))
        .with_state(state)
}

impl Core {
    pub fn agent_server_status(&self) -> Result<Value> {
        let p = self.db.need("preferences", "default")?;
        let enabled = p["agentLanEnabled"] == true;
        let port = p["agentLanPort"].as_u64().unwrap_or(19422) as u16;
        let urls = if enabled { lan_ip_strings(port) } else { Vec::new() };
        Ok(json!({ "enabled": enabled, "port": port, "urls": urls }))
    }

    pub async fn sync_agent_server(self: &Arc<Self>) -> Result<()> {
        let mut handle = self.agent_server.lock().await;
        let p = self.db.need("preferences", "default")?;
        let enabled = p["agentLanEnabled"] == true;
        let desired_port = p["agentLanPort"].as_u64().unwrap_or(19422) as u16;
        if !enabled {
            if let Some(h) = handle.take() {
                let _ = h.shutdown.send(());
            }
            return Ok(());
        }
        if let Some(existing) = handle.as_ref() {
            if existing.port == desired_port {
                return Ok(());
            }
            if let Some(old) = handle.take() {
                let _ = old.shutdown.send(());
            }
        }
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, desired_port))
            .await
            .map_err(|e| format!("无法启动执行器监听（端口 {desired_port}）：{e}"))?;
        let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let router = build_agent_router(self.clone());
        let (tx, rx) = tokio::sync::oneshot::channel();
        *handle = Some(AgentServerHandle { shutdown: tx, port: bound_port });
        let core = self.clone();
        tokio::spawn(async move {
            let service = router.into_make_service_with_connect_info::<SocketAddr>();
            let result = axum::serve(listener, service)
                .with_graceful_shutdown(async { let _ = rx.await; })
                .await;
            if let Err(e) = result {
                let _ = core.event("system", "error", "执行器监听异常退出", &e.to_string(), None);
            }
        });
        Ok(())
    }

    pub async fn claim_pipeline_job(&self, runner: &Value, requested_job: &str, requested_attempt: i64) -> Result<Option<Value>> {
        let _guard = self.pipeline_lock.lock().await;
        let runner_id = required(runner, "id")?;
        let runner_label = required(runner, "label")?;
        let all_jobs = self.db.all("pipeline_jobs")?;
        if all_jobs.iter().any(|j| text(j, "runnerId") == runner_id && matches!(text(j, "status"), "running" | "canceling")) {
            return Ok(None);
        }
        let mut caps = std::collections::HashMap::new();
        for item in runner["recipes"].as_array().unwrap_or(&Vec::new()) {
            let name = text(item, "name");
            if !name.is_empty() {
                caps.insert(name.to_string(), item["acceptsDependencies"] == true);
            }
        }
        for mut job in all_jobs {
            let snap = job["profileSnapshot"].clone();
            if text(&snap, "executor") != "agent" || text(&snap, "runnerLabel") != runner_label {
                continue;
            }
            if !requested_job.is_empty() {
                if text(&job, "id") != requested_job || job["attempt"].as_i64().unwrap_or(1) != requested_attempt {
                    continue;
                }
            } else if text(&job, "status") != "queued" {
                continue;
            }
            if !requested_job.is_empty() && text(&job, "status") != "queued" {
                continue;
            }
            let recipe_key = text(&snap, "recipeKey");
            let Some(&accepts_deps) = caps.get(recipe_key) else { continue; };
            let deps = job["dependencies"].as_array().cloned().unwrap_or_default();
            if !deps.is_empty() && !accepts_deps {
                continue;
            }
            let mut ready_deps = Vec::with_capacity(deps.len());
            let mut all_ready = true;
            for dep in deps {
                let stored = self.db.get("artifacts", text(&dep, "id"))?;
                match stored {
                    Some(a) if a["stored"] == true || text(&a, "runnerId") == runner_id => ready_deps.push(a),
                    _ => {
                        all_ready = false;
                        break;
                    }
                }
            }
            if !all_ready {
                continue;
            }

            let lease_token = format!("{}{}", id().replace('-', ""), id().replace('-', ""));
            let lease_until = (chrono::Utc::now() + chrono::Duration::seconds(LEASE_DURATION_SECONDS))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            job["status"] = json!("running");
            job["runnerId"] = json!(runner_id);
            job["leaseHash"] = json!(sha256_hex(&lease_token));
            job["leaseUntil"] = json!(lease_until);
            job["startedAt"] = json!(now());
            job["error"] = json!("");
            self.db.put("pipeline_jobs", &job)?;

            let run = self.db.need("pipeline_runs", text(&job, "runId"))?;
            let spec = AttemptSpec {
                run_id: text(&job, "runId").into(),
                job_id: text(&job, "id").into(),
                attempt: job["attempt"].as_i64().unwrap_or(1) as u64,
                repository: text(&snap, "repository").into(),
                clone_url: None,
                source_sha: text(&job, "sourceSha").into(),
                version: text(&run, "version").into(),
                build_number: text(&run, "buildNumber").into(),
                platform: text(&job, "platform").into(),
                recipe_key: recipe_key.into(),
                tag: text(&job, "tag").into(),
                dependencies: ready_deps
                    .iter()
                    .map(|a| super::runner::DependencyInput {
                        id: text(a, "id").into(),
                        name: text(a, "name").into(),
                        sha256: text(a, "sha256").into(),
                        size: a["sizeBytes"].as_u64().unwrap_or(0),
                        platform: text(a, "platform").into(),
                        runner_id: text(a, "runnerId").into(),
                        local_path: text(a, "localPath").into(),
                        stored: a["stored"] == true,
                    })
                    .collect(),
            };
            let _ = self.pipeline_event(text(&job, "runId"), Some(text(&job, "id")), runner_id, "claimed", text(runner, "name"));
            return Ok(Some(json!({
                "job": strip_job_secret(job),
                "spec": spec,
                "leaseToken": lease_token,
                "dependencies": ready_deps,
            })));
        }
        Ok(None)
    }

    pub fn report_pipeline_job(&self, runner: &Value, job_id: &str, report: &Value) -> Result<Value> {
        let runner_id = required(runner, "id")?;
        let mut job = self.db.need("pipeline_jobs", job_id)?;
        check(text(&job, "runnerId") == runner_id, "stale_lease")?;
        let attempt = report["attempt"].as_i64().unwrap_or(0);
        let token = required(report, "leaseToken")?;
        check(attempt == job["attempt"].as_i64().unwrap_or(1) && constant_eq(text(&job, "leaseHash"), &sha256_hex(token)), "stale_lease")?;

        let requested_status = required(report, "status")?;
        if is_terminal_pipeline_status(text(&job, "status")) {
            if text(&job, "status") == requested_status || (text(&job, "status") == "canceled" && requested_status != "running") {
                return Ok(json!({ "status": text(&job, "status"), "artifacts": [] }));
            }
            return Err("stale_lease".into());
        }
        if let Some(until) = job["leaseUntil"].as_str() {
            if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(until) {
                check(chrono::Utc::now() <= parsed.with_timezone(&chrono::Utc), "stale_lease")?;
            }
        }
        check(matches!(requested_status, "running" | "succeeded" | "failed" | "canceled"), "无效上报状态")?;

        let logs = report["logs"].as_array().cloned().unwrap_or_default();
        check(logs.len() <= 200, "单次日志上报过多")?;
        let mut rows = Vec::with_capacity(logs.len());
        for entry in &logs {
            let seq = entry["seq"].as_i64().unwrap_or(-1);
            let txt = text(entry, "text");
            check(seq >= 0 && txt.len() <= 16384, "日志条目无效")?;
            let stream = match text(entry, "stream") {
                "stderr" => "stderr",
                "system" => "system",
                _ => "stdout",
            };
            rows.push((seq, stream.to_string(), redact_with(txt, &[])));
        }
        self.db.append_pipeline_logs(job_id, attempt, &rows)?;

        if requested_status == "running" {
            let next_lease = (chrono::Utc::now() + chrono::Duration::seconds(LEASE_DURATION_SECONDS))
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            job["leaseUntil"] = json!(next_lease);
            self.db.put("pipeline_jobs", &job)?;
            return Ok(json!({ "status": text(&job, "status"), "artifacts": [] }));
        }

        let artifacts_in = report["artifacts"].as_array().cloned().unwrap_or_default();
        check(artifacts_in.len() <= 100, "产物上报数量超限")?;
        let packages = artifacts_in.iter().filter(|a| text(a, "role") == "package").count();
        check(requested_status != "succeeded" || packages > 0, "成功状态必须包含至少一个 package 产物")?;

        let mut registered = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let run = self.db.need("pipeline_runs", text(&job, "runId"))?;
        let repo_name = text(&job["profileSnapshot"], "repository").to_string();
        for a in &artifacts_in {
            let role = text(a, "role");
            let name = text(a, "name");
            let sha = text(a, "sha256");
            check(matches!(role, "package" | "log" | "provenance"), "无效产物角色")?;
            check(!name.is_empty() && name.len() <= 250 && super::artifacts::safe_filename(name) == name && seen.insert(name.to_string()), "产物文件名无效或重复")?;
            check(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()), "产物 SHA-256 无效")?;
            let size = a["size"].as_u64().unwrap_or(0);
            let aid = id();
            let stored = json!({
                "id": aid,
                "runId": Value::Null,
                "pipelineRunId": text(&job, "runId"),
                "jobId": job_id,
                "attempt": attempt,
                "runnerId": runner_id,
                "projectName": repo_name,
                "name": name,
                "role": role,
                "kind": if role == "package" { artifact_kind(name) } else { "other" },
                "platform": text(&job, "platform"),
                "sourceSha": text(&job, "sourceSha"),
                "tag": text(&job, "tag"),
                "sizeBytes": size,
                "sha256": sha.to_lowercase(),
                "origin": "local",
                "storageState": "runner",
                "stored": false,
                "localPath": text(a, "localPath"),
                "version": text(&run, "version"),
                "createdAt": now(),
            });
            self.db.put("artifacts", &stored)?;
            registered.push(stored);
        }

        let final_status = if text(&job, "status") == "canceling" { "canceled" } else { requested_status };
        let err_msg: String = redact_with(text(report, "error"), &[]).chars().take(2000).collect();
        job["status"] = json!(final_status);
        job["finishedAt"] = json!(now());
        job["leaseUntil"] = Value::Null;
        job["error"] = json!(err_msg);
        self.db.put("pipeline_jobs", &job)?;
        let _ = self.pipeline_event(text(&job, "runId"), Some(job_id), runner_id, final_status, text(runner, "name"));
        let _ = self.refresh_pipeline_run(text(&job, "runId"));
        Ok(json!({ "status": final_status, "artifacts": registered }))
    }
}
