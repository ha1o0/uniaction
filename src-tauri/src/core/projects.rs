use super::{models::*, Core};
use reqwest::{header::HeaderMap, Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;

const PAGE_SIZE: usize = 100;

#[derive(Serialize, Deserialize)]
struct Folder {
    path: String,
    prefix: String,
    depth: u8,
    offset: u64,
}

fn encode(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>().replace('+', "%20")
}

// Use pagination links only on the same authenticated endpoint. Never forward credentials to a link's host.
fn next_path(core: &Core, account: &Value, path: &str, headers: &HeaderMap) -> Result<Option<String>> {
    let Some(link) = headers.get("link").and_then(|v|v.to_str().ok()) else { return Ok(None); };
    let pattern = regex::Regex::new(r#"<([^>]+)>\s*;\s*rel="([^"]+)""#).unwrap();
    for captures in pattern.captures_iter(link) {
        if !captures[2].split_whitespace().any(|rel|rel == "next") { continue; }
        let current = url::Url::parse(&core.provider_url(account,path)).map_err(|_|"实例地址无效")?;
        let next = current.join(&captures[1]).map_err(|_|"分页链接格式错误")?;
        check(next.origin()==current.origin() && next.path()==current.path() && next.username().is_empty() && next.password().is_none() && next.fragment().is_none(),"拒绝不可信的仓库分页链接")?;
        let mut result = path.split('?').next().unwrap_or("").to_string();
        if let Some(query)=next.query() {result.push('?');result.push_str(query);}
        check(result!=path,"仓库分页链接未前进")?;
        return Ok(Some(result));
    }
    Ok(None)
}

fn request_path(provider: &str, query: &str, page: u64) -> String {
    let mut params=url::form_urlencoded::Serializer::new(String::new());
    params.append_pair("per_page",&PAGE_SIZE.to_string());
    if provider=="github" {
        params.append_pair("page",&page.to_string());
        if query.is_empty() {
            params.append_pair("sort","full_name").append_pair("direction","asc").append_pair("affiliation","owner,collaborator,organization_member");
            format!("user/repos?{}",params.finish())
        } else {
            let query=if query.contains("fork:"){query.to_string()}else{format!("{query} fork:true")};
            params.append_pair("q",&query);
            format!("search/repositories?{}",params.finish())
        }
    } else {
        params.append_pair("membership","true").append_pair("pagination","keyset").append_pair("order_by","id").append_pair("sort","asc");
        if !query.is_empty() {params.append_pair("search",query).append_pair("search_namespaces","true");}
        format!("projects?{}",params.finish())
    }
}

impl Core {
    fn project_page_result(&self, page: &Value, from_cache: bool) -> Result<Value> {
        let mut items=vec![];
        for id in page["projectIds"].as_array().ok_or("仓库缓存格式错误")? {
            if let Some(project)=self.db.get("projects",id.as_str().ok_or("仓库缓存 ID 错误")?)? {items.push(project);}
        }
        Ok(json!({"items":items,"page":page["page"],"pageSize":PAGE_SIZE,"query":page["query"],"hasNext":page["hasNext"],"total":page["total"],"fetchedAt":page["fetchedAt"],"fromCache":from_cache,"notice":page["notice"]}))
    }

    fn cache_remote_project(&self, account: &Value, item: &Value) -> Result<Value> {
        let external=item["id"].as_str().map(str::to_string).or_else(||item["id"].as_u64().map(|n|n.to_string())).ok_or("仓库缺少有效 ID")?;
        let name=item["full_name"].as_str().or(item["path_with_namespace"].as_str()).filter(|s|!s.is_empty()).ok_or("仓库缺少名称")?;
        self.db.cache_project(json!({"id":format!("{}:{external}",text(account,"id")),"accountId":account["id"],"externalId":external,"fullName":name,"defaultBranch":item["default_branch"].as_str().unwrap_or("main"),"enabled":false,"groupTag":"","webUrl":item["html_url"].as_str().or(item["web_url"].as_str()).unwrap_or("")}))
    }

    pub async fn project_page(&self, args: &Value) -> Result<Value> {
        let _guard=self.project_loading.lock().await;
        let account_id=required(args,"accountId")?;
        let account=self.db.need("accounts",account_id)?;
        let provider=required(&account,"provider")?;
        let query=match args.get("query") {Some(q)=>q.as_str().ok_or("搜索词须为文本")?.trim(),None=>""};
        check(query.chars().count()<=256,"搜索词不能超过 256 个字符")?;
        let page=match args.get("page") {Some(page)=>page.as_u64().ok_or("页码须为正整数")?,None=>1};
        check((1..=100_000).contains(&page),"页码超出范围")?;
        check(provider!="github" || query.is_empty() || page<=10,"GitHub 搜索最多返回 1000 项，请缩小搜索范围")?;
        check(provider!="jenkins" || query.is_empty(),"Jenkins 未提供通用仓库搜索接口，请手动浏览目录")?;
        let refresh=match args.get("refresh") {Some(v)=>v.as_bool().ok_or("刷新标记须为布尔值")?,None=>false};
        let key=json!([account_id,query,page]).to_string();
        let cached=self.db.get("project_pages",&key)?;
        if !refresh {if let Some(cached)=&cached {return self.project_page_result(cached,true);}}
        let previous=if page>1 {Some(self.db.need("project_pages",&json!([account_id,query,page-1]).to_string()).map_err(|_|"请先加载上一页")?)} else {None};
        if let Some(previous)=&previous {check(previous["hasNext"]==true,"已经是最后一页")?;}
        let mut record=json!({"id":key,"accountId":account_id,"query":query,"page":page,"fetchedAt":now(),"projectIds":[],"hasNext":false,"total":null,"notice":null});
        let mut projects=vec![];
        if provider=="jenkins" {
            let mut folders:VecDeque<Folder>=if let Some(previous)=&previous {serde_json::from_value(previous["pending"].clone()).map_err(|_|"Jenkins 目录缓存错误")?} else {VecDeque::from([Folder{path:String::new(),prefix:String::new(),depth:0,offset:0}])};
            let folder=folders.pop_front().ok_or("已经没有待浏览的目录")?;
            check(folder.depth<20,"Jenkins 目录超过深度限制")?;
            let path=format!("{}api/json?tree=jobs[name,_class,color,buildable]{{{},{}}}",folder.path,folder.offset,folder.offset+PAGE_SIZE as u64);
            let data=self.api(&account,Method::GET,&path,None).await?.json::<Value>().await.map_err(|_|"Jenkins 目录格式错误")?;
            let items=data["jobs"].as_array().ok_or("Jenkins 目录缺少 jobs 列表")?;
            check(items.len()<=PAGE_SIZE,"Jenkins 返回的目录数量超过单页限制")?;
            for item in items {
                let name=required(item,"name")?;
                let full=if folder.prefix.is_empty(){name.to_string()}else{format!("{}/{name}",folder.prefix)};
                let child_path=format!("{}job/{}/",folder.path,encode(name));
                let class=text(item,"_class");
                if class.contains("Folder") || class.contains("MultiBranch") || class.contains("OrganizationFolder") {
                    folders.push_back(Folder{path:child_path,prefix:full,depth:folder.depth+1,offset:0});
                } else {
                    projects.push(self.db.cache_project(json!({"id":format!("{account_id}:{full}"),"accountId":account_id,"externalId":full,"fullName":full,"defaultBranch":"main","enabled":false,"groupTag":"","webUrl":self.provider_url(&account,&child_path)}))?);
                }
            }
            if items.len()==PAGE_SIZE {folders.push_front(Folder{offset:folder.offset+PAGE_SIZE as u64,..folder});}
            record["hasNext"]=json!(!folders.is_empty());record["pending"]=json!(folders);
            record["notice"]=json!("Jenkins 每次读取一个目录的至多 100 项，点击下一页继续浏览。搜索取决于实例插件，本工作台未自动遍历目录。");
        } else {
            check(["github","gitlab"].contains(&provider),"不支持的平台")?;
            let path=if let Some(previous)=&previous {required(previous,"nextPath")?.to_string()} else {request_path(provider,query,page)};
            let response=self.api_with_etag(&account,Method::GET,&path,None,cached.as_ref().and_then(|v|v["etag"].as_str())).await?;
            if response.status()==StatusCode::NOT_MODIFIED {
                let mut cached=cached.ok_or("上游返回 304，但本地没有对应页面")?;
                cached["fetchedAt"]=json!(now());self.db.put("project_pages",&cached)?;
                return self.project_page_result(&cached,true);
            }
            check(response.status().is_success(),"仓库接口返回重定向，请检查实例地址")?;
            let headers=response.headers().clone();
            let mut next=next_path(self,&account,&path,&headers)?;
            let data:Value=response.json().await.map_err(|_|"仓库接口返回非预期 JSON")?;
            let search=provider=="github" && !query.is_empty();
            let items=if search{data["items"].as_array()}else{data.as_array()}.ok_or("仓库列表格式错误")?;
            check(items.len()<=PAGE_SIZE,"上游返回的仓库数量超过单页限制")?;
            for item in items {projects.push(self.cache_remote_project(&account,item)?);}
            if next.is_none() && !headers.contains_key("link") {
                if provider=="gitlab" && headers.contains_key("x-next-page") {
                    if let Some(number)=headers.get("x-next-page").and_then(|v|v.to_str().ok()).and_then(|v|v.parse::<u64>().ok()) {if number>page {
                        next=Some(format!("projects?membership=true&per_page={PAGE_SIZE}&page={number}&order_by=id&sort=asc{}",if query.is_empty(){String::new()}else{format!("&search={}&search_namespaces=true",encode(query))}));
                    }}
                } else if items.len()==PAGE_SIZE {
                    if provider=="github" {next=Some(request_path(provider,query,page+1));}
                    else if let Some(id)=items.last().and_then(|v|v["id"].as_u64()) {next=Some(format!("{}&id_after={id}",request_path(provider,query,1)));}
                }
            }
            if search {
                let count=data["total_count"].as_u64().unwrap_or(0);record["total"]=json!(count);
                if page*PAGE_SIZE as u64>=count.min(1000) {next=None;}
                let mut notice="GitHub 搜索包含可访问的公开仓库，可使用 org:组织名 或 user:用户名 限定范围。".to_string();
                if count>1000 {notice.push_str(" 搜索结果超过 1000 项，请缩小范围以查看其余仓库。");}
                if data["incomplete_results"]==true {notice.push_str(" 上游返回了不完整搜索结果，请缩小范围或稍后手动刷新。");}
                record["notice"]=json!(notice);
            }
            record["etag"]=headers.get("etag").and_then(|v|v.to_str().ok()).map_or(Value::Null,|v|json!(v));
            record["hasNext"]=json!(next.is_some());record["nextPath"]=json!(next);
        }
        record["projectIds"]=json!(projects.iter().map(|p|p["id"].clone()).collect::<Vec<_>>());
        // Refreshing a page can change later page boundaries, while monitored project records remain intact.
        if refresh {self.db.discard_project_pages_after(account_id,query,page)?;}
        self.db.put("project_pages",&record)?;
        self.project_page_result(&record,false)
    }
}
