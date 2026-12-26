use super::*;
use axum::{extract::{Request, State}, http::StatusCode, response::{IntoResponse, Response}, routing::any, Router};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Default)]
struct Fixture {
    requests: Arc<Mutex<Vec<String>>>,
    revision: Arc<AtomicUsize>,
    cooldown_mode: Arc<Mutex<Option<&'static str>>>,
    untrusted_link: Arc<Mutex<bool>>,
}

async fn handler(State(state): State<Fixture>, request: Request) -> Response {
    let uri = request.uri().to_string();
    state.requests.lock().unwrap().push(uri.clone());
    let path = request.uri().path();
    let params: HashMap<String, String> = url::form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes()).into_owned().collect();
    if path == "/api/v3/user" { return axum::Json(json!({"id":1,"login":"fixture"})).into_response(); }
    if path == "/api/v3/search/repositories" {
        return (StatusCode::GONE, axum::Json(json!({"message":"Global search must not be called"}))).into_response();
    }
    if let Some(mode) = *state.cooldown_mode.lock().unwrap() {
        return if mode == "limited" {
            (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "120")], axum::Json(json!({"message":"Rate limit"}))).into_response()
        } else {
            (StatusCode::FORBIDDEN, axum::Json(json!({"message":"Secondary rate limit"}))).into_response()
        };
    }
    let version = state.revision.load(Ordering::SeqCst);
    let etag = format!("\"projects-{version}\"");
    if request.headers().get("if-none-match").and_then(|v| v.to_str().ok()) == Some(&etag) {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    let page = params.get("page").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1);
    let second = page == 2;
    let search = params.get("search").map(String::as_str).unwrap_or("");
    let owned = params.get("owned").map(String::as_str) == Some("true");
    let visibility = params.get("visibility").map(String::as_str).unwrap_or("all");

    let items = if path == "/api/v4/projects" {
        let all = vec![
            json!({"id":42,"path_with_namespace":"fixture/alpha","default_branch":"main","visibility":"private","last_activity_at":"2026-12-20T00:00:00Z","owner":{"username":"fixture"},"namespace":{"kind":"user","full_path":"fixture"}}),
            json!({"id":43,"path_with_namespace":"acme/beta","default_branch":"main","visibility":"public","last_activity_at":"2026-12-25T00:00:00Z","namespace":{"kind":"group","full_path":"acme"}}),
        ];
        all.into_iter().filter(|item| {
            let is_owned = item["namespace"]["kind"] == "user";
            if owned && !is_owned { return false; }
            if visibility != "all" && item["visibility"] != visibility { return false; }
            if !search.is_empty() && !item["path_with_namespace"].as_str().unwrap_or("").contains(search) { return false; }
            true
        }).collect::<Vec<_>>()
    } else if second {
        vec![json!({
            "id":43,
            "full_name":"acme/design-system",
            "default_branch":"main",
            "private":false,
            "updated_at":"2026-12-24T00:00:00Z",
            "pushed_at":"2026-12-26T00:00:00Z",
            "owner":{"login":"acme","type":"Organization"}
        })]
    } else {
        vec![json!({
            "id":42,
            "full_name":if version > 0 { "team/renamed" } else { "fixture/first" },
            "default_branch":"main",
            "private":true,
            "updated_at":"2026-12-25T00:00:00Z",
            "pushed_at":"2026-12-25T00:00:00Z",
            "owner":{"login":"fixture","type":"User"}
        })]
    };

    let mut response = axum::Json(json!(items)).into_response();
    response.headers_mut().insert("etag", etag.parse().unwrap());
    if !second && path == "/api/v3/user/repos" {
        let untrusted = *state.untrusted_link.lock().unwrap();
        let link = if untrusted {
            "<https://untrusted.example/api/v3/user/repos?page=2>; rel=\"next\"".to_string()
        } else {
            format!("<{path}?per_page=100&page=2>; rel=\"next\"")
        };
        response.headers_mut().insert("link", link.parse().unwrap());
    }
    if path == "/api/v4/projects" {
        response.headers_mut().insert("x-next-page", (if page == 1 && search.is_empty() && !owned && visibility == "all" { "2" } else { "" }).parse().unwrap());
    }
    response
}

async fn fixture() -> (Fixture, String, tokio::task::JoinHandle<()>) {
    let state = Fixture::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(any(handler)).with_state(state.clone());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap(); });
    (state, base, task)
}

fn core_at(path: &std::path::Path, base: &str) -> Arc<Core> {
    let mut core = Core::open(path.to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets = secrets::Secrets::memory();
    for (id, provider) in [("a", "github"), ("b", "gitlab")] {
        core.secrets.set(id, "fixture-only").unwrap();
        core.db.put("accounts", &json!({
            "id":id,
            "provider":provider,
            "name":id,
            "username":"fixture",
            "authType":"pat",
            "secretRef":id,
            "status":"healthy",
            "baseUrl":if provider == "github" { format!("{base}/api/v3") } else { base.to_string() }
        })).unwrap();
    }
    core
}

#[tokio::test]
async fn project_pages_are_manual_persistent_and_keep_monitoring_on_refresh() {
    let (fixture, base, server) = fixture().await;
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path(), &base);
    let first = core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert_eq!(first["hasNext"], true);
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert_eq!(first["sort"], "updated");
    assert_eq!(first["items"][0]["visibility"], "private");
    assert_eq!(first["items"][0]["isOwner"], true);
    assert_eq!(fixture.requests.lock().unwrap().len(), 1, "Opening the picker must fetch only one page");
    let first_url = fixture.requests.lock().unwrap()[0].clone();
    assert!(first_url.starts_with("/api/v3/user/repos?"));
    assert!(first_url.contains("sort=updated") && first_url.contains("direction=desc"));
    assert!(first_url.contains("affiliation=owner%2Ccollaborator%2Corganization_member"));

    let mut project = first["items"][0].clone();
    project["enabled"] = json!(true);
    core.db.put("projects", &project).unwrap();
    core.db.put("build_runs", &json!({"id":"existing","accountId":"a","projectId":"a:42","sourceType":"remote","status":"success","startedAt":now()})).unwrap();

    let args = json!({"accountId":"a","page":2});
    let pages = futures_util::future::join_all((0..8).map(|_| core.project_page(&args))).await;
    assert!(pages.iter().all(|v| v.as_ref().unwrap()["page"] == 2));
    assert_eq!(fixture.requests.lock().unwrap().len(), 2, "Repeated requests must share the saved page");

    drop(core);
    let core = core_at(dir.path(), &base);
    let cached = core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert_eq!(cached["fromCache"], true);
    assert_eq!(cached["items"][0]["enabled"], true);
    assert_eq!(fixture.requests.lock().unwrap().len(), 2, "Restarting must preserve the page cache");

    let unchanged = core.project_page(&json!({"accountId":"a","refresh":true})).await.unwrap();
    assert_eq!(unchanged["items"][0]["enabled"], true);
    assert_eq!(core.db.all("project_pages").unwrap().len(), 2, "304 must retain later pages");

    fixture.revision.store(1, Ordering::SeqCst);
    let updated = core.project_page(&json!({"accountId":"a","refresh":true})).await.unwrap();
    assert_eq!(updated["items"][0]["fullName"], "team/renamed");
    assert_eq!(updated["items"][0]["enabled"], true);
    assert_eq!(core.db.all("project_pages").unwrap().len(), 1, "Changed page boundaries invalidate later page caches");
    assert!(core.db.get("build_runs", "existing").unwrap().is_some());

    core.save_account(&json!({"id":"a","provider":"github","name":"Updated","baseUrl":format!("{base}/api/v3"),"token":"fixture-replacement"})).await.unwrap();
    assert!(core.db.all("project_pages").unwrap().is_empty(), "Account edits must invalidate cached responses");
    assert_eq!(core.db.need("projects", "a:42").unwrap()["enabled"], true);
    server.abort();
}

#[tokio::test]
async fn github_search_scans_only_accessible_repos_with_filter_and_sort() {
    let (fixture, base, server) = fixture().await;
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path(), &base);

    // Searching GitHub scans /user/repos instead of /search/repositories.
    let result = core.project_page(&json!({"accountId":"a","query":"design"})).await.unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["fullName"], "acme/design-system");
    assert_eq!(result["total"], 1);
    assert_eq!(result["hasNext"], false);
    assert!(fixture.requests.lock().unwrap().iter().all(|u| u.starts_with("/api/v3/user/repos?")));

    // Subsequent search, visibility filter, and sort reuse cached pages with zero extra requests.
    let before = fixture.requests.lock().unwrap().len();
    let all_sorted = core.project_page(&json!({"accountId":"a","query":"e","sort":"pushed"})).await.unwrap();
    assert_eq!(all_sorted["items"][0]["fullName"], "acme/design-system", "pushedAt 2026-12-26 sorts before 2026-12-25");
    let by_name = core.project_page(&json!({"accountId":"a","query":"e","sort":"name"})).await.unwrap();
    assert_eq!(by_name["items"][0]["fullName"], "acme/design-system");
    let priv_only = core.project_page(&json!({"accountId":"a","query":"first","visibility":"private"})).await.unwrap();
    assert_eq!(priv_only["items"].as_array().unwrap().len(), 1);
    let priv_miss = core.project_page(&json!({"accountId":"a","query":"design","visibility":"private"})).await.unwrap();
    assert_eq!(priv_miss["items"].as_array().unwrap().len(), 0);
    assert_eq!(fixture.requests.lock().unwrap().len(), before, "Cached scan must serve follow-up searches locally");

    // Local enabled filter works with zero API calls.
    let mut p = core.db.need("projects", "a:42").unwrap();
    p["enabled"] = json!(true);
    core.db.put("projects", &p).unwrap();
    let enabled = core.project_page(&json!({"accountId":"a","scope":"enabled"})).await.unwrap();
    assert_eq!(enabled["items"].as_array().unwrap().len(), 1);
    assert_eq!(enabled["items"][0]["id"], "a:42");
    assert_eq!(fixture.requests.lock().unwrap().len(), before);

    // Owner/member browse requests pass affiliation and visibility to GitHub directly.
    core.project_page(&json!({"accountId":"a","scope":"owner","visibility":"private","sort":"name"})).await.unwrap();
    let last_url = fixture.requests.lock().unwrap().last().unwrap().clone();
    assert!(last_url.contains("affiliation=owner"));
    assert!(last_url.contains("visibility=private"));
    assert!(last_url.contains("sort=full_name") && last_url.contains("direction=asc"));
    server.abort();
}

#[tokio::test]
async fn gitlab_filters_sort_and_safe_pagination() {
    let (fixture, base, server) = fixture().await;
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path(), &base);

    let list = core.project_page(&json!({"accountId":"b"})).await.unwrap();
    assert_eq!(list["hasNext"], true);
    let first_url = fixture.requests.lock().unwrap()[0].clone();
    assert!(first_url.contains("membership=true"));
    assert!(first_url.contains("order_by=last_activity_at") && first_url.contains("sort=desc"));

    let search = core.project_page(&json!({"accountId":"b","query":"alpha & private=true","scope":"owner","visibility":"private"})).await.unwrap();
    assert_eq!(search["hasNext"], false);
    let search_url = fixture.requests.lock().unwrap().last().unwrap().clone();
    let query: HashMap<_, _> = url::form_urlencoded::parse(search_url.split('?').nth(1).unwrap().as_bytes()).into_owned().collect();
    assert_eq!(query.get("membership").unwrap(), "true");
    assert_eq!(query.get("owned").unwrap(), "true");
    assert_eq!(query.get("visibility").unwrap(), "private");
    assert_eq!(query.get("search").unwrap(), "alpha & private=true");
    assert!(!query.contains_key("private"));

    // Member scope excludes owned repositories locally.
    let member = core.project_page(&json!({"accountId":"b","scope":"member"})).await.unwrap();
    assert_eq!(member["total"], 1);
    assert_eq!(member["items"][0]["fullName"], "acme/beta");

    // Untrusted Link next header is rejected before making another request.
    *fixture.untrusted_link.lock().unwrap() = true;
    let before = fixture.requests.lock().unwrap().len();
    assert!(core.project_page(&json!({"accountId":"a","sort":"name"})).await.unwrap_err().contains("不可信"));
    assert_eq!(fixture.requests.lock().unwrap().len(), before + 1);
    server.abort();
}

#[tokio::test]
async fn provider_cooldown_stops_remote_requests_but_keeps_cached_pages_available() {
    let (fixture, base, server) = fixture().await;
    let dir = tempfile::tempdir().unwrap();
    let core = core_at(dir.path(), &base);
    core.project_page(&json!({"accountId":"a"})).await.unwrap();
    *fixture.cooldown_mode.lock().unwrap() = Some("limited");
    assert!(core.project_page(&json!({"accountId":"a","scope":"owner"})).await.unwrap_err().contains("限流"));
    assert!(core.project_page(&json!({"accountId":"a","scope":"member"})).await.unwrap_err().contains("限流"));
    assert_eq!(fixture.requests.lock().unwrap().len(), 2, "Requests during Retry-After must not reach the provider");
    assert_eq!(core.project_page(&json!({"accountId":"a"})).await.unwrap()["fromCache"], true);

    *fixture.cooldown_mode.lock().unwrap() = None;
    core.project_page(&json!({"accountId":"b"})).await.unwrap();
    *fixture.cooldown_mode.lock().unwrap() = Some("secondary");
    assert!(core.project_page(&json!({"accountId":"b","scope":"owner"})).await.unwrap_err().contains("60"));
    assert!(core.project_page(&json!({"accountId":"b","scope":"member"})).await.unwrap_err().contains("限流"));
    assert_eq!(fixture.requests.lock().unwrap().len(), 4);
    server.abort();
}

#[test]
fn project_cache_migration_preserves_existing_data_and_deletes_with_account() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite3");
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../../migrations/001_initial.sql")).unwrap();
    let account = json!({"id":"a","provider":"github","name":"Existing","baseUrl":"https://api.github.com","authType":"pat","secretRef":"fixture","status":"healthy"});
    connection.execute("INSERT INTO accounts(id,provider,name,base_url,auth_type,secret_ref,status,data_json) VALUES('a','github','Existing','https://api.github.com','pat','fixture','healthy',?1)", [account.to_string()]).unwrap();
    let project = json!({"id":"p","accountId":"a","externalId":"42","fullName":"owner/existing","enabled":true});
    connection.execute("INSERT INTO projects(id,account_id,external_id,full_name,enabled,data_json) VALUES('p','a','42','owner/existing',1,?1)", [project.to_string()]).unwrap();
    drop(connection);
    let db = db::Db::open(&path).unwrap();
    assert_eq!(db.need("projects", "p").unwrap()["enabled"], true);
    db.put("project_pages", &json!({"id":"page","accountId":"a","query":"","page":1})).unwrap();
    drop(db);
    let db = db::Db::open(&path).unwrap();
    assert_eq!(db.need("accounts", "a").unwrap()["name"], "Existing");
    db.delete("accounts", "a").unwrap();
    assert!(db.all("project_pages").unwrap().is_empty());
}
