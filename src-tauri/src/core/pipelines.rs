use super::{models::*, Core};
use regex::Regex;
use reqwest::Method;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

const PLATFORMS: &[&str] = &[
    "windows",
    "macos",
    "linux",
    "ios",
    "android",
    "tvos",
    "android-tv",
    "web",
    "other",
];
const KINDS: &[&str] = &["app", "dependency"];
const EXECUTORS: &[&str] = &["agent", "github"];
const MODES: &[&str] = &["app", "dependency", "chain"];

fn re_identifier() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$").unwrap())
}
fn re_repo() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap())
}
fn re_version() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?$").unwrap())
}
fn re_build_number() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[1-9][0-9]{0,9}$").unwrap())
}
fn re_sha() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-f0-9]{40}$").unwrap())
}
fn re_workflow_file() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9._-]+\.ya?ml$").unwrap())
}

pub(crate) fn sha256_hex(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(h.finalize())
}

fn segment(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn repo_path(repo: &str) -> String {
    repo.split('/').map(segment).collect::<Vec<_>>().join("/")
}

pub fn is_terminal_pipeline_status(s: &str) -> bool {
    matches!(s, "succeeded" | "failed" | "canceled" | "interrupted")
}

pub fn strip_runner_secret(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("tokenHash");
    }
    v
}

pub fn strip_job_secret(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("leaseHash");
    }
    v
}

fn request_fingerprint(input: &Value) -> String {
    let mut profile_ids: Vec<String> = input["profileIds"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    profile_ids.sort();
    let mut refs = BTreeMap::new();
    if let Some(map) = input["refs"].as_object() {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                if !s.trim().is_empty() {
                    refs.insert(k.clone(), s.trim().to_string());
                }
            }
        }
    }
    let canonical = json!({
        "mode": text(input, "mode"),
        "version": text(input, "version"),
        "buildNumber": text(input, "buildNumber"),
        "dependencyRunId": text(input, "dependencyRunId"),
        "createTags": input["createTags"] == true,
        "profileIds": profile_ids,
        "refs": refs,
    });
    sha256_hex(&canonical.to_string())
}

pub fn validate_profile(input: &Value) -> Result<Value> {
    let name = required(input, "name")?;
    check(name.chars().count() <= 100, "配方名称过长（最多 100 字符）")?;
    let kind = required(input, "kind")?;
    check(KINDS.contains(&kind), "构建类型必须是 app 或 dependency")?;
    let platform = required(input, "platform")?;
    check(PLATFORMS.contains(&platform), "不支持的目标平台")?;
    let repository = required(input, "repository")?;
    check(re_repo().is_match(repository), "仓库格式须为 owner/repo")?;
    let default_ref = required(input, "defaultRef")?;
    check(default_ref.len() <= 200, "默认分支或引用过长")?;
    let executor = required(input, "executor")?;
    check(EXECUTORS.contains(&executor), "执行方式必须是 agent 或 github")?;
    let runner_label = required(input, "runnerLabel")?;
    check(re_identifier().is_match(runner_label), "队列标签格式无效")?;
    let recipe_key = required(input, "recipeKey")?;
    check(re_identifier().is_match(recipe_key), "配方标识格式无效")?;
    let workflow_repo = text(input, "workflowRepo").trim();
    let workflow = text(input, "workflow").trim();
    let workflow_ref = text(input, "workflowRef").trim();
    if executor == "github" {
        let effective_repo = if workflow_repo.is_empty() { repository } else { workflow_repo };
        check(re_repo().is_match(effective_repo), "工作流仓库格式须为 owner/repo")?;
        check(re_workflow_file().is_match(workflow), "工作流文件名须为 *.yml 或 *.yaml")?;
        check(!workflow_ref.is_empty() && workflow_ref.len() <= 200, "请填写有效的工作流分支或引用")?;
    }
    let profile_id = if text(input, "id").trim().is_empty() {
        id()
    } else {
        text(input, "id").trim().to_string()
    };
    Ok(json!({
        "id": profile_id,
        "accountId": input["accountId"].as_str().filter(|s| !s.trim().is_empty()),
        "projectId": input["projectId"].as_str().filter(|s| !s.trim().is_empty()),
        "name": name,
        "kind": kind,
        "platform": platform,
        "repository": repository,
        "defaultRef": default_ref,
        "executor": executor,
        "runnerLabel": runner_label,
        "recipeKey": recipe_key,
        "workflowRepo": if workflow_repo.is_empty() { Value::Null } else { json!(workflow_repo) },
        "workflow": if workflow.is_empty() { Value::Null } else { json!(workflow) },
        "workflowRef": if workflow_ref.is_empty() { Value::Null } else { json!(workflow_ref) },
        "enabled": input["enabled"].as_bool().unwrap_or(false),
    }))
}

pub fn make_build_tag(kind: &str, version: &str, build_number: &str, run_id: &str, platform: &str) -> Result<String> {
    let short = &run_id[..run_id.len().min(8)];
    let tag = format!("builds/{kind}/{version}-{build_number}/{short}/{platform}");
    check(tag.starts_with("builds/"), "构建 tag 必须位于 builds/ 命名空间")?;
    Ok(tag)
}

impl Core {
    pub fn pipeline_event(&self, run_id: &str, job_id: Option<&str>, actor: &str, action: &str, detail: &str) -> Result<()> {
        let e = json!({
            "id": id(),
            "runId": run_id,
            "jobId": job_id,
            "actor": self.secrets.redact(actor),
            "action": action,
            "detail": self.secrets.redact(detail),
            "createdAt": now(),
        });
        self.db.put("pipeline_events", &e)
    }

    pub fn save_build_profile(&self, input: &Value) -> Result<Value> {
        let profile = validate_profile(input)?;
        if let Some(pid) = profile["projectId"].as_str() {
            let project = self.db.need("projects", pid)?;
            if let Some(aid) = profile["accountId"].as_str() {
                check(text(&project, "accountId") == aid, "账号与关联项目不匹配")?;
            }
        } else if let Some(aid) = profile["accountId"].as_str() {
            let _ = self.db.need("accounts", aid)?;
        }
        self.db.put("build_profiles", &profile)?;
        Ok(profile)
    }

    pub fn register_build_runner(&self, input: &Value) -> Result<Value> {
        let name = required(input, "name")?;
        check(name.chars().count() <= 100, "执行器名称过长")?;
        let label = required(input, "label")?;
        check(re_identifier().is_match(label), "队列标签格式无效")?;
        let platform = required(input, "platform")?;
        check(PLATFORMS.contains(&platform), "不支持的执行器平台")?;
        let raw_token = format!("{}{}", id().replace('-', ""), id().replace('-', ""));
        let token_hash = sha256_hex(&raw_token);
        let runner = json!({
            "id": id(),
            "name": name,
            "label": label,
            "platform": platform,
            "tokenHash": token_hash,
            "disabled": false,
            "recipes": [],
            "lastSeenAt": Value::Null,
        });
        self.db.put("build_runners", &runner)?;
        let _ = self.event("system", "info", "已注册执行器", &format!("{name} ({label})"), None);
        Ok(json!({ "runner": strip_runner_secret(runner), "token": raw_token }))
    }

    pub fn update_build_runner(&self, runner_id: &str, disabled: bool) -> Result<Value> {
        let mut runner = self.db.need("build_runners", runner_id)?;
        runner["disabled"] = json!(disabled);
        self.db.put("build_runners", &runner)?;
        Ok(strip_runner_secret(runner))
    }

    pub fn pipeline_snapshot(&self) -> Result<Value> {
        let profiles = self.db.all("build_profiles")?;
        let runners: Vec<Value> = self
            .db
            .all("build_runners")?
            .into_iter()
            .map(strip_runner_secret)
            .collect();
        let mut runs = self.db.all("pipeline_runs")?;
        let all_jobs: Vec<Value> = self
            .db
            .all("pipeline_jobs")?
            .into_iter()
            .map(strip_job_secret)
            .collect();
        let mut jobs_by_run: HashMap<String, Vec<Value>> = HashMap::new();
        for job in all_jobs {
            jobs_by_run
                .entry(text(&job, "runId").to_string())
                .or_default()
                .push(job);
        }
        for run in &mut runs {
            let rid = text(run, "id").to_string();
            run["jobs"] = json!(jobs_by_run.remove(&rid).unwrap_or_default());
            if let Some(o) = run.as_object_mut() {
                o.remove("requestHash");
            }
        }
        Ok(json!({
            "profiles": profiles,
            "runners": runners,
            "runs": runs,
            "events": self.db.all("pipeline_events")?,
        }))
    }

    pub fn pipeline_detail(&self, run_id: &str) -> Result<Value> {
        let mut run = self.db.need("pipeline_runs", run_id)?;
        if let Some(o) = run.as_object_mut() {
            o.remove("requestHash");
        }
        let jobs: Vec<Value> = self
            .db
            .pipeline_jobs_for_run(run_id)?
            .into_iter()
            .map(strip_job_secret)
            .collect();
        run["jobs"] = json!(jobs);
        run["events"] = json!(self.db.pipeline_events_for_run(run_id)?);
        Ok(run)
    }

    async fn resolve_commit_sha(&self, profile: &Value, git_ref: &str) -> Result<String> {
        let account_id = profile["accountId"].as_str().ok_or("配方未关联账号，无法解析提交")?;
        let account = self.db.need("accounts", account_id)?;
        let repo = required(profile, "repository")?;
        let provider = text(&account, "provider");
        let path = match provider {
            "github" => format!("repos/{}/commits/{}", repo_path(repo), segment(git_ref)),
            "gitlab" => {
                let project_key = profile["projectId"]
                    .as_str()
                    .and_then(|pid| self.db.get("projects", pid).ok().flatten())
                    .map(|p| segment(text(&p, "externalId")))
                    .unwrap_or_else(|| segment(repo));
                format!("projects/{project_key}/repository/commits/{}", segment(git_ref))
            }
            _ => return Err("当前仅支持通过 GitHub 或 GitLab 解析提交 SHA".into()),
        };
        let resp = self.api(&account, Method::GET, &path, None).await?;
        let body: Value = resp.json().await.map_err(|_| "上游返回非预期提交响应")?;
        let sha = body["sha"].as_str().or_else(|| body["id"].as_str()).unwrap_or("").to_lowercase();
        check(re_sha().is_match(&sha), "上游未返回有效的 40 位提交 SHA")?;
        Ok(sha)
    }

    async fn ensure_build_tag(&self, account: &Value, repo: &str, tag: &str, sha: &str) -> Result<()> {
        check(tag.starts_with("builds/") && re_repo().is_match(repo) && re_sha().is_match(sha), "构建 tag 参数无效")?;
        check(text(account, "provider") == "github", "目前仅支持在 GitHub 创建构建 tag")?;
        let rp = repo_path(repo);
        let tag_ref_path = format!("repos/{rp}/git/ref/tags/{}", tag.split('/').map(segment).collect::<Vec<_>>().join("/"));
        match self.api(account, Method::GET, &tag_ref_path, None).await {
            Ok(resp) => {
                let body: Value = resp.json().await.map_err(|_| "读取 tag 响应失败")?;
                let existing_sha = text(&body["object"], "sha").to_lowercase();
                check(existing_sha == sha, "构建 tag 已存在且指向不同提交")?;
                return Ok(());
            }
            Err(e) if e.starts_with("404") => {}
            Err(e) => return Err(e),
        }
        let body = json!({ "ref": format!("refs/tags/{tag}"), "sha": sha });
        self.api(account, Method::POST, &format!("repos/{rp}/git/refs"), Some(body)).await?;
        Ok(())
    }

    fn package_artifacts_for_job(&self, job_id: &str, attempt: i64) -> Result<Vec<Value>> {
        let artifacts = self.db.all("artifacts")?;
        Ok(artifacts
            .into_iter()
            .filter(|a| {
                text(a, "jobId") == job_id
                    && a["attempt"].as_i64().unwrap_or(1) == attempt
                    && text(a, "role") == "package"
            })
            .collect())
    }

    pub async fn create_pipeline_plan(&self, input: &Value) -> Result<Value> {
        let request_id = required(input, "requestId")?;
        uuid::Uuid::parse_str(request_id).map_err(|_| "requestId 必须是有效 UUID")?;
        let request_hash = request_fingerprint(input);
        if let Some(existing) = self.db.pipeline_run_by_request_id(request_id)? {
            check(text(&existing, "requestHash") == request_hash, "requestId 已用于不同的构建计划")?;
            return self.pipeline_detail(text(&existing, "id"));
        }
        let mode = required(input, "mode")?;
        check(MODES.contains(&mode), "构建模式必须是 app、dependency 或 chain")?;
        let version = required(input, "version")?;
        check(re_version().is_match(version), "版本号格式须为 x.y.z 或 x.y.z-label")?;
        let build_number = required(input, "buildNumber")?;
        check(re_build_number().is_match(build_number), "构建号须为正整数")?;
        let profile_ids: Vec<&str> = input["profileIds"]
            .as_array()
            .ok_or("请选择至少一个构建配方")?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        check(!profile_ids.is_empty() && profile_ids.len() <= 20, "每次计划须选择 1–20 个配方")?;
        let create_tags = input["createTags"] == true;
        let dep_run_id = text(input, "dependencyRunId").trim();
        if !dep_run_id.is_empty() {
            check(mode == "app", "仅应用构建模式可引用已有依赖构建")?;
            let _ = self.db.need("pipeline_runs", dep_run_id)?;
        }

        let mut profiles = Vec::with_capacity(profile_ids.len());
        let mut seen_ids = HashSet::new();
        for pid in profile_ids {
            check(seen_ids.insert(pid), "不能重复选择同一配方")?;
            let p = self.db.need("build_profiles", pid)?;
            check(p["enabled"] == true, &format!("配方「{}」未启用", text(&p, "name")))?;
            profiles.push(p);
        }

        let mut selected_targets = HashSet::new();
        let mut kinds = HashSet::new();
        let mut resolved_cache: HashMap<String, String> = HashMap::new();
        let refs_override = input["refs"].as_object();
        let run_id = id();
        let mut jobs = Vec::with_capacity(profiles.len());

        for mut p in profiles {
            let kind = text(&p, "kind").to_string();
            let platform = text(&p, "platform").to_string();
            if mode != "chain" {
                check(kind == mode, &format!("配方「{}」类型与当前模式不匹配", text(&p, "name")))?;
            }
            let target_key = format!("{kind}:{platform}");
            check(selected_targets.insert(target_key), "同一平台与类型只能选择一个配方")?;
            if create_tags {
                check(p["accountId"].as_str().is_some(), "创建构建 tag 需要配方关联代码托管账号")?;
                let account = self.db.need("accounts", text(&p, "accountId"))?;
                check(text(&account, "provider") == "github", "目前仅支持在 GitHub 创建构建 tag")?;
            }
            let ref_override = refs_override
                .and_then(|m| m.get(text(&p, "id")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let effective_ref = ref_override.unwrap_or_else(|| text(&p, "defaultRef")).to_string();
            let cache_key = format!("{}:{}:{}", text(&p, "accountId"), text(&p, "repository"), effective_ref);
            let sha = if let Some(cached) = resolved_cache.get(&cache_key) {
                cached.clone()
            } else {
                let sha = self.resolve_commit_sha(&p, &effective_ref).await?;
                resolved_cache.insert(cache_key, sha.clone());
                sha
            };
            p["defaultRef"] = json!(effective_ref);
            let mut deps = Vec::new();
            if !dep_run_id.is_empty() {
                let upstream_jobs = self.db.pipeline_jobs_for_run(dep_run_id)?;
                let upstream = upstream_jobs
                    .into_iter()
                    .find(|j| text(j, "kind") == "dependency" && text(j, "platform") == platform && text(j, "status") == "succeeded")
                    .ok_or_else(|| format!("所选依赖构建中没有已成功的 {platform} 依赖任务"))?;
                deps = self.package_artifacts_for_job(text(&upstream, "id"), upstream["attempt"].as_i64().unwrap_or(1))?;
                check(!deps.is_empty(), &format!("{platform} 上游依赖产物缺失"))?;
            }
            let tag = if create_tags {
                make_build_tag(&kind, version, build_number, &run_id, &platform)?
            } else {
                String::new()
            };
            kinds.insert(kind.clone());
            jobs.push(json!({
                "id": id(),
                "runId": run_id,
                "profileId": text(&p, "id"),
                "profileSnapshot": p,
                "kind": kind,
                "platform": platform,
                "sourceSha": sha,
                "tag": tag,
                "status": "held",
                "attempt": 1,
                "runnerId": Value::Null,
                "externalId": Value::Null,
                "externalUrl": Value::Null,
                "error": "",
                "dependencies": deps,
            }));
        }

        if mode == "chain" {
            check(kinds.contains("app") && kinds.contains("dependency"), "串联模式须同时选择依赖和应用配方")?;
            for job in &jobs {
                if text(job, "kind") == "app" {
                    let plat = text(job, "platform");
                    check(selected_targets.contains(&format!("dependency:{plat}")), &format!("{plat} 应用缺少对应的依赖配方"))?;
                }
            }
        }

        let run = json!({
            "id": run_id,
            "requestId": request_id,
            "requestHash": request_hash,
            "mode": mode,
            "version": version,
            "buildNumber": build_number,
            "dependencyRunId": if dep_run_id.is_empty() { Value::Null } else { json!(dep_run_id) },
            "createTags": create_tags,
            "status": "draft",
            "actor": "local",
            "approvedBy": Value::Null,
            "approvedAt": Value::Null,
            "error": "",
            "createdAt": now(),
        });
        self.db.put("pipeline_runs", &run)?;
        for job in &jobs {
            self.db.put("pipeline_jobs", job)?;
        }
        self.pipeline_event(&run_id, None, "local", "created", &format!("v{version}+{build_number} ({mode})"))?;
        let _ = self.event("build", "info", "已生成构建计划", &format!("v{version}+{build_number} · {} 个任务", jobs.len()), None);
        self.pipeline_detail(&run_id)
    }

    pub async fn pipeline_action(&self, run_id: &str, action: &str) -> Result<Value> {
        let mut run = self.db.need("pipeline_runs", run_id)?;
        match action {
            "start" | "resume" => {
                let expected = if action == "start" { "draft" } else { "preparation_failed" };
                check(text(&run, "status") == expected, "当前状态不允许执行此操作")?;
                run["status"] = json!("preparing");
                run["error"] = json!("");
                self.db.put("pipeline_runs", &run)?;
                let jobs = self.db.pipeline_jobs_for_run(run_id)?;
                if run["createTags"] == true {
                    for job in &jobs {
                        let snap = &job["profileSnapshot"];
                        let account = self.db.need("accounts", text(snap, "accountId"))?;
                        if let Err(err) = self.ensure_build_tag(&account, text(snap, "repository"), text(job, "tag"), text(job, "sourceSha")).await {
                            run["status"] = json!("preparation_failed");
                            run["error"] = json!(err);
                            self.db.put("pipeline_runs", &run)?;
                            self.pipeline_event(run_id, Some(text(job, "id")), "local", action, &err)?;
                            return Err(err);
                        }
                    }
                }
                let is_chain = text(&run, "mode") == "chain";
                for mut job in jobs {
                    if text(&job, "status") == "held" && (!is_chain || text(&job, "kind") == "dependency") {
                        job["status"] = json!("queued");
                        self.db.put("pipeline_jobs", &job)?;
                    }
                }
                run["status"] = json!("running");
                self.db.put("pipeline_runs", &run)?;
                self.pipeline_event(run_id, None, "local", action, "任务已入队")?;
            }
            "approve" => {
                check(text(&run, "mode") == "chain" && text(&run, "status") == "waiting_approval", "当前状态不处于待确认门禁")?;
                let jobs = self.db.pipeline_jobs_for_run(run_id)?;
                let mut deps_by_platform: HashMap<String, Vec<Value>> = HashMap::new();
                for job in &jobs {
                    if text(job, "kind") == "dependency" {
                        check(text(job, "status") == "succeeded", "上游依赖任务尚未全部成功")?;
                        let artifacts = self.package_artifacts_for_job(text(job, "id"), job["attempt"].as_i64().unwrap_or(1))?;
                        check(!artifacts.is_empty(), &format!("{} 依赖产物缺失", text(job, "platform")))?;
                        deps_by_platform.insert(text(job, "platform").to_string(), artifacts);
                    }
                }
                for mut job in jobs {
                    if text(&job, "kind") == "app" && text(&job, "status") == "held" {
                        let plat = text(&job, "platform");
                        let deps = deps_by_platform.get(plat).ok_or_else(|| format!("{plat} 依赖产物缺失"))?;
                        job["dependencies"] = json!(deps);
                        job["status"] = json!("queued");
                        self.db.put("pipeline_jobs", &job)?;
                    }
                }
                run["approvedBy"] = json!("local");
                run["approvedAt"] = json!(now());
                run["status"] = json!("running");
                self.db.put("pipeline_runs", &run)?;
                self.pipeline_event(run_id, None, "local", "approve", "已确认采用依赖产物")?;
            }
            "cancel" => {
                check(!is_terminal_pipeline_status(text(&run, "status")) && text(&run, "status") != "canceling", "当前状态不允许取消")?;
                let jobs = self.db.pipeline_jobs_for_run(run_id)?;
                let mut still_active = false;
                for mut job in jobs {
                    match text(&job, "status") {
                        "held" | "queued" => {
                            job["status"] = json!("canceled");
                            job["finishedAt"] = json!(now());
                            self.db.put("pipeline_jobs", &job)?;
                        }
                        "running" | "dispatching" | "dispatch_unknown" => {
                            job["status"] = json!("canceling");
                            self.db.put("pipeline_jobs", &job)?;
                            still_active = true;
                        }
                        "canceling" => still_active = true,
                        _ => {}
                    }
                }
                run["status"] = json!(if still_active { "canceling" } else { "canceled" });
                self.db.put("pipeline_runs", &run)?;
                self.pipeline_event(run_id, None, "local", "cancel", if still_active { "已请求取消运行中任务" } else { "已取消" })?;
            }
            _ => return Err(format!("未知流水线操作：{action}")),
        }
        self.pipeline_detail(run_id)
    }

    pub fn retry_pipeline_job(&self, run_id: &str, job_id: &str) -> Result<Value> {
        let mut run = self.db.need("pipeline_runs", run_id)?;
        check(!matches!(text(&run, "status"), "canceling" | "canceled" | "preparing"), "当前计划状态不允许重试")?;
        let mut job = self.db.need("pipeline_jobs", job_id)?;
        check(text(&job, "runId") == run_id, "任务不属于该构建计划")?;
        check(matches!(text(&job, "status"), "failed" | "interrupted"), "仅失败或中断的任务可重试")?;
        if text(&job, "kind") == "dependency" && run["approvedAt"].is_string() {
            return Err("依赖已被采用，请新建构建以替换它".into());
        }
        job["status"] = json!("queued");
        job["attempt"] = json!(job["attempt"].as_i64().unwrap_or(1) + 1);
        job["runnerId"] = Value::Null;
        job["leaseHash"] = Value::Null;
        job["leaseUntil"] = Value::Null;
        job["startedAt"] = Value::Null;
        job["finishedAt"] = Value::Null;
        job["externalId"] = Value::Null;
        job["externalUrl"] = Value::Null;
        job["error"] = json!("");
        self.db.put("pipeline_jobs", &job)?;
        run["status"] = json!("running");
        self.db.put("pipeline_runs", &run)?;
        self.pipeline_event(run_id, Some(job_id), "local", "retry", &format!("{} 第 {} 次尝试", text(&job, "platform"), job["attempt"]))?;
        self.pipeline_detail(run_id)
    }

    pub fn refresh_pipeline_run(&self, run_id: &str) -> Result<Value> {
        let mut run = self.db.need("pipeline_runs", run_id)?;
        if matches!(text(&run, "status"), "draft" | "preparing" | "preparation_failed" | "succeeded" | "canceled") {
            return Ok(run);
        }
        let jobs = self.db.pipeline_jobs_for_run(run_id)?;
        let (mut active, mut failed, mut held) = (false, false, false);
        for job in &jobs {
            match text(job, "status") {
                "held" => held = true,
                s if is_terminal_pipeline_status(s) => {
                    if matches!(s, "failed" | "interrupted") {
                        failed = true;
                    }
                }
                _ => active = true,
            }
        }
        let next = if text(&run, "status") == "canceling" {
            if active { "canceling" } else { "canceled" }
        } else if active {
            "running"
        } else if failed {
            "failed"
        } else if held {
            "waiting_approval"
        } else {
            "succeeded"
        };
        let prev = text(&run, "status").to_string();
        run["status"] = json!(next);
        self.db.put("pipeline_runs", &run)?;
        if prev != next {
            let label = format!("v{}+{}", text(&run, "version"), text(&run, "buildNumber"));
            match next {
                "waiting_approval" => {
                    let _ = self.event("approval", "warning", "流水线等待确认", &format!("{label} · 依赖产物已就绪"), None);
                }
                "succeeded" => {
                    let _ = self.event("build", "success", "流水线构建成功", &label, None);
                }
                "failed" => {
                    let _ = self.event("build", "error", "流水线构建失败", &label, None);
                }
                _ => {}
            }
        }
        Ok(run)
    }

    async fn dispatch_github_job(&self, job: &Value, run: &Value) -> Result<()> {
        let snap = &job["profileSnapshot"];
        let account = self.db.need("accounts", text(snap, "accountId"))?;
        check(text(&account, "provider") == "github", "仅支持调度 GitHub Actions")?;
        let wf_repo = snap["workflowRepo"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text(snap, "repository"));
        let workflow = required(snap, "workflow")?;
        let wf_ref = required(snap, "workflowRef")?;
        let marker = format!("{}:{}", text(job, "id"), job["attempt"].as_i64().unwrap_or(1));
        let path = format!(
            "repos/{}/actions/workflows/{}/dispatches",
            repo_path(wf_repo),
            segment(workflow)
        );
        let body = json!({
            "ref": wf_ref,
            "inputs": {
                "job_id": text(job, "id"),
                "attempt": job["attempt"].as_i64().unwrap_or(1).to_string(),
                "request_id": marker,
                "repository": text(snap, "repository"),
                "source_sha": text(job, "sourceSha"),
                "version": text(run, "version"),
                "build_number": text(run, "buildNumber"),
                "recipe": text(snap, "recipeKey"),
            }
        });
        let resp = self.api(&account, Method::POST, &path, Some(body)).await?;
        if let Ok(val) = resp.json::<Value>().await {
            if let Some(eid) = val["workflow_run_id"].as_i64() {
                let mut updated = self.db.need("pipeline_jobs", text(job, "id"))?;
                updated["externalId"] = json!(eid.to_string());
                if let Some(u) = val["html_url"].as_str() {
                    updated["externalUrl"] = json!(u);
                }
                self.db.put("pipeline_jobs", &updated)?;
            }
        }
        Ok(())
    }

    async fn find_github_workflow_run(&self, account: &Value, job: &Value) -> Result<Option<Value>> {
        let snap = &job["profileSnapshot"];
        let wf_repo = snap["workflowRepo"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text(snap, "repository"));
        if let Some(eid) = job["externalId"].as_str().filter(|s| !s.is_empty()) {
            let path = format!("repos/{}/actions/runs/{}", repo_path(wf_repo), segment(eid));
            let Some(run) = self.api_get_json_cached(account, &path).await? else { return Ok(None); };
            return Ok(Some(run));
        }
        let workflow = required(snap, "workflow")?;
        let path = format!(
            "repos/{}/actions/workflows/{}/runs?event=workflow_dispatch&per_page=100",
            repo_path(wf_repo),
            segment(workflow)
        );
        let Some(list) = self.api_get_json_cached(account, &path).await? else { return Ok(None); };
        let marker = format!("{}:{}", text(job, "id"), job["attempt"].as_i64().unwrap_or(1));
        let found = list["workflow_runs"]
            .as_array()
            .and_then(|arr| arr.iter().find(|r| text(r, "display_title").contains(&marker)))
            .cloned();
        Ok(found)
    }

    async fn sync_github_job_progress(&self, account: &Value, job: &Value, ext_run: &Value) -> Result<()> {
        let snap = &job["profileSnapshot"];
        let wf_repo = snap["workflowRepo"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text(snap, "repository"));
        let ext_id = ext_run["id"].to_string();
        let path = format!("repos/{}/actions/runs/{}/jobs?per_page=50", repo_path(wf_repo), segment(&ext_id));
        let mut out = format!("[GitHub Actions] status={}", text(ext_run, "status"));
        if !text(ext_run, "conclusion").is_empty() {
            out.push_str(&format!(" conclusion={}", text(ext_run, "conclusion")));
        }
        if let Some(u) = ext_run["html_url"].as_str() {
            out.push_str(&format!(" {u}"));
        }
        if let Ok(Some(data)) = self.api_get_json_cached(account, &path).await {
            for j in data["jobs"].as_array().unwrap_or(&Vec::new()) {
                let conc = text(j, "conclusion");
                let suffix = if conc.is_empty() { String::new() } else { format!("/{conc}") };
                out.push_str(&format!("\n  job: {} ({}{suffix})", text(j, "name"), text(j, "status")));
                for step in j["steps"].as_array().unwrap_or(&Vec::new()) {
                    if text(step, "status") == "queued" {
                        continue;
                    }
                    let sc = text(step, "conclusion");
                    let ss = if sc.is_empty() { String::new() } else { format!("/{sc}") };
                    out.push_str(&format!("\n    - [{}{ss}] {}", text(step, "status"), text(step, "name")));
                }
            }
        }
        let attempt = job["attempt"].as_i64().unwrap_or(1);
        let existing = self.db.pipeline_logs(text(job, "id"), attempt, -1, 2000)?;
        let arr = existing.as_array().cloned().unwrap_or_default();
        if arr.last().map(|l| text(l, "text")) == Some(out.as_str()) {
            return Ok(());
        }
        let next_seq = arr.last().and_then(|l| l["seq"].as_i64()).map(|n| n + 1).unwrap_or(0);
        let redacted = self.secrets.redact(&out);
        self.db.append_pipeline_logs(text(job, "id"), attempt, &[(next_seq, "system".into(), redacted)])
    }

    async fn finalize_github_job(&self, account: &Value, mut job: Value, ext_run: &Value) -> Result<()> {
        let snap = job["profileSnapshot"].clone();
        let wf_repo = snap["workflowRepo"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| text(&snap, "repository"));
        let ext_id = ext_run["id"].to_string();
        let conclusion = text(ext_run, "conclusion");
        let (final_status, err_msg) = if text(&job, "status") == "canceling" || conclusion == "cancelled" {
            ("canceled", String::new())
        } else if conclusion == "success" {
            let path = format!("repos/{}/actions/runs/{}/artifacts?per_page=100", repo_path(wf_repo), segment(&ext_id));
            let resp = self.api(account, Method::GET, &path, None).await?;
            let data: Value = resp.json().await.map_err(|_| "GitHub Artifacts 响应无效")?;
            let mut count = 0usize;
            let run = self.db.need("pipeline_runs", text(&job, "runId"))?;
            for item in data["artifacts"].as_array().unwrap_or(&Vec::new()) {
                if item["expired"] == true || text(item, "name").is_empty() {
                    continue;
                }
                let aid = format!("gh:{}:{}", text(&job, "id"), item["id"]);
                let url = format!("https://github.com/{wf_repo}/actions/runs/{ext_id}/artifacts/{}", item["id"]);
                let raw_digest = text(item, "digest").trim().to_ascii_lowercase();
                let sha = raw_digest
                    .strip_prefix("sha256:")
                    .unwrap_or(&raw_digest)
                    .to_string();
                let sha = if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) { sha } else { String::new() };
                self.db.put("artifacts", &json!({
                    "id": aid,
                    "runId": Value::Null,
                    "pipelineRunId": text(&job, "runId"),
                    "jobId": text(&job, "id"),
                    "attempt": job["attempt"].as_i64().unwrap_or(1),
                    "runnerId": "github-actions",
                    "projectName": text(&snap, "repository"),
                    "name": text(item, "name"),
                    "role": "package",
                    "kind": artifact_kind(text(item, "name")),
                    "platform": text(&job, "platform"),
                    "sourceSha": text(&job, "sourceSha"),
                    "tag": text(&job, "tag"),
                    "sizeBytes": item["size_in_bytes"].as_u64().unwrap_or(0),
                    "sha256": sha,
                    "origin": "remote",
                    "storageState": "remote",
                    "stored": false,
                    "externalUrl": url,
                    "localPath": Value::Null,
                    "version": text(&run, "version"),
                    "createdAt": now(),
                }))?;
                count += 1;
            }
            if count == 0 {
                ("failed", "workflow_produced_no_artifacts".to_string())
            } else {
                ("succeeded", String::new())
            }
        } else {
            let label = if conclusion.is_empty() { "failed" } else { conclusion };
            ("failed", format!("github_workflow_{label}"))
        };
        job["status"] = json!(final_status);
        job["error"] = json!(err_msg);
        job["finishedAt"] = json!(now());
        self.db.put("pipeline_jobs", &job)?;
        let _ = self.pipeline_event(text(&job, "runId"), Some(text(&job, "id")), "github-actions", final_status, wf_repo);
        let _ = self.refresh_pipeline_run(text(&job, "runId"));
        Ok(())
    }

    pub async fn reconcile_pipelines(&self) -> Result<()> {
        let now_ts = chrono::Utc::now();
        let all_jobs = self.db.all("pipeline_jobs")?;

        // 1. Expire stale runner leases cleanly without losing evidence.
        for mut job in all_jobs.clone() {
            if matches!(text(&job, "status"), "running" | "canceling") {
                if let Some(until) = job["leaseUntil"].as_str() {
                    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(until) {
                        if parsed.with_timezone(&chrono::Utc) < now_ts {
                            job["status"] = json!("interrupted");
                            job["error"] = json!("runner_lease_expired");
                            job["finishedAt"] = json!(now());
                            job["leaseUntil"] = Value::Null;
                            let _ = self.db.put("pipeline_jobs", &job);
                            let _ = self.pipeline_event(text(&job, "runId"), Some(text(&job, "id")), "system", "interrupted", "runner_lease_expired");
                        }
                    }
                }
            }
        }

        // 2. Dispatch queued GitHub jobs serially per runnerLabel, and poll active ones.
        let mut active_labels: HashSet<String> = HashSet::new();
        for job in self.db.all("pipeline_jobs")? {
            if matches!(text(&job, "status"), "dispatching" | "dispatch_unknown" | "running" | "canceling") {
                let snap = &job["profileSnapshot"];
                if text(snap, "executor") == "github" {
                    active_labels.insert(text(snap, "runnerLabel").to_string());
                }
            }
        }

        for mut job in self.db.all("pipeline_jobs")? {
            let snap = job["profileSnapshot"].clone();
            if text(&snap, "executor") != "github" {
                continue;
            }
            let status = text(&job, "status").to_string();
            if status == "queued" {
                let label = text(&snap, "runnerLabel").to_string();
                if active_labels.contains(&label) {
                    continue;
                }
                let deps = job["dependencies"].as_array().cloned().unwrap_or_default();
                let deps_ready = deps.iter().all(|d| {
                    self.db.get("artifacts", text(d, "id")).ok().flatten().is_some_and(|a| a["stored"] == true)
                });
                if !deps_ready {
                    continue;
                }
                if self.is_background_throttled(text(&snap, "accountId")).is_some() {
                    continue;
                }
                active_labels.insert(label);
                job["status"] = json!("dispatching");
                job["startedAt"] = json!(now());
                self.db.put("pipeline_jobs", &job)?;
                let run = self.db.need("pipeline_runs", text(&job, "runId"))?;
                if let Err(err) = self.dispatch_github_job(&job, &run).await {
                    job["error"] = json!(err);
                    if super::providers::is_rate_limit_error(&err) {
                        job["status"] = json!("queued");
                        active_labels.remove(&text(&snap, "runnerLabel").to_string());
                    } else if err.starts_with("40") || err.starts_with("422") || err.contains("401") || err.contains("403") || err.contains("404") || err.contains("422") {
                        job["status"] = json!("failed");
                        job["finishedAt"] = json!(now());
                    }
                    let _ = self.db.put("pipeline_jobs", &job);
                }
                continue;
            }

            if matches!(status.as_str(), "dispatching" | "dispatch_unknown" | "running" | "canceling") {
                if self.is_background_throttled(text(&snap, "accountId")).is_some() {
                    continue;
                }
                let Ok(account) = self.db.need("accounts", text(&snap, "accountId")) else { continue; };
                match self.find_github_workflow_run(&account, &job).await {
                    Ok(Some(ext_run)) => {
                        let ext_id = ext_run["id"].to_string();
                        job["externalId"] = json!(ext_id);
                        if let Some(u) = ext_run["html_url"].as_str() {
                            job["externalUrl"] = json!(u);
                        }
                        if text(&ext_run, "status") == "in_progress" && matches!(status.as_str(), "dispatching" | "dispatch_unknown") {
                            job["status"] = json!("running");
                            job["error"] = json!("");
                        }
                        let _ = self.db.put("pipeline_jobs", &job);
                        let _ = self.sync_github_job_progress(&account, &job, &ext_run).await;
                        if text(&ext_run, "status") == "completed" {
                            let _ = self.finalize_github_job(&account, job, &ext_run).await;
                        } else if status == "canceling" {
                            let wf_repo = snap["workflowRepo"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| text(&snap, "repository"));
                            let _ = self.api(&account, Method::POST, &format!("repos/{}/actions/runs/{}/cancel", repo_path(wf_repo), segment(&ext_id)), None).await;
                        }
                    }
                    Ok(None) => {
                        if status == "dispatching" {
                            if let Some(started) = job["startedAt"].as_str() {
                                if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(started) {
                                    if now_ts - parsed.with_timezone(&chrono::Utc) > chrono::Duration::minutes(2) {
                                        job["status"] = json!("dispatch_unknown");
                                        job["error"] = json!("dispatch_requires_reconciliation");
                                        let _ = self.db.put("pipeline_jobs", &job);
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {}
                }
            }
        }

        // 3. Refresh non-terminal runs.
        for run in self.db.all("pipeline_runs")? {
            if matches!(text(&run, "status"), "running" | "waiting_approval" | "canceling" | "failed") {
                let _ = self.refresh_pipeline_run(text(&run, "id"));
            }
        }
        Ok(())
    }
}
