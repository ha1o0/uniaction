use super::{models::*,Core};
use axum::{http::{HeaderMap,StatusCode},response::{Response,IntoResponse},Json};
use serde_json::{json,Value};
use std::sync::Arc;
use base64::Engine;
const VERSIONS:[&str;3]=["2026-07-28","2025-11-25","2025-06-18"];
fn rpc_error(id:&Value,code:i64,message:&str)->Value{json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})}
fn schema(properties:Value,required:&[&str])->Value{json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})}
fn tools()->Value{
    let string=json!({"type":"string"});let limit=json!({"type":"integer","minimum":1,"maximum":100});
    let definitions=vec![
        ("list_accounts","List connected accounts and health",schema(json!({}),&[]),true),
        ("list_projects","List monitored repositories and jobs",schema(json!({"accountId":string}),&[]),true),
        ("list_builds","List cached builds across accounts",schema(json!({"accountId":string,"projectId":string,"status":string,"limit":limit}),&[]),true),
        ("get_build_logs","Read redacted, bounded logs. Set errorsOnly for a failure summary.",schema(json!({"runId":string,"after":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1,"maximum":500},"errorsOnly":{"type":"boolean"}}),&["runId"]),true),
        ("list_artifacts","List artifacts and SHA-256",schema(json!({"runId":string,"projectId":string,"limit":limit}),&[]),true),
        ("get_operation","Poll a desktop approval and operation result",schema(json!({"id":string}),&["id"]),true),
        ("trigger_build","Request a workflow dispatch. Requires desktop approval.",schema(json!({"projectId":string,"workflowId":string,"branch":string,"requestKey":string}),&["projectId","workflowId","branch","requestKey"]),false),
        ("run_local_build","Request execution of an existing local task",schema(json!({"taskId":string,"requestKey":string}),&["taskId","requestKey"]),false),
        ("rerun_build","Request rerunning a remote build",schema(json!({"runId":string,"requestKey":string}),&["runId","requestKey"]),false),
        ("cancel_build","Request cancellation of a build",schema(json!({"runId":string,"requestKey":string}),&["runId","requestKey"]),false),
        ("deploy_artifact","Request deployment to an existing target",schema(json!({"artifactId":string,"targetId":string,"requestKey":string}),&["artifactId","targetId","requestKey"]),false),
        ("publish_artifact","Request uploading an artifact to a GitHub Release",schema(json!({"artifactId":string,"accountId":string,"projectId":string,"tag":string,"name":string,"body":string,"draft":{"type":"boolean"},"requestKey":string}),&["artifactId","accountId","projectId","tag","draft","requestKey"]),false),
    ];
    json!(definitions.into_iter().map(|(name,description,input_schema,read)|json!({"name":name,"description":description,"inputSchema":input_schema,"annotations":{"readOnlyHint":read,"destructiveHint":!read,"idempotentHint":read,"openWorldHint":true}})).collect::<Vec<_>>())
}
impl Core {
    pub async fn mcp_http(self:&Arc<Self>,headers:HeaderMap,input:Value)->Response{
        let rid=&input["id"];let method=text(&input,"method");
        if input["jsonrpc"]!="2.0" || method.is_empty() || input.is_array(){return (StatusCode::BAD_REQUEST,Json(rpc_error(rid,-32600,"Invalid Request"))).into_response();}
        let version=headers.get("mcp-protocol-version").and_then(|v|v.to_str().ok()).unwrap_or("2025-06-18");
        let meta=&input["params"]["_meta"];let modern=version=="2026-07-28" || meta.get("io.modelcontextprotocol/protocolVersion").is_some();
        if !VERSIONS.contains(&version){let mut e=rpc_error(rid,-32022,"Unsupported protocol version");e["error"]["data"]=json!({"supported":VERSIONS,"requested":version});return (StatusCode::BAD_REQUEST,Json(e)).into_response();}
        if modern {
            let hmethod=headers.get("mcp-method").and_then(|v|v.to_str().ok()).unwrap_or("");
            let name=if method=="resources/read"{text(&input["params"],"uri")}else{text(&input["params"],"name")};
            let hname=headers.get("mcp-name").and_then(|v|v.to_str().ok()).unwrap_or("");
            let decoded=if hname.starts_with("=?base64?") && hname.ends_with("?="){base64::engine::general_purpose::STANDARD.decode(&hname[9..hname.len()-2]).ok().and_then(|v|String::from_utf8(v).ok()).unwrap_or_default()}else{hname.into()};
            if version!=meta["io.modelcontextprotocol/protocolVersion"] || hmethod!=method || ["tools/call","resources/read"].contains(&method) && decoded!=name {
                return (StatusCode::BAD_REQUEST,Json(rpc_error(rid,-32020,"Header mismatch or missing required metadata"))).into_response();
            }
        }
        if rid.is_null(){return StatusCode::ACCEPTED.into_response();}
        let result:Result<Value>=match method {
            "server/discover"=>Ok(json!({"protocolVersions":VERSIONS,"serverInfo":{"name":"uniaction","version":"0.4.0"},"capabilities":{"tools":{},"resources":{}},"instructions":"Read cached build data. Mutations create a desktop approval; poll get_operation using its id."})),
            "initialize" if !modern=>Ok(json!({"protocolVersion":if VERSIONS.contains(&text(&input["params"],"protocolVersion")){text(&input["params"],"protocolVersion")}else{"2025-11-25"},"capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":false,"listChanged":false}},"serverInfo":{"name":"uniaction","version":"0.4.0"},"instructions":"Writes require explicit approval in the desktop app."})),
            "ping" if !modern=>Ok(json!({})),
            "tools/list"=>Ok(json!({"tools":tools()})),
            "resources/list"=>Ok(json!({"resources":[{"uri":"uniaction://workspace/summary","name":"Workspace summary","mimeType":"application/json","description":"Cached account, project and build health counts"}]})),
            "resources/templates/list"=>Ok(json!({"resourceTemplates":[]})),
            "resources/read"=>if text(&input["params"],"uri")=="uniaction://workspace/summary"{self.snapshot().map(|s|json!({"contents":[{"uri":"uniaction://workspace/summary","mimeType":"application/json","text":json!({"accounts":s["accounts"],"projects":s["projects"],"buildCount":s["runs"].as_array().map_or(0,Vec::len),"artifactCount":s["artifacts"].as_array().map_or(0,Vec::len)}).to_string()}]}))}else{Err("Resource not found".into())},
            "tools/call"=>{let result=self.mcp_tool(text(&input["params"],"name"),input["params"]["arguments"].clone()).await;Ok(match result {Ok(value)=>json!({"content":[{"type":"text","text":value.to_string()}],"isError":false}),Err(error)=>json!({"content":[{"type":"text","text":self.secrets.redact(&error)}],"isError":true})})},
            _=>return (if modern{StatusCode::NOT_FOUND}else{StatusCode::OK},Json(rpc_error(rid,-32601,"Method not found"))).into_response(),
        };
        match result {
            Ok(mut result)=>{if modern{result["resultType"]=json!("complete");result["_meta"]=json!({"io.modelcontextprotocol/serverInfo":{"name":"uniaction","version":"0.4.0"}});if ["server/discover","tools/list","resources/list","resources/read","resources/templates/list"].contains(&method){result["ttlMs"]=json!(0);result["cacheScope"]=json!("private");}}Json(json!({"jsonrpc":"2.0","id":rid,"result":result})).into_response()},
            Err(e)=>Json(rpc_error(rid,-32602,&self.secrets.redact(&e))).into_response(),
        }
    }
    async fn mcp_tool(self:&Arc<Self>,name:&str,args:Value)->Result<Value>{
        let definitions=tools();let definition=definitions.as_array().and_then(|v|v.iter().find(|t|text(t,"name")==name)).ok_or("Unknown tool")?;
        let schema=&definition["inputSchema"];
        check(args.is_object() || args.is_null(),"Tool arguments must be an object")?;
        for key in schema["required"].as_array().unwrap_or(&vec![]){check(args.get(key.as_str().unwrap_or("")).is_some(),"Missing required tool argument")?;}
        if let Some(args)=args.as_object(){for (key,value) in args {
            let property=schema["properties"].get(key).ok_or("Unknown tool argument")?;
            check(match text(property,"type") {"string"=>value.is_string(),"boolean"=>value.is_boolean(),"integer"=>value.as_i64().is_some(),_=>false},"Invalid tool argument type")?;
            if let Some(number)=value.as_i64(){
                check(property["minimum"].as_i64().is_none_or(|min|number>=min) && property["maximum"].as_i64().is_none_or(|max|number<=max),"Tool argument is out of range")?;
            }
        }}
        let limit=args["limit"].as_u64().unwrap_or(50).clamp(1,100) as usize;
        let result=match name {
            "list_accounts"=>{let mut accounts=self.db.all("accounts")?;for a in &mut accounts{a.as_object_mut().unwrap().remove("secretRef");}json!(accounts)},
            "list_projects"=>json!(self.db.all("projects")?.into_iter().filter(|p|text(&args,"accountId").is_empty() || p["accountId"]==args["accountId"]).collect::<Vec<_>>()),
            "list_builds"=>json!(self.db.all("build_runs")?.into_iter().filter(|r|["accountId","projectId","status"].iter().all(|k|text(&args,k).is_empty() || r[*k]==args[*k])).take(limit).collect::<Vec<_>>()),
            "list_artifacts"=>json!(self.db.all("artifacts")?.into_iter().filter(|r|["runId","projectId"].iter().all(|k|text(&args,k).is_empty() || r[*k]==args[*k])).take(limit).collect::<Vec<_>>()),
            "get_build_logs"=>{let logs=self.db.logs(required(&args,"runId")?,args["after"].as_i64().unwrap_or(0),args["limit"].as_i64().unwrap_or(200).clamp(1,500))?;let mut lines=vec![];for mut l in logs.as_array().cloned().unwrap_or_default(){if args["errorsOnly"]==true && !regex::Regex::new("(?i)error|fatal|fail|exception|错误|失败").unwrap().is_match(text(&l,"text")){continue;}l["text"]=json!(text(&l,"text").chars().take(2000).collect::<String>());lines.push(l);}json!({"lines":lines,"nextCursor":logs.as_array().and_then(|l|l.last()).map(|l|l["seq"].clone()),"truncated":true})},
            "get_operation"=>{let mut a=self.db.need("approvals",required(&args,"id")?)?;a.as_object_mut().unwrap().remove("args");a.as_object_mut().unwrap().remove("bindings");a},
            _=>return self.request_approval(name,args).await,
        };
        Ok(result)
    }
    async fn request_approval(&self,name:&str,args:Value)->Result<Value>{
        let _guard=self.approval_lock.lock().await;
        let prefs=self.db.need("preferences","default")?;check(prefs["mcpAllowWrites"]==true,"MCP 写操作已关闭，请在桌面设置中启用")?;
        let request_key=required(&args,"requestKey")?;check(request_key.len()<=128,"requestKey 过长")?;
        let mut bindings=vec![];let mut bind=|table:&str,id:&str|->Result<Value>{let v=self.db.need(table,id)?;bindings.push(json!({"table":table,"id":id,"value":v}));Ok(v)};
        let (operation,mut operation_args,summary)=match name {
            "run_local_build"=>{let t=bind("local_tasks",required(&args,"taskId")?)?;("start_local_task",json!({"id":t["id"]}),format!("运行本地构建：{}\n目录：{}\n命令：{}",text(&t,"name"),text(&t,"cwd"),text(&t,"command")))},
            "trigger_build"=>{let p=bind("projects",required(&args,"projectId")?)?;("trigger",json!({"projectId":p["id"],"workflowId":required(&args,"workflowId")?,"branch":required(&args,"branch")?}),format!("触发远程构建：{}\n工作流：{}\n分支：{}",text(&p,"fullName"),text(&args,"workflowId"),text(&args,"branch")))},
            "rerun_build"|"cancel_build"=>{let r=bind("build_runs",required(&args,"runId")?)?;("run_action",json!({"runId":r["id"],"action":if name=="rerun_build"{"rerun"}else{"cancel"}}),format!("{}：{}\n项目：{}\n分支：{}",name,text(&r,"title"),text(&r,"projectName"),text(&r,"branch")))},
            "deploy_artifact"=>{let a=bind("artifacts",required(&args,"artifactId")?)?;let t=bind("deploy_targets",required(&args,"targetId")?)?;("deploy",json!({"artifactId":a["id"],"targetId":t["id"]}),format!("部署产物：{}\nSHA-256：{}\n目标：{} ({})\n配置：{}",text(&a,"name"),text(&a,"sha256"),text(&t,"name"),text(&t,"env"),t["config"]))},
            "publish_artifact"=>{let a=bind("artifacts",required(&args,"artifactId")?)?;let p=bind("projects",required(&args,"projectId")?)?;("publish_release",json!({"input":{"artifactIds":[a["id"]],"accountId":required(&args,"accountId")?,"projectId":p["id"],"tag":required(&args,"tag")?,"name":text(&args,"name"),"body":text(&args,"body"),"draft":args["draft"]==true,"prerelease":false,"confirmed":true}}),format!("发布 Release：{}\n仓库：{}\n标签：{}\n草稿：{}\n允许覆盖已有版本和同名附件",text(&a,"name"),text(&p,"fullName"),text(&args,"tag"),args["draft"]))},
            _=>return Err("Unknown tool".into()),
        };
        operation_args["confirmed"]=json!(true);
        let approvals=self.db.all("approvals")?;
        if let Some(existing)=self.db.approval_by_key(request_key)?{check(existing["operation"]==operation && existing["args"]==operation_args,"requestKey 已用于另一个操作")?;return Ok(json!({"approvalId":existing["id"],"status":existing["status"]}));}
        check(approvals.iter().filter(|a|a["status"]=="pending").count()<50,"待审批请求过多，请先处理已有请求")?;
        let approval=json!({"id":id(),"operation":operation,"args":operation_args,"bindings":bindings,"summary":self.secrets.redact(&summary),"status":"pending","requestKey":request_key,"createdAt":now()});
        self.db.put("approvals",&approval)?;self.event("approval","warning","AI 操作等待授权",&summary,None)?;
        Ok(json!({"approvalId":approval["id"],"status":"pending","message":"请在桌面活动记录中批准，使用 get_operation 查询结果。"}))
    }
    pub async fn resolve_approval(self:&Arc<Self>,approval_id:&str,approve:bool)->Result<Value>{
        let _guard=self.approval_lock.lock().await;let mut a=self.db.need("approvals",approval_id)?;check(a["status"]=="pending","此请求已被处理")?;
        if !approve {a["status"]=json!("rejected");self.db.put("approvals",&a)?;self.event("approval","info","已拒绝 AI 操作",text(&a,"summary"),None)?;return Ok(a);}
        check(chrono::DateTime::parse_from_rfc3339(required(&a,"createdAt")?).map(|d|(chrono::Utc::now()-d.with_timezone(&chrono::Utc)).num_minutes()<30).unwrap_or(false),"此请求已超过 30 分钟，请重新发起")?;
        check(self.db.need("preferences","default")?["mcpAllowWrites"]==true,"MCP 写操作已关闭")?;
        for binding in a["bindings"].as_array().unwrap_or(&vec![]){check(self.db.need(text(binding,"table"),text(binding,"id"))?==binding["value"],"操作配置已变化，请拒绝此请求并重新发起")?;}
        a["status"]=json!("approved");self.db.put("approvals",&a)?;self.event("approval","info","已授权 AI 操作",text(&a,"summary"),None)?;
        let result=Box::pin(self.dispatch(text(&a,"operation"),a["args"].clone())).await;
        a["status"]=json!(if result.is_ok(){"completed"}else{"failed"});a["result"]=json!(self.secrets.redact(&result.as_ref().map(|v|v.to_string()).unwrap_or_else(|e|e.clone())));self.db.put("approvals",&a)?;
        self.event("approval",if result.is_ok(){"success"}else{"error"},"AI 操作已处理",text(&a,"result"),None)?;
        a.as_object_mut().unwrap().remove("args");a.as_object_mut().unwrap().remove("bindings");Ok(a)
    }
}
