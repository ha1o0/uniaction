use super::{models::*, pipelines::sha256_hex, process, secrets::redact_with};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

const RESERVED_ARCHIVE_NAMES: &[&str] = &[
    "build.log",
    "manifest.json",
    "dependencies.json",
    "adopted-dependencies.json",
];

fn re_sha() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-f0-9]{40}$").unwrap())
}

fn re_secret_env() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(token|secret|password|credential)").unwrap())
}

fn default_true() -> bool {
    true
}

fn default_transport() -> String {
    "https".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecipeSpec {
    #[serde(default)]
    pub accepts_dependencies: bool,
    pub steps: Vec<Vec<String>>,
    pub artifacts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerConfig {
    pub url: String,
    #[serde(default)]
    pub allow_lan_http: bool,
    pub work_root: String,
    pub archive_root: String,
    #[serde(default = "default_true")]
    pub upload_artifacts: bool,
    #[serde(default = "default_transport")]
    pub git_transport: String,
    pub allowed_repositories: Vec<String>,
    pub recipes: BTreeMap<String, RecipeSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyInput {
    pub id: String,
    pub name: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub runner_id: String,
    #[serde(default)]
    pub local_path: String,
    #[serde(default)]
    pub stored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptSpec {
    pub run_id: String,
    pub job_id: String,
    pub attempt: u64,
    pub repository: String,
    #[serde(default)]
    pub clone_url: Option<String>,
    pub source_sha: String,
    pub version: String,
    pub build_number: String,
    pub platform: String,
    pub recipe_key: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub dependencies: Vec<DependencyInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedArtifact {
    pub name: String,
    pub role: String,
    pub size: u64,
    pub sha256: String,
    pub local_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptResult {
    pub status: String,
    pub error: String,
    pub archive_dir: String,
    pub artifacts: Vec<ArchivedArtifact>,
    pub recipe_sha256: String,
}

#[derive(Debug, Clone)]
pub struct RunnerLogChunk {
    pub seq: i64,
    pub stream: String,
    pub text: String,
}

pub type LogSink = Arc<dyn Fn(RunnerLogChunk) + Send + Sync>;

pub fn current_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        "linux" => "linux",
        other => other,
    }
}

pub fn expand_user_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    } else if raw == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(raw)
}

pub fn is_allowed_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || is_tailscale_cgnat(v4)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
        }
    }
}

fn is_tailscale_cgnat(v4: Ipv4Addr) -> bool {
    let octets = v4.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

pub fn is_allowed_lan_host(host: &str) -> bool {
    let normalized = host.trim_matches(['[', ']']);
    if matches!(normalized, "localhost" | "127.0.0.1" | "::1") {
        return true;
    }
    normalized
        .parse::<IpAddr>()
        .map(is_allowed_lan_ip)
        .unwrap_or(false)
}

pub fn validate_control_url(raw: &str, allow_lan_http: bool) -> Result<String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| "控制面地址格式无效")?;
    check(
        parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.query().is_none()
            && parsed.fragment().is_none(),
        "控制面地址不能包含凭据、查询参数或片段",
    )?;
    let host = parsed.host_str().ok_or("控制面地址缺少主机名")?;
    let is_loopback = matches!(host.trim_matches(['[', ']']), "localhost" | "127.0.0.1" | "::1");
    let is_lan = allow_lan_http && is_allowed_lan_host(host);
    check(
        parsed.scheme() == "https" || (parsed.scheme() == "http" && (is_loopback || is_lan)),
        "控制面要求 HTTPS（仅回环地址或开启 allow_lan_http 的私网/Tailscale IP 允许 HTTP）",
    )?;
    Ok(parsed.to_string().trim_end_matches('/').to_string())
}

pub fn validate_artifact_pattern(pattern: &str) -> Result<()> {
    check(!pattern.trim().is_empty(), "产物 Glob 不能为空")?;
    let path = Path::new(pattern);
    let starts_root = pattern.starts_with('/') || pattern.starts_with('\\');
    let has_drive_prefix = pattern.as_bytes().get(1) == Some(&b':')
        && pattern.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    check(
        !path.is_absolute()
            && !starts_root
            && !has_drive_prefix
            && !pattern.split(['/', '\\']).any(|part| part == ".."),
        "产物 Glob 必须位于工作目录内，不能使用绝对路径或 ..",
    )?;
    glob::Pattern::new(pattern).map_err(|_| "产物 Glob 格式无效")?;
    Ok(())
}

pub fn validate_runner_config(cfg: &RunnerConfig) -> Result<(PathBuf, PathBuf)> {
    validate_control_url(&cfg.url, cfg.allow_lan_http)?;
    check(
        matches!(cfg.git_transport.as_str(), "ssh" | "https"),
        "git_transport 必须为 ssh 或 https",
    )?;
    check(!cfg.allowed_repositories.is_empty(), "请配置 allowed_repositories 仓库白名单")?;
    for repo in &cfg.allowed_repositories {
        let parts: Vec<&str> = repo.split('/').collect();
        check(
            parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && !p.contains("..")),
            &format!("仓库白名单格式无效：{repo}"),
        )?;
    }
    let work = normalize_abs(&expand_user_path(&cfg.work_root))?;
    let archive = normalize_abs(&expand_user_path(&cfg.archive_root))?;
    check(
        work != archive && !archive.starts_with(&work) && !work.starts_with(&archive),
        "work_root 与 archive_root 必须相互独立且不能嵌套",
    )?;
    for (name, recipe) in &cfg.recipes {
        check(!name.trim().is_empty(), "配方标识不能为空")?;
        check(!recipe.steps.is_empty(), &format!("配方「{name}」缺少执行步骤"))?;
        for step in &recipe.steps {
            check(
                !step.is_empty() && step.iter().all(|a| !a.is_empty()),
                &format!("配方「{name}」的步骤必须是非空参数数组"),
            )?;
        }
        check(!recipe.artifacts.is_empty(), &format!("配方「{name}」缺少产物 Glob"))?;
        for pat in &recipe.artifacts {
            validate_artifact_pattern(pat)?;
        }
    }
    Ok((work, archive))
}

fn normalize_abs(path: &Path) -> Result<PathBuf> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

pub fn render_arg(template: &str, vars: &BTreeMap<&str, String>) -> Result<String> {
    let mut out = String::with_capacity(template.len());
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => {
                if i + 1 < chars.len() && chars[i + 1] == '{' {
                    out.push('{');
                    i += 2;
                    continue;
                }
                let mut end = i + 1;
                while end < chars.len() && chars[end] != '}' {
                    end += 1;
                }
                check(end < chars.len(), "步骤参数中存在未闭合占位符")?;
                let key: String = chars[i + 1..end].iter().collect();
                let val = vars
                    .get(key.as_str())
                    .ok_or_else(|| format!("未知占位符：{{{key}}}"))?;
                out.push_str(val);
                i = end + 1;
            }
            '}' => {
                if i + 1 < chars.len() && chars[i + 1] == '}' {
                    out.push('}');
                    i += 2;
                    continue;
                }
                return Err("步骤参数中存在多余的 }".into());
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    Ok(out)
}

pub fn recipe_digest(recipe: &RecipeSpec) -> String {
    let canonical = serde_json::to_string(recipe).unwrap_or_default();
    sha256_hex(&canonical)
}

pub fn hash_file_sync(path: &Path) -> Result<(u64, String)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buf[..n]);
    }
    Ok((size, hex::encode(hasher.finalize())))
}

pub fn write_private_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let data = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(&data).map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn collect_secret_env_values() -> Vec<String> {
    std::env::vars()
        .filter(|(k, v)| v.len() >= 8 && re_secret_env().is_match(k))
        .map(|(_, v)| v)
        .collect()
}

pub fn sanitized_env(spec: &AttemptSpec, archive: &Path, deps_path: &Path, receipt_path: &Path) -> Vec<(String, String)> {
    let mut env: BTreeMap<String, String> = std::env::vars().collect();
    for key in [
        "UNIACTION_RUNNER_TOKEN",
        "UNIACTION_DEV_TOKEN",
        "BUILD_CENTER_RUNNER_TOKEN",
        "BUILD_CENTER_GITHUB_TOKEN",
    ] {
        env.remove(key);
    }
    env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
    env.insert("UNIACTION_BUILD_VERSION".into(), spec.version.clone());
    env.insert("UNIACTION_BUILD_NUMBER".into(), spec.build_number.clone());
    env.insert("UNIACTION_BUILD_PLATFORM".into(), spec.platform.clone());
    env.insert("UNIACTION_BUILD_SOURCE_SHA".into(), spec.source_sha.clone());
    env.insert("UNIACTION_BUILD_TAG".into(), spec.tag.clone());
    env.insert("UNIACTION_BUILD_ARCHIVE".into(), archive.to_string_lossy().into_owned());
    env.insert("UNIACTION_BUILD_DEPENDENCIES".into(), deps_path.to_string_lossy().into_owned());
    env.insert("UNIACTION_BUILD_DEPENDENCY_RECEIPT".into(), receipt_path.to_string_lossy().into_owned());
    env.into_iter().collect()
}

struct AttemptLogger {
    file: Mutex<std::fs::File>,
    seq: Mutex<i64>,
    secrets: Vec<String>,
    sink: Option<LogSink>,
}

impl AttemptLogger {
    fn new(path: &Path, secrets: Vec<String>, sink: Option<LogSink>) -> Result<Self> {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        Ok(Self {
            file: Mutex::new(file),
            seq: Mutex::new(0),
            secrets,
            sink,
        })
    }

    fn log(&self, stream: &str, text: &str) {
        let redacted = redact_with(text, &self.secrets);
        if let Ok(mut f) = self.file.lock() {
            let _ = writeln!(f, "{redacted}");
            let _ = f.flush();
        }
        let seq = {
            let mut s = self.seq.lock().unwrap();
            let current = *s;
            *s += 1;
            current
        };
        if let Some(sink) = &self.sink {
            sink(RunnerLogChunk {
                seq,
                stream: stream.to_string(),
                text: redacted,
            });
        }
    }
}

async fn pump_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: &'static str,
    tx: mpsc::Sender<(&'static str, String)>,
) {
    let mut buf = [0u8; 8192];
    let mut pending = Vec::new();
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                for byte in &buf[..n] {
                    if *byte == b'\n' || *byte == b'\r' || pending.len() >= 16384 {
                        if !pending.is_empty() {
                            let line = String::from_utf8_lossy(&pending).into_owned();
                            pending.clear();
                            if tx.send((stream, line)).await.is_err() {
                                return;
                            }
                        }
                    } else {
                        pending.push(*byte);
                    }
                }
            }
            Err(_) => {
                let _ = tx.send(("system", "[输出流读取失败]".into())).await;
                break;
            }
        }
    }
    if !pending.is_empty() {
        let line = String::from_utf8_lossy(&pending).into_owned();
        let _ = tx.send((stream, line)).await;
    }
}

async fn run_argv(
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    logger: &AttemptLogger,
    cancel: &mut watch::Receiver<bool>,
) -> Result<()> {
    check(!argv.is_empty(), "空命令步骤")?;
    if *cancel.borrow() {
        return Err("canceled_by_operator".into());
    }
    let display = Path::new(&argv[0])
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&argv[0]);
    logger.log("system", &format!("> {display}"));

    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let (mut child, control) = process::spawn(cmd)?;
    let stdout = child.stdout().take().ok_or("无法捕获标准输出")?;
    let stderr = child.stderr().take().ok_or("无法捕获标准错误")?;
    let (tx, mut rx) = mpsc::channel(1024);
    let out_task = tokio::spawn(pump_stream(stdout, "stdout", tx.clone()));
    let err_task = tokio::spawn(pump_stream(stderr, "stderr", tx));

    let mut canceled = false;
    let status = loop {
        tokio::select! {
            maybe = rx.recv() => {
                if let Some((stream, line)) = maybe {
                    logger.log(stream, &line);
                }
            }
            res = child.wait() => {
                break res.map_err(|e| e.to_string())?;
            }
            _ = cancel.changed() => {
                if *cancel.borrow() {
                    canceled = true;
                    let _ = control.terminate();
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()).await;
                    break std::process::ExitStatus::default();
                }
            }
        }
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let _ = out_task.await;
        let _ = err_task.await;
    })
    .await;
    while let Ok((stream, line)) = rx.try_recv() {
        logger.log(stream, &line);
    }
    if canceled {
        return Err("canceled_by_operator".into());
    }
    check(
        status.success(),
        &format!("命令失败：{display} ({})", status.code().unwrap_or(-1)),
    )
}

fn verify_dependency_receipt(receipt_path: &Path, deps: &[DependencyInput]) -> Result<()> {
    let raw = std::fs::read_to_string(receipt_path).map_err(|_| "缺少依赖采用回执 adopted-dependencies.json")?;
    let items: Vec<Value> = serde_json::from_str(&raw).map_err(|_| "依赖采用回执 JSON 无效")?;
    let mut expected: Vec<(String, String)> = deps.iter().map(|d| (d.id.clone(), d.sha256.clone())).collect();
    let mut actual: Vec<(String, String)> = items
        .iter()
        .map(|v| (text(v, "id").to_string(), text(v, "sha256").to_string()))
        .collect();
    expected.sort();
    actual.sort();
    check(expected == actual, "依赖采用回执与固定输入不匹配")
}

fn collect_recipe_artifacts(workspace: &Path, archive: &Path, patterns: &[String]) -> Result<Vec<ArchivedArtifact>> {
    let ws_canon = workspace.canonicalize().map_err(|e| e.to_string())?;
    let mut reserved: HashSet<String> = RESERVED_ARCHIVE_NAMES.iter().map(|s| s.to_string()).collect();
    let mut matched = BTreeSet::new();
    for pattern in patterns {
        validate_artifact_pattern(pattern)?;
        let full = ws_canon.join(pattern).to_string_lossy().into_owned();
        for entry in glob::glob(&full).map_err(|_| "产物 Glob 格式无效")? {
            let path = entry.map_err(|e| e.to_string())?.canonicalize().map_err(|e| e.to_string())?;
            if path.is_file() && path.starts_with(&ws_canon) {
                matched.insert(path);
            }
        }
    }
    let mut results = Vec::new();
    for path in matched {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("无效产物文件名")?
            .to_string();
        check(!reserved.contains(&name), &format!("产物文件名冲突或为保留名：{name}"))?;
        reserved.insert(name.clone());
        let dest = archive.join(&name);
        std::fs::copy(&path, &dest).map_err(|e| e.to_string())?;
        let (size, sha256) = hash_file_sync(&dest)?;
        results.push(ArchivedArtifact {
            name,
            role: "package".into(),
            size,
            sha256,
            local_path: dest.to_string_lossy().into_owned(),
        });
    }
    check(!results.is_empty(), "配方未产生匹配产物")?;
    Ok(results)
}

pub async fn execute_attempt(
    cfg: &RunnerConfig,
    config_dir: &Path,
    spec: &AttemptSpec,
    runner_id: &str,
    mut cancel: watch::Receiver<bool>,
    sink: Option<LogSink>,
    extra_secrets: Vec<String>,
) -> Result<AttemptResult> {
    let (work_root, archive_root) = validate_runner_config(cfg)?;
    let recipe = cfg
        .recipes
        .get(&spec.recipe_key)
        .ok_or_else(|| format!("执行器未安装配方：{}", spec.recipe_key))?;
    check(
        cfg.allowed_repositories.iter().any(|r| r == &spec.repository),
        &format!("仓库未在执行器白名单中：{}", spec.repository),
    )?;
    check(re_sha().is_match(&spec.source_sha), "source_sha 必须是 40 位小写十六进制提交 SHA")?;

    let rel = Path::new(&spec.run_id)
        .join(&spec.job_id)
        .join(spec.attempt.to_string());
    let workspace = work_root.join(&rel);
    let archive = archive_root.join(&rel);
    check(!archive.exists(), "归档目录已存在，拒绝覆盖历史 attempt")?;
    std::fs::create_dir_all(&archive).map_err(|e| e.to_string())?;
    if let Some(parent) = workspace.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let log_path = archive.join("build.log");
    let manifest_path = archive.join("manifest.json");
    let deps_path = archive.join("dependencies.json");
    let receipt_path = archive.join("adopted-dependencies.json");

    let mut secrets = collect_secret_env_values();
    secrets.extend(extra_secrets);
    let logger = AttemptLogger::new(&log_path, secrets.clone(), sink)?;
    let env = sanitized_env(spec, &archive, &deps_path, &receipt_path);
    let recipe_sha256 = recipe_digest(recipe);

    let outcome: Result<Vec<ArchivedArtifact>> = async {
        let ssh = cfg.git_transport == "ssh";
        let clone_url = spec.clone_url.clone().unwrap_or_else(|| {
            if ssh {
                format!("git@github.com:{}.git", spec.repository)
            } else {
                format!("https://github.com/{}.git", spec.repository)
            }
        });
        let parent = workspace.parent().ok_or("工作目录路径错误")?;
        let ws_str = workspace.to_string_lossy().into_owned();
        run_argv(
            &["git".into(), "clone".into(), "--no-checkout".into(), clone_url, ws_str],
            parent,
            &env,
            &logger,
            &mut cancel,
        )
        .await?;
        run_argv(
            &["git".into(), "checkout".into(), "--detach".into(), spec.source_sha.clone()],
            &workspace,
            &env,
            &logger,
            &mut cancel,
        )
        .await?;
        let mut git_prefix = vec!["git".to_string()];
        if !ssh && spec.clone_url.is_none() {
            git_prefix.push("-c".into());
            git_prefix.push("url.https://github.com/.insteadOf=git@github.com:".into());
        }
        let gitattributes = workspace.join(".gitattributes");
        if gitattributes.is_file()
            && std::fs::read_to_string(&gitattributes)
                .unwrap_or_default()
                .contains("filter=lfs")
        {
            let mut argv = git_prefix.clone();
            argv.extend(["lfs".into(), "pull".into()]);
            run_argv(&argv, &workspace, &env, &logger, &mut cancel).await?;
        }
        let mut sub_argv = git_prefix;
        sub_argv.extend(["submodule".into(), "update".into(), "--init".into(), "--recursive".into()]);
        run_argv(&sub_argv, &workspace, &env, &logger, &mut cancel).await?;

        if !spec.dependencies.is_empty() {
            check(recipe.accepts_dependencies, "该配方不支持采用上游依赖")?;
        }
        let mut resolved_deps = Vec::with_capacity(spec.dependencies.len());
        for dep in &spec.dependencies {
            let local = PathBuf::from(&dep.local_path);
            check(
                (dep.runner_id == runner_id || dep.runner_id.is_empty()) && local.is_file(),
                &format!("依赖文件不可用：{}（需先同步至本机或控制面）", dep.name),
            )?;
            let (size, actual_sha) = hash_file_sync(&local)?;
            check(
                actual_sha == dep.sha256 && (dep.size == 0 || size == dep.size),
                &format!("依赖校验和不匹配：{}", dep.name),
            )?;
            let mut item = serde_json::to_value(dep).map_err(|e| e.to_string())?;
            item["resolved_path"] = json!(local.to_string_lossy());
            resolved_deps.push(item);
        }
        write_private_json(&deps_path, &json!(resolved_deps))?;

        let mut vars = BTreeMap::new();
        vars.insert("workspace", workspace.to_string_lossy().into_owned());
        vars.insert("archive", archive.to_string_lossy().into_owned());
        vars.insert("config_dir", config_dir.to_string_lossy().into_owned());
        vars.insert("version", spec.version.clone());
        vars.insert("build_number", spec.build_number.clone());
        vars.insert("platform", spec.platform.clone());

        for step in &recipe.steps {
            let rendered: Vec<String> = step
                .iter()
                .map(|arg| render_arg(arg, &vars))
                .collect::<Result<_>>()?;
            run_argv(&rendered, &workspace, &env, &logger, &mut cancel).await?;
        }

        if !spec.dependencies.is_empty() {
            verify_dependency_receipt(&receipt_path, &spec.dependencies)?;
        }

        collect_recipe_artifacts(&workspace, &archive, &recipe.artifacts)
    }
    .await;

    let (status, error, mut artifacts) = match outcome {
        Ok(list) => ("succeeded".to_string(), String::new(), list),
        Err(err) => {
            let redacted = redact_with(&err, &secrets);
            let short: String = redacted.chars().take(2000).collect();
            logger.log("system", &short);
            let st = if short == "canceled_by_operator" {
                "canceled"
            } else {
                "failed"
            };
            (st.to_string(), short, Vec::new())
        }
    };

    let manifest = json!({
        "runId": spec.run_id,
        "jobId": spec.job_id,
        "attempt": spec.attempt,
        "repository": spec.repository,
        "sourceSha": spec.source_sha,
        "version": spec.version,
        "buildNumber": spec.build_number,
        "platform": spec.platform,
        "recipeKey": spec.recipe_key,
        "recipeSha256": recipe_sha256,
        "tag": spec.tag,
        "dependencies": spec.dependencies,
        "status": status,
        "error": error,
        "artifacts": artifacts,
    });
    write_private_json(&manifest_path, &manifest)?;

    for (name, role) in [("build.log", "log"), ("manifest.json", "provenance")] {
        let path = archive.join(name);
        if path.is_file() {
            let (size, sha256) = hash_file_sync(&path)?;
            artifacts.push(ArchivedArtifact {
                name: name.into(),
                role: role.into(),
                size,
                sha256,
                local_path: path.to_string_lossy().into_owned(),
            });
        }
    }

    Ok(AttemptResult {
        status,
        error,
        archive_dir: archive.to_string_lossy().into_owned(),
        artifacts,
        recipe_sha256,
    })
}
