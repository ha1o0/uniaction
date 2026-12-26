use reqwest::Client;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use uniaction_core::core::models::*;
use uniaction_core::core::runner::{
    current_platform, execute_attempt, hash_file_sync, validate_control_url,
    validate_runner_config, write_private_json, ArchivedArtifact, AttemptSpec, LogSink,
    RunnerConfig, RunnerLogChunk,
};

struct Cli {
    config: PathBuf,
    local_job: Option<PathBuf>,
    job_id: Option<String>,
    attempt: u64,
    check_only: bool,
}

fn parse_cli() -> Result<Cli> {
    let mut args = std::env::args().skip(1);
    let mut config = None;
    let mut local_job = None;
    let mut job_id = None;
    let mut attempt = 1u64;
    let mut check_only = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config = Some(PathBuf::from(args.next().ok_or("缺少 --config 参数值")?)),
            "--local-job" => local_job = Some(PathBuf::from(args.next().ok_or("缺少 --local-job 参数值")?)),
            "--job-id" => job_id = Some(args.next().ok_or("缺少 --job-id 参数值")?),
            "--attempt" => {
                let raw = args.next().ok_or("缺少 --attempt 参数值")?;
                attempt = raw.parse().map_err(|_| "--attempt 必须是正整数")?;
                check(attempt >= 1, "--attempt 必须 >= 1")?;
            }
            "--check" => check_only = true,
            "--help" | "-h" => {
                println!("uniaction-runner --config <runner.json> [--check | --local-job <job.json> | --job-id <id> --attempt <n>]");
                std::process::exit(0);
            }
            other => return Err(format!("未知参数：{other}")),
        }
    }
    Ok(Cli {
        config: config.ok_or("必须指定 --config <runner.json>")?,
        local_job,
        job_id,
        attempt,
        check_only,
    })
}

struct AgentClient {
    base: String,
    token: String,
    http: Client,
}

impl AgentClient {
    fn new(url: &str, allow_lan_http: bool, token: String) -> Result<Self> {
        let base = format!("{}/api/v1/build-agent", validate_control_url(url, allow_lan_http)?);
        let http = Client::builder()
            .user_agent("UniactionRunner/0.1.0")
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { base, token, http })
    }

    async fn json_call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .header("Accept", "application/json");
        if let Some(body) = body {
            req = req.json(&body);
        }
        let resp = req.send().await.map_err(|e| format!("无法连接控制面：{e}"))?;
        let status = resp.status();
        let data: Value = resp.json().await.map_err(|_| "控制面返回非预期 JSON".to_string())?;
        if !status.is_success() {
            let msg = data["error"].as_str().or_else(|| data["message"].as_str()).unwrap_or("请求失败");
            return Err(format!("Control plane ({}): {msg}", status.as_u16()));
        }
        Ok(data)
    }

    async fn upload_artifact(&self, artifact: &Value, path: &Path, archive_root: &Path) -> Result<()> {
        let canon_root = archive_root.canonicalize().map_err(|e| e.to_string())?;
        let canon_file = path.canonicalize().map_err(|e| e.to_string())?;
        check(canon_file.starts_with(&canon_root), "拒绝上传归档目录外的文件")?;
        let (size, actual_sha) = hash_file_sync(&canon_file)?;
        check(actual_sha == text(artifact, "sha256"), "归档产物已被修改，拒绝上传")?;
        let file = tokio::fs::File::open(&canon_file).await.map_err(|e| e.to_string())?;
        let url = format!("{}/artifacts/{}/data", self.base, required(artifact, "id")?);
        let resp = self
            .http
            .put(url)
            .bearer_auth(&self.token)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", size)
            .body(reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file)))
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|e| format!("产物上传失败：{e}"))?;
        check(resp.status().is_success(), &format!("产物上传被拒绝 ({})", resp.status().as_u16()))?;
        Ok(())
    }

    async fn download_dependency(&self, dep_id: &str, expected_size: u64, expected_sha: &str, dest: &Path) -> Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let url = format!("{}/artifacts/{dep_id}/data", self.base);
        let resp = self
            .http
            .get(url)
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .map_err(|e| format!("依赖下载失败：{e}"))?;
        check(resp.status().is_success(), &format!("依赖下载被拒绝 ({})", resp.status().as_u16()))?;
        let tmp = dest.with_extension("downloading");
        let bytes = resp.bytes().await.map_err(|e| format!("依赖流读取失败：{e}"))?;
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        let (size, actual_sha) = hash_file_sync(&tmp)?;
        if actual_sha != expected_sha || (expected_size > 0 && size != expected_size) {
            let _ = std::fs::remove_file(&tmp);
            return Err("依赖下载校验和不匹配".into());
        }
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn recipe_capabilities(cfg: &RunnerConfig) -> Value {
    let items: Vec<Value> = cfg
        .recipes
        .iter()
        .map(|(name, spec)| json!({ "name": name, "acceptsDependencies": spec.accepts_dependencies }))
        .collect();
    json!(items)
}

async fn flush_uploads(client: &AgentClient, archive_root: &Path) -> Result<()> {
    let uploads = archive_root.join("uploads");
    if !uploads.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&uploads)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    entries.sort();
    for meta_path in entries {
        let raw = std::fs::read_to_string(&meta_path).map_err(|e| e.to_string())?;
        let artifact: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let file_path = PathBuf::from(required(&artifact, "localPath")?);
        client.upload_artifact(&artifact, &file_path, archive_root).await?;
        let _ = std::fs::remove_file(&meta_path);
    }
    Ok(())
}

async fn recover_pending_reports(client: &AgentClient, archive_root: &Path, upload: bool) -> Result<()> {
    let pending = archive_root.join("pending");
    if !pending.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&pending)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    entries.sort();
    for path in entries {
        let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let payload: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let job_id = required(&payload, "jobId")?;
        match client.json_call(reqwest::Method::POST, &format!("/jobs/{job_id}/report"), Some(payload["report"].clone())).await {
            Ok(resp) => {
                if upload {
                    if let Some(items) = resp["artifacts"].as_array() {
                        for item in items {
                            let aid = required(item, "id")?;
                            write_private_json(&archive_root.join("uploads").join(format!("{aid}.json")), item)?;
                        }
                    }
                    let _ = flush_uploads(client, archive_root).await;
                }
                let _ = std::fs::remove_file(&path);
            }
            Err(err) if err.contains("stale_lease") => {
                let _ = std::fs::rename(&path, path.with_extension("interrupted"));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn queue_artifacts_json(artifacts: &[ArchivedArtifact]) -> Value {
    json!(artifacts
        .iter()
        .map(|a| json!({
            "name": a.name,
            "role": a.role,
            "size": a.size,
            "sha256": a.sha256,
            "localPath": a.local_path,
        }))
        .collect::<Vec<_>>())
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = parse_cli()?;
    let config_path = cli.config.canonicalize().map_err(|_| "配置文件不存在")?;
    let config_dir = config_path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
    let raw = std::fs::read_to_string(&config_path).map_err(|e| e.to_string())?;
    let cfg: RunnerConfig = serde_json::from_str(&raw).map_err(|e| format!("配置文件解析失败：{e}"))?;
    let (work_root, archive_root) = validate_runner_config(&cfg)?;

    if cli.check_only {
        println!(
            "{}",
            json!({
                "ok": true,
                "platform": current_platform(),
                "workRoot": work_root,
                "archiveRoot": archive_root,
                "allowedRepositories": cfg.allowed_repositories,
                "recipes": cfg.recipes.keys().collect::<Vec<_>>(),
            })
        );
        return Ok(());
    }

    if let Some(job_path) = cli.local_job {
        let job_raw = std::fs::read_to_string(&job_path).map_err(|e| e.to_string())?;
        let spec: AttemptSpec = serde_json::from_str(&job_raw).map_err(|e| format!("任务文件解析失败：{e}"))?;
        let (_tx, rx) = watch::channel(false);
        let result = execute_attempt(&cfg, &config_dir, &spec, "local", rx, None, Vec::new()).await?;
        println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
        if result.status != "succeeded" {
            std::process::exit(1);
        }
        return Ok(());
    }

    let token = std::env::var("UNIACTION_RUNNER_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or("请通过环境变量 UNIACTION_RUNNER_TOKEN 设置执行器令牌")?;
    let client = Arc::new(AgentClient::new(&cfg.url, cfg.allow_lan_http, token.clone())?);
    let identity = client.json_call(reqwest::Method::GET, "/identity", None).await?;
    check(
        text(&identity, "platform") == current_platform(),
        "注册平台与当前机器系统不一致",
    )?;
    let runner_id = required(&identity, "id")?.to_string();
    let caps = recipe_capabilities(&cfg);

    loop {
        let _ = client
            .json_call(
                reqwest::Method::POST,
                "/heartbeat",
                Some(json!({ "platform": current_platform(), "recipes": caps })),
            )
            .await?;
        let _ = recover_pending_reports(&client, &archive_root, cfg.upload_artifacts).await;
        if cfg.upload_artifacts {
            let _ = flush_uploads(&client, &archive_root).await;
        }
        let lease = client
            .json_call(
                reqwest::Method::POST,
                "/claim",
                Some(json!({ "jobId": cli.job_id.clone().unwrap_or_default(), "attempt": cli.attempt })),
            )
            .await?;
        if !lease.is_null() && lease["job"].is_object() {
            let mut spec: AttemptSpec = serde_json::from_value(lease["spec"].clone())
                .map_err(|e| format!("任务租约格式错误：{e}"))?;
            let lease_token = required(&lease, "leaseToken")?.to_string();
            for dep in &mut spec.dependencies {
                let local = PathBuf::from(&dep.local_path);
                if (dep.runner_id != runner_id || !local.is_file()) && dep.stored {
                    let safe_name = uniaction_core::core::artifacts::safe_filename(&dep.name);
                    let dest = archive_root.join("deps").join(format!("{}-{safe_name}", dep.id));
                    if !dest.is_file() {
                        client.download_dependency(&dep.id, dep.size, &dep.sha256, &dest).await?;
                    }
                    dep.local_path = dest.to_string_lossy().into_owned();
                    dep.runner_id = runner_id.clone();
                }
            }
            let log_buffer: Arc<Mutex<Vec<RunnerLogChunk>>> = Arc::new(Mutex::new(Vec::new()));
            let sink_buf = log_buffer.clone();
            let sink: LogSink = Arc::new(move |chunk| {
                if let Ok(mut b) = sink_buf.lock() {
                    b.push(chunk);
                }
            });
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let (done_tx, mut done_rx) = watch::channel(false);
            let hb_client = client.clone();
            let hb_buf = log_buffer.clone();
            let hb_job = spec.job_id.clone();
            let hb_attempt = spec.attempt;
            let hb_lease = lease_token.clone();
            let hb_caps = caps.clone();
            let hb = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = done_rx.changed() => break,
                        _ = tokio::time::sleep(Duration::from_secs(8)) => {
                            let batch: Vec<Value> = hb_buf
                                .lock()
                                .map(|mut b| { let n = b.len().min(80); b.drain(..n).map(|c| json!({"seq": c.seq, "stream": c.stream, "text": c.text})).collect() })
                                .unwrap_or_default();
                            let _ = hb_client.json_call(reqwest::Method::POST, "/heartbeat", Some(json!({ "platform": current_platform(), "recipes": hb_caps }))).await;
                            if let Ok(res) = hb_client.json_call(reqwest::Method::POST, &format!("/jobs/{hb_job}/report"), Some(json!({
                                "attempt": hb_attempt,
                                "leaseToken": hb_lease,
                                "status": "running",
                                "error": "",
                                "logs": batch,
                                "artifacts": [],
                            }))).await {
                                if text(&res, "status") == "canceling" {
                                    let _ = cancel_tx.send(true);
                                }
                            }
                        }
                    }
                }
            });

            let result = execute_attempt(&cfg, &config_dir, &spec, &runner_id, cancel_rx, Some(sink), vec![token.clone()]).await?;
            let _ = done_tx.send(true);
            let _ = hb.await;

            // Drain any remaining log chunks.
            let remaining: Vec<Value> = log_buffer
                .lock()
                .map(|mut b| b.drain(..).map(|c| json!({"seq": c.seq, "stream": c.stream, "text": c.text})).collect())
                .unwrap_or_default();
            let report = json!({
                "attempt": spec.attempt,
                "leaseToken": lease_token,
                "status": result.status,
                "error": result.error,
                "logs": remaining,
                "artifacts": queue_artifacts_json(&result.artifacts),
            });
            let pending_file = archive_root.join("pending").join(format!("{}-{}.json", spec.job_id, spec.attempt));
            write_private_json(&pending_file, &json!({ "jobId": spec.job_id, "report": report }))?;
            if let Ok(resp) = client.json_call(reqwest::Method::POST, &format!("/jobs/{}/report", spec.job_id), Some(report)).await {
                if cfg.upload_artifacts {
                    if let Some(items) = resp["artifacts"].as_array() {
                        for item in items {
                            let aid = required(item, "id")?;
                            write_private_json(&archive_root.join("uploads").join(format!("{aid}.json")), item)?;
                        }
                    }
                    let _ = flush_uploads(&client, &archive_root).await;
                }
                let _ = std::fs::remove_file(&pending_file);
            }
            if cli.job_id.is_some() {
                if result.status != "succeeded" {
                    std::process::exit(1);
                }
                return Ok(());
            }
        } else if cli.job_id.is_some() {
            return Err("指定任务不可领取或依赖未就绪".into());
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}
