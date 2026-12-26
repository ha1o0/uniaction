use super::{models::*, Core};
use reqwest::{header::HeaderMap, Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};

const PAGE_SIZE: usize = 100;
const MAX_SCAN_PAGES: u64 = 20;
const CACHE_VERSION: &str = "v2";

#[derive(Serialize, Deserialize)]
struct Folder {
    path: String,
    prefix: String,
    depth: u8,
    offset: u64,
}

#[derive(Clone)]
struct ProjectQuery {
    query: String,
    scope: String,
    visibility: String,
    sort: String,
    page: u64,
    refresh: bool,
}

struct RemotePage {
    record: Value,
    from_cache: bool,
    status_not_modified: bool,
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>().replace('+', "%20")
}

fn parse_query(args: &Value, provider: &str) -> Result<ProjectQuery> {
    let query = match args.get("query") { Some(q) => q.as_str().ok_or("搜索词须为文本")?.trim().to_string(), None => String::new() };
    check(query.chars().count() <= 256, "搜索词不能超过 256 个字符")?;
    let scope = match args.get("scope") { Some(v) if !v.is_null() => v.as_str().ok_or("筛选范围须为文本")?.to_string(), _ => "all".to_string() };
    check(["all", "owner", "member", "enabled"].contains(&scope.as_str()), "不支持的仓库范围筛选")?;
    let visibility = match args.get("visibility") { Some(v) if !v.is_null() => v.as_str().ok_or("可见性筛选须为文本")?.to_string(), _ => "all".to_string() };
    check(["all", "private", "public"].contains(&visibility.as_str()), "不支持的可见性筛选")?;
    let sort = match args.get("sort") { Some(v) if !v.is_null() => v.as_str().ok_or("排序方式须为文本")?.to_string(), _ => "updated".to_string() };
    check(["updated", "pushed", "name"].contains(&sort.as_str()), "不支持的排序方式")?;
    let page = match args.get("page") { Some(page) => page.as_u64().ok_or("页码须为正整数")?, None => 1 };
    check((1..=100_000).contains(&page), "页码超出范围")?;
    check(provider != "jenkins" || query.is_empty(), "Jenkins 未提供通用仓库搜索接口，请手动浏览目录")?;
    let refresh = match args.get("refresh") { Some(v) => v.as_bool().ok_or("刷新标记须为布尔值")?, None => false };
    Ok(ProjectQuery { query, scope, visibility, sort, page, refresh })
}

fn page_query_key(scope: &str, visibility: &str, sort: &str, query: &str) -> String {
    json!([CACHE_VERSION, scope, visibility, sort, query]).to_string()
}

fn page_record_id(account_id: &str, query_key: &str, page: u64) -> String {
    json!([account_id, query_key, page]).to_string()
}

// Use pagination links only on the same authenticated endpoint. Never forward credentials to a link's host.
fn next_path(core: &Core, account: &Value, path: &str, headers: &HeaderMap) -> Result<Option<String>> {
    let Some(link) = headers.get("link").and_then(|v| v.to_str().ok()) else { return Ok(None); };
    let pattern = regex::Regex::new(r#"<([^>]+)>\s*;\s*rel="([^"]+)""#).unwrap();
    for captures in pattern.captures_iter(link) {
        if !captures[2].split_whitespace().any(|rel| rel == "next") { continue; }
        let current = url::Url::parse(&core.provider_url(account, path)).map_err(|_| "实例地址无效")?;
        let next = current.join(&captures[1]).map_err(|_| "分页链接格式错误")?;
        check(
            next.origin() == current.origin()
                && next.path() == current.path()
                && next.username().is_empty()
                && next.password().is_none()
                && next.fragment().is_none(),
            "拒绝不可信的仓库分页链接",
        )?;
        let mut result = path.split('?').next().unwrap_or("").to_string();
        if let Some(query) = next.query() { result.push('?'); result.push_str(query); }
        check(result != path, "仓库分页链接未前进")?;
        return Ok(Some(result));
    }
    Ok(None)
}

fn request_path(provider: &str, scope: &str, visibility: &str, sort: &str, query: &str, page: u64) -> String {
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    params.append_pair("per_page", &PAGE_SIZE.to_string());
    params.append_pair("page", &page.to_string());
    if provider == "github" {
        let affiliation = match scope {
            "owner" => "owner",
            "member" => "collaborator,organization_member",
            _ => "owner,collaborator,organization_member",
        };
        params.append_pair("affiliation", affiliation);
        if visibility == "private" || visibility == "public" {
            params.append_pair("visibility", visibility);
        }
        match sort {
            "pushed" => { params.append_pair("sort", "pushed").append_pair("direction", "desc"); }
            "name" => { params.append_pair("sort", "full_name").append_pair("direction", "asc"); }
            _ => { params.append_pair("sort", "updated").append_pair("direction", "desc"); }
        }
        format!("user/repos?{}", params.finish())
    } else {
        params.append_pair("membership", "true");
        if scope == "owner" { params.append_pair("owned", "true"); }
        if visibility == "private" || visibility == "public" {
            params.append_pair("visibility", visibility);
        }
        match sort {
            "name" => { params.append_pair("order_by", "name").append_pair("sort", "asc"); }
            _ => { params.append_pair("order_by", "last_activity_at").append_pair("sort", "desc"); }
        }
        if !query.is_empty() {
            params.append_pair("search", query).append_pair("search_namespaces", "true");
        }
        format!("projects?{}", params.finish())
    }
}

fn sort_projects(items: &mut [Value], sort: &str) {
    match sort {
        "name" => items.sort_by(|a, b| text(a, "fullName").to_ascii_lowercase().cmp(&text(b, "fullName").to_ascii_lowercase())),
        "pushed" => items.sort_by(|a, b| {
            text(b, "pushedAt").cmp(text(a, "pushedAt"))
                .then_with(|| text(a, "fullName").to_ascii_lowercase().cmp(&text(b, "fullName").to_ascii_lowercase()))
        }),
        _ => items.sort_by(|a, b| {
            text(b, "updatedAt").cmp(text(a, "updatedAt"))
                .then_with(|| text(a, "fullName").to_ascii_lowercase().cmp(&text(b, "fullName").to_ascii_lowercase()))
        }),
    }
}

fn matches_filters(project: &Value, q: &ProjectQuery, check_scope: bool) -> bool {
    if check_scope {
        match q.scope.as_str() {
            "owner" if project["isOwner"] != true => return false,
            "member" if project["isOwner"] == true => return false,
            "enabled" if project["enabled"] != true => return false,
            _ => {}
        }
    }
    if q.visibility != "all" && text(project, "visibility") != q.visibility {
        return false;
    }
    if !q.query.is_empty() {
        let needle = q.query.to_lowercase();
        if !text(project, "fullName").to_lowercase().contains(&needle) {
            return false;
        }
    }
    true
}

fn paginate_response(mut items: Vec<Value>, q: &ProjectQuery, fetched_at: String, from_cache: bool, notice: Option<String>) -> Value {
    sort_projects(&mut items, &q.sort);
    let total = items.len();
    let start = ((q.page as usize).saturating_sub(1)).saturating_mul(PAGE_SIZE);
    let page_items = if start < total { items[start..(start + PAGE_SIZE).min(total)].to_vec() } else { vec![] };
    let has_next = start + PAGE_SIZE < total;
    json!({
        "items": page_items,
        "page": q.page,
        "pageSize": PAGE_SIZE,
        "query": q.query,
        "scope": q.scope,
        "visibility": q.visibility,
        "sort": q.sort,
        "hasNext": has_next,
        "total": total,
        "fetchedAt": fetched_at,
        "fromCache": from_cache,
        "notice": notice,
    })
}

impl Core {
    fn project_page_result(&self, page: &Value, q: &ProjectQuery, from_cache: bool) -> Result<Value> {
        let mut items = vec![];
        for id in page["projectIds"].as_array().ok_or("仓库缓存格式错误")? {
            if let Some(project) = self.db.get("projects", id.as_str().ok_or("仓库缓存 ID 错误")?)? {
                items.push(project);
            }
        }
        Ok(json!({
            "items": items,
            "page": page["page"],
            "pageSize": PAGE_SIZE,
            "query": q.query,
            "scope": q.scope,
            "visibility": q.visibility,
            "sort": q.sort,
            "hasNext": page["hasNext"],
            "total": page["total"],
            "fetchedAt": page["fetchedAt"],
            "fromCache": from_cache,
            "notice": page["notice"],
        }))
    }

    fn cache_remote_project(&self, account: &Value, item: &Value) -> Result<Value> {
        let provider = text(account, "provider");
        let account_username = text(account, "username");
        let external = item["id"].as_str().map(str::to_string).or_else(|| item["id"].as_u64().map(|n| n.to_string())).ok_or("仓库缺少有效 ID")?;
        let name = item["full_name"].as_str().or(item["path_with_namespace"].as_str()).filter(|s| !s.is_empty()).ok_or("仓库缺少名称")?;
        let visibility = item["visibility"].as_str()
            .or_else(|| item["private"].as_bool().map(|p| if p { "private" } else { "public" }))
            .unwrap_or("public");
        let (updated_at, pushed_at, owner_login, is_owner) = if provider == "gitlab" {
            let updated = item["last_activity_at"].as_str().or_else(|| item["updated_at"].as_str()).unwrap_or("");
            let owner = item["owner"]["username"].as_str()
                .or_else(|| item["namespace"]["full_path"].as_str())
                .unwrap_or("");
            let owned = !account_username.is_empty() && (
                item["owner"]["username"].as_str().is_some_and(|u| u.eq_ignore_ascii_case(account_username))
                    || (item["namespace"]["kind"].as_str() == Some("user")
                        && item["namespace"]["full_path"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(account_username)))
            );
            (updated, updated, owner, owned)
        } else {
            let updated = item["updated_at"].as_str().unwrap_or("");
            let pushed = item["pushed_at"].as_str().unwrap_or(updated);
            let owner = item["owner"]["login"].as_str().unwrap_or("");
            let owned = !account_username.is_empty() && owner.eq_ignore_ascii_case(account_username);
            (updated, pushed, owner, owned)
        };
        self.db.cache_project(json!({
            "id": format!("{}:{external}", text(account, "id")),
            "accountId": account["id"],
            "externalId": external,
            "fullName": name,
            "defaultBranch": item["default_branch"].as_str().unwrap_or("main"),
            "enabled": false,
            "groupTag": "",
            "webUrl": item["html_url"].as_str().or(item["web_url"].as_str()).unwrap_or(""),
            "updatedAt": updated_at,
            "pushedAt": pushed_at,
            "visibility": visibility,
            "archived": item["archived"].as_bool().unwrap_or(false),
            "ownerLogin": owner_login,
            "isOwner": is_owner,
        }))
    }

    async fn fetch_remote_page(&self, account: &Value, scope: &str, visibility: &str, sort: &str, query: &str, page: u64, refresh: bool) -> Result<RemotePage> {
        let account_id = required(account, "id")?;
        let provider = required(account, "provider")?;
        let query_key = page_query_key(scope, visibility, sort, query);
        let key = page_record_id(account_id, &query_key, page);
        let cached = self.db.get("project_pages", &key)?;
        if !refresh {
            if let Some(cached) = cached {
                return Ok(RemotePage { record: cached, from_cache: true, status_not_modified: false });
            }
        }
        let previous = if page > 1 {
            Some(self.db.need("project_pages", &page_record_id(account_id, &query_key, page - 1)).map_err(|_| "请先加载上一页")?)
        } else {
            None
        };
        if let Some(previous) = &previous { check(previous["hasNext"] == true, "已经是最后一页")?; }
        let path = if let Some(previous) = &previous {
            required(previous, "nextPath")?.to_string()
        } else {
            request_path(provider, scope, visibility, sort, query, page)
        };
        let response = self.api_with_etag(account, Method::GET, &path, None, cached.as_ref().and_then(|v| v["etag"].as_str())).await?;
        if response.status() == StatusCode::NOT_MODIFIED {
            let mut cached = cached.ok_or("上游返回 304，但本地没有对应页面")?;
            cached["fetchedAt"] = json!(now());
            self.db.put("project_pages", &cached)?;
            return Ok(RemotePage { record: cached, from_cache: true, status_not_modified: true });
        }
        check(response.status().is_success(), "仓库接口返回重定向，请检查实例地址")?;
        let headers = response.headers().clone();
        let mut next = next_path(self, account, &path, &headers)?;
        let data: Value = response.json().await.map_err(|_| "仓库接口返回非预期 JSON")?;
        let items = data.as_array().ok_or("仓库列表格式错误")?;
        check(items.len() <= PAGE_SIZE, "上游返回的仓库数量超过单页限制")?;
        let mut projects = vec![];
        for item in items { projects.push(self.cache_remote_project(account, item)?); }
        if next.is_none() && !headers.contains_key("link") {
            if provider == "gitlab" {
                if headers.contains_key("x-next-page") {
                    if let Some(number) = headers.get("x-next-page").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) {
                        if number > page { next = Some(request_path(provider, scope, visibility, sort, query, number)); }
                    }
                } else if items.len() == PAGE_SIZE {
                    next = Some(request_path(provider, scope, visibility, sort, query, page + 1));
                }
            } else if items.len() == PAGE_SIZE {
                next = Some(request_path(provider, scope, visibility, sort, query, page + 1));
            }
        }
        let record = json!({
            "id": key,
            "accountId": account_id,
            "query": query_key,
            "page": page,
            "fetchedAt": now(),
            "projectIds": projects.iter().map(|p| p["id"].clone()).collect::<Vec<_>>(),
            "etag": headers.get("etag").and_then(|v| v.to_str().ok()).map_or(Value::Null, |v| json!(v)),
            "hasNext": next.is_some(),
            "nextPath": next,
            "total": Value::Null,
            "notice": Value::Null,
        });
        // Refreshing a page can change later page boundaries, while monitored project records remain intact.
        if refresh { self.db.discard_project_pages_after(account_id, &query_key, page)?; }
        self.db.put("project_pages", &record)?;
        Ok(RemotePage { record, from_cache: false, status_not_modified: false })
    }

    async fn scan_accessible_projects(&self, account: &Value, scope: &str, query: &str, refresh: bool) -> Result<(Vec<Value>, String, bool, bool)> {
        let mut seen = HashSet::new();
        let mut items = vec![];
        let mut fetched_any = false;
        let mut truncated = false;
        let mut fetched_at = now();
        let mut force_refresh = refresh;
        for page in 1..=MAX_SCAN_PAGES {
            let result = self.fetch_remote_page(account, scope, "all", "updated", query, page, force_refresh).await?;
            if result.status_not_modified { force_refresh = false; }
            if !result.from_cache { fetched_any = true; }
            if let Some(ts) = result.record["fetchedAt"].as_str() { fetched_at = ts.to_string(); }
            if let Some(ids) = result.record["projectIds"].as_array() {
                for id in ids {
                    if let Some(id_str) = id.as_str() {
                        if seen.insert(id_str.to_string()) {
                            if let Some(project) = self.db.get("projects", id_str)? {
                                items.push(project);
                            }
                        }
                    }
                }
            }
            if result.record["hasNext"] != true {
                return Ok((items, fetched_at, !fetched_any, false));
            }
            if page == MAX_SCAN_PAGES {
                truncated = true;
            }
        }
        Ok((items, fetched_at, !fetched_any, truncated))
    }

    pub async fn project_page(&self, args: &Value) -> Result<Value> {
        let _guard = self.project_loading.lock().await;
        let account_id = required(args, "accountId")?;
        let account = self.db.need("accounts", account_id)?;
        let provider = required(&account, "provider")?;
        let q = parse_query(args, provider)?;

        if q.scope == "enabled" {
            let items: Vec<Value> = self.db.all("projects")?.into_iter()
                .filter(|p| text(p, "accountId") == account_id && matches_filters(p, &q, true))
                .collect();
            return Ok(paginate_response(items, &q, now(), true, None));
        }

        if provider == "jenkins" {
            let query_key = page_query_key("all", "all", "name", "");
            let key = page_record_id(account_id, &query_key, q.page);
            if !q.refresh {
                if let Some(cached) = self.db.get("project_pages", &key)? {
                    return self.project_page_result(&cached, &q, true);
                }
            }
            let previous = if q.page > 1 {
                Some(self.db.need("project_pages", &page_record_id(account_id, &query_key, q.page - 1)).map_err(|_| "请先加载上一页")?)
            } else {
                None
            };
            if let Some(previous) = &previous { check(previous["hasNext"] == true, "已经是最后一页")?; }
            let mut folders: VecDeque<Folder> = if let Some(previous) = &previous {
                serde_json::from_value(previous["pending"].clone()).map_err(|_| "Jenkins 目录缓存错误")?
            } else {
                VecDeque::from([Folder { path: String::new(), prefix: String::new(), depth: 0, offset: 0 }])
            };
            let folder = folders.pop_front().ok_or("已经没有待浏览的目录")?;
            check(folder.depth < 20, "Jenkins 目录超过深度限制")?;
            let path = format!("{}api/json?tree=jobs[name,_class,color,buildable]{{{},{}}}", folder.path, folder.offset, folder.offset + PAGE_SIZE as u64);
            let data = self.api(&account, Method::GET, &path, None).await?.json::<Value>().await.map_err(|_| "Jenkins 目录格式错误")?;
            let items = data["jobs"].as_array().ok_or("Jenkins 目录缺少 jobs 列表")?;
            check(items.len() <= PAGE_SIZE, "Jenkins 返回的目录数量超过单页限制")?;
            let mut projects = vec![];
            for item in items {
                let name = required(item, "name")?;
                let full = if folder.prefix.is_empty() { name.to_string() } else { format!("{}/{name}", folder.prefix) };
                let child_path = format!("{}job/{}/", folder.path, encode(name));
                let class = text(item, "_class");
                if class.contains("Folder") || class.contains("MultiBranch") || class.contains("OrganizationFolder") {
                    folders.push_back(Folder { path: child_path, prefix: full, depth: folder.depth + 1, offset: 0 });
                } else {
                    projects.push(self.db.cache_project(json!({
                        "id": format!("{account_id}:{full}"),
                        "accountId": account_id,
                        "externalId": full,
                        "fullName": full,
                        "defaultBranch": "main",
                        "enabled": false,
                        "groupTag": "",
                        "webUrl": self.provider_url(&account, &child_path),
                    }))?);
                }
            }
            if items.len() == PAGE_SIZE {
                folders.push_front(Folder { offset: folder.offset + PAGE_SIZE as u64, ..folder });
            }
            let record = json!({
                "id": key,
                "accountId": account_id,
                "query": query_key,
                "page": q.page,
                "fetchedAt": now(),
                "projectIds": projects.iter().map(|p| p["id"].clone()).collect::<Vec<_>>(),
                "hasNext": !folders.is_empty(),
                "pending": folders,
                "total": Value::Null,
                "notice": "Jenkins 每次读取一个目录的至多 100 项，点击下一页继续浏览。",
            });
            if q.refresh { self.db.discard_project_pages_after(account_id, &query_key, q.page)?; }
            self.db.put("project_pages", &record)?;
            return self.project_page_result(&record, &q, false);
        }

        check(["github", "gitlab"].contains(&provider), "不支持的平台")?;

        // GitHub search scans only the authenticated account's accessible repos via /user/repos.
        if provider == "github" && !q.query.is_empty() {
            let (scanned, fetched_at, from_cache, truncated) = self.scan_accessible_projects(&account, &q.scope, "", q.refresh).await?;
            let filtered: Vec<Value> = scanned.into_iter().filter(|p| matches_filters(p, &q, false)).collect();
            let notice = truncated.then(|| format!("已检索前 {} 个可访问仓库，可切换范围或可见性缩小查找。", MAX_SCAN_PAGES * PAGE_SIZE as u64));
            return Ok(paginate_response(filtered, &q, fetched_at, from_cache, notice));
        }

        // GitLab API has membership=true and owned=true, so "member" (non-owned) filters client-side.
        if provider == "gitlab" && q.scope == "member" {
            let (scanned, fetched_at, from_cache, truncated) = self.scan_accessible_projects(&account, "all", &q.query, q.refresh).await?;
            let filtered: Vec<Value> = scanned.into_iter().filter(|p| matches_filters(p, &q, true)).collect();
            let notice = truncated.then(|| format!("已检索前 {} 个可访问仓库，可输入关键词缩小范围。", MAX_SCAN_PAGES * PAGE_SIZE as u64));
            return Ok(paginate_response(filtered, &q, fetched_at, from_cache, notice));
        }

        let remote = self.fetch_remote_page(&account, &q.scope, &q.visibility, &q.sort, &q.query, q.page, q.refresh).await?;
        self.project_page_result(&remote.record, &q, remote.from_cache)
    }
}
