use super::*;
use axum::{extract::{Request,State}, http::StatusCode, response::{IntoResponse,Response}, routing::any, Router};
use std::sync::atomic::{AtomicUsize,Ordering};

#[derive(Clone,Default)]
struct Fixture {
    requests: Arc<Mutex<Vec<String>>>,
    revision: Arc<AtomicUsize>,
}

async fn handler(State(state):State<Fixture>,request:Request)->Response {
    let uri=request.uri().to_string();
    state.requests.lock().unwrap().push(uri.clone());
    let path=request.uri().path();
    let params:HashMap<String,String>=url::form_urlencoded::parse(request.uri().query().unwrap_or("").as_bytes()).into_owned().collect();
    if path=="/api/v3/user" {return axum::Json(json!({"id":1,"login":"fixture"})).into_response();}
    let query=params.get("q").or_else(||params.get("search")).map(String::as_str).unwrap_or("");
    if query.starts_with("limited") {return (StatusCode::TOO_MANY_REQUESTS,[("retry-after","120")],axum::Json(json!({"message":"Rate limit"}))).into_response();}
    if query.starts_with("secondary") {return (StatusCode::FORBIDDEN,axum::Json(json!({"message":"Secondary rate limit"}))).into_response();}
    let version=state.revision.load(Ordering::SeqCst);
    let etag=format!("\"projects-{version}\"");
    if request.headers().get("if-none-match").and_then(|v|v.to_str().ok())==Some(&etag) {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    let second=params.get("page").is_some_and(|v|v=="2") || params.contains_key("id_after");
    let next=if path=="/api/v4/projects" {"/api/v4/projects?membership=true&pagination=keyset&order_by=id&sort=asc&per_page=100&id_after=42"}else if path=="/api/v3/search/repositories"{"/api/v3/search/repositories?q=alpha%20org%3Aacme&per_page=100&page=2"}else{"/api/v3/user/repos?per_page=100&page=2"};
    let name=if second{"team/second"}else if version>0{"team/renamed"}else{"team/first"};
    let item=json!({"id":if second{43}else{42},"full_name":name,"path_with_namespace":name,"default_branch":"main"});
    let data=if path=="/api/v3/search/repositories" {json!({"total_count":1200,"incomplete_results":true,"items":[item]})} else {json!([item])};
    let mut response=axum::Json(data).into_response();
    response.headers_mut().insert("etag",etag.parse().unwrap());
    if query.starts_with("budget") {
        response.headers_mut().insert("x-ratelimit-remaining","0".parse().unwrap());
        response.headers_mut().insert("x-ratelimit-reset",(chrono::Utc::now().timestamp()+120).to_string().parse().unwrap());
    }
    if !second {
        let link=if query.starts_with("untrusted") {"<https://untrusted.example/api/v3/search/repositories?page=2>; rel=\"next\"".to_string()}else{format!("<{next}>; rel=\"next\"")};
        response.headers_mut().insert("link",link.parse().unwrap());
    }
    response
}

async fn fixture()->(Fixture,String,tokio::task::JoinHandle<()>) {
    let state=Fixture::default();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base=format!("http://{}",listener.local_addr().unwrap());
    let router=Router::new().fallback(any(handler)).with_state(state.clone());
    let task=tokio::spawn(async move{axum::serve(listener,router).await.unwrap();});
    (state,base,task)
}

fn core_at(path:&std::path::Path,base:&str)->Arc<Core> {
    let mut core=Core::open(path.to_path_buf()).unwrap();
    Arc::get_mut(&mut core).unwrap().secrets=secrets::Secrets::memory();
    for (id,provider) in [("a","github"),("b","gitlab")] {
        core.secrets.set(id,"fixture-only").unwrap();
        core.db.put("accounts",&json!({"id":id,"provider":provider,"name":id,"username":"fixture","authType":"pat","secretRef":id,"status":"healthy","baseUrl":if provider=="github"{format!("{base}/api/v3")}else{base.to_string()}})).unwrap();
    }
    core
}

#[tokio::test]
async fn project_pages_are_manual_persistent_and_keep_monitoring_on_refresh(){
    let (fixture,base,server)=fixture().await;
    let dir=tempfile::tempdir().unwrap();
    let core=core_at(dir.path(),&base);
    let first=core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert_eq!(first["hasNext"],true);assert_eq!(first["items"].as_array().unwrap().len(),1);
    assert_eq!(fixture.requests.lock().unwrap().len(),1,"Opening the picker must fetch only one page");
    let mut project=first["items"][0].clone();project["enabled"]=json!(true);core.db.put("projects",&project).unwrap();
    core.db.put("build_runs",&json!({"id":"existing","accountId":"a","projectId":"a:42","sourceType":"remote","status":"success","startedAt":now()})).unwrap();
    let args=json!({"accountId":"a","page":2});
    let pages=futures_util::future::join_all((0..8).map(|_|core.project_page(&args))).await;
    assert!(pages.iter().all(|v|v.as_ref().unwrap()["page"]==2));
    assert_eq!(fixture.requests.lock().unwrap().len(),2,"Repeated requests must share the saved page");
    drop(core);
    let core=core_at(dir.path(),&base);
    let cached=core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert_eq!(cached["fromCache"],true);assert_eq!(cached["items"][0]["enabled"],true);
    assert_eq!(fixture.requests.lock().unwrap().len(),2,"Restarting must preserve the page cache");
    let unchanged=core.project_page(&json!({"accountId":"a","refresh":true})).await.unwrap();
    assert_eq!(unchanged["items"][0]["enabled"],true);
    assert_eq!(core.db.all("project_pages").unwrap().len(),2,"304 must retain later pages");
    fixture.revision.store(1,Ordering::SeqCst);
    let updated=core.project_page(&json!({"accountId":"a","refresh":true})).await.unwrap();
    assert_eq!(updated["items"][0]["fullName"],"team/renamed");assert_eq!(updated["items"][0]["enabled"],true);
    assert_eq!(core.db.all("project_pages").unwrap().len(),1,"Changed page boundaries invalidate later page caches");
    assert!(core.db.get("build_runs","existing").unwrap().is_some());
    core.save_account(&json!({"id":"a","provider":"github","name":"Updated","baseUrl":format!("{base}/api/v3"),"token":"fixture-replacement"})).await.unwrap();
    assert!(core.db.all("project_pages").unwrap().is_empty(),"Account edits must invalidate cached responses");
    assert_eq!(core.db.need("projects","a:42").unwrap()["enabled"],true);
    server.abort();
}

#[tokio::test]
async fn project_search_uses_provider_endpoints_and_safe_pagination(){
    let (fixture,base,server)=fixture().await;let dir=tempfile::tempdir().unwrap();let core=core_at(dir.path(),&base);
    let github=core.project_page(&json!({"accountId":"a","query":"alpha org:acme"})).await.unwrap();
    assert_eq!(github["hasNext"],true);assert!(text(&github,"notice").contains("1000"));assert!(text(&github,"notice").contains("不完整"));
    let gitlab=core.project_page(&json!({"accountId":"b","query":"alpha & private=true"})).await.unwrap();assert_eq!(gitlab["hasNext"],true);
    core.project_page(&json!({"accountId":"b","query":"alpha & private=true","page":2})).await.unwrap();
    let requests=fixture.requests.lock().unwrap().clone();
    assert!(requests[0].starts_with("/api/v3/search/repositories?"));
    let query:HashMap<_,_>=url::form_urlencoded::parse(requests[0].split('?').nth(1).unwrap().as_bytes()).into_owned().collect();
    assert_eq!(query.get("q").unwrap(),"alpha org:acme fork:true");
    let query:HashMap<_,_>=url::form_urlencoded::parse(requests[1].split('?').nth(1).unwrap().as_bytes()).into_owned().collect();
    assert_eq!(query.get("membership").unwrap(),"true");assert_eq!(query.get("search").unwrap(),"alpha & private=true");assert!(!query.contains_key("private"));
    assert!(requests[2].contains("id_after=42"),"GitLab must follow keyset pagination links");
    assert!(core.project_page(&json!({"accountId":"a","query":"alpha","page":11})).await.unwrap_err().contains("1000"));
    assert_eq!(fixture.requests.lock().unwrap().len(),3);
    assert!(core.project_page(&json!({"accountId":"a","query":"untrusted"})).await.unwrap_err().contains("不可信"));
    assert_eq!(fixture.requests.lock().unwrap().len(),4,"Untrusted next links must never receive a request");
    server.abort();
}

#[tokio::test]
async fn provider_cooldown_stops_remote_requests_but_keeps_cached_pages_available(){
    let (fixture,base,server)=fixture().await;let dir=tempfile::tempdir().unwrap();let core=core_at(dir.path(),&base);
    core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert!(core.project_page(&json!({"accountId":"a","query":"limited"})).await.unwrap_err().contains("限流"));
    assert!(core.project_page(&json!({"accountId":"a","query":"another"})).await.unwrap_err().contains("限流"));
    assert_eq!(fixture.requests.lock().unwrap().len(),2,"Requests during Retry-After must not reach the provider");
    assert_eq!(core.project_page(&json!({"accountId":"a"})).await.unwrap()["fromCache"],true);
    core.project_page(&json!({"accountId":"b"})).await.unwrap();
    assert!(core.project_page(&json!({"accountId":"b","query":"secondary"})).await.unwrap_err().contains("60"));
    assert!(core.project_page(&json!({"accountId":"b","query":"again"})).await.unwrap_err().contains("限流"));
    assert_eq!(fixture.requests.lock().unwrap().len(),4);
    server.abort();
}

#[test]
fn project_cache_migration_preserves_existing_data_and_deletes_with_account(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("old.sqlite3");
    let connection=rusqlite::Connection::open(&path).unwrap();connection.execute_batch(include_str!("../../migrations/001_initial.sql")).unwrap();
    let account=json!({"id":"a","provider":"github","name":"Existing","baseUrl":"https://api.github.com","authType":"pat","secretRef":"fixture","status":"healthy"});
    connection.execute("INSERT INTO accounts(id,provider,name,base_url,auth_type,secret_ref,status,data_json) VALUES('a','github','Existing','https://api.github.com','pat','fixture','healthy',?1)",[account.to_string()]).unwrap();
    let project=json!({"id":"p","accountId":"a","externalId":"42","fullName":"owner/existing","enabled":true});
    connection.execute("INSERT INTO projects(id,account_id,external_id,full_name,enabled,data_json) VALUES('p','a','42','owner/existing',1,?1)",[project.to_string()]).unwrap();drop(connection);
    let db=db::Db::open(&path).unwrap();
    assert_eq!(db.need("projects","p").unwrap()["enabled"],true);
    db.put("project_pages",&json!({"id":"page","accountId":"a","query":"","page":1})).unwrap();
    drop(db);let db=db::Db::open(&path).unwrap();assert_eq!(db.need("accounts","a").unwrap()["name"],"Existing");
    db.delete("accounts","a").unwrap();assert!(db.all("project_pages").unwrap().is_empty());
}

#[tokio::test]
async fn exhausted_search_quota_respects_reset_without_blocking_regular_repository_pages(){
    let (fixture,base,server)=fixture().await;let dir=tempfile::tempdir().unwrap();let core=core_at(dir.path(),&base);
    core.project_page(&json!({"accountId":"a","query":"budget"})).await.unwrap();
    assert!(core.project_page(&json!({"accountId":"a","query":"another"})).await.unwrap_err().contains("限流"));
    assert_eq!(fixture.requests.lock().unwrap().len(),1);
    core.project_page(&json!({"accountId":"a"})).await.unwrap();
    assert_eq!(fixture.requests.lock().unwrap().len(),2,"GitHub core and search have independent quotas");
    server.abort();
}
