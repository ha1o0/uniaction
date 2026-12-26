use super::models::*;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{path::Path, sync::Mutex};

pub struct Db { connection: Mutex<Connection> }
impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let mut c = Connection::open(path).map_err(|e| e.to_string())?;
        c.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;").map_err(|e| e.to_string())?;
        let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0)).map_err(|e| e.to_string())?;
        check(version <= 3, "数据库版本高于当前程序，请使用更新版本")?;
        if version < 3 {
            let tx = c.transaction().map_err(|e| e.to_string())?;
            if version == 0 { tx.execute_batch(include_str!("../../migrations/001_initial.sql")).map_err(|e| e.to_string())?; }
            if version < 2 { tx.execute_batch(include_str!("../../migrations/002_project_pages.sql")).map_err(|e| e.to_string())?; }
            tx.execute_batch(include_str!("../../migrations/003_pipelines.sql")).map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
        }
        let db = Self { connection: Mutex::new(c) };
        if db.get("preferences", "default")?.is_none() { db.put("preferences", &preferences())?; }
        Ok(db)
    }
    fn table(table: &str) -> Result<&str> {
        check(["accounts","projects","project_pages","build_runs","artifacts","local_tasks","deploy_targets","notification_rules","preferences","events","approvals","deployments","build_profiles","build_runners","pipeline_runs","pipeline_jobs","pipeline_events"].contains(&table), "未知数据表")?;
        Ok(table)
    }
    pub fn all(&self, table: &str) -> Result<Vec<Value>> {
        let table = Self::table(table)?;
        let order = match table {
            "build_runs" => " ORDER BY started_at DESC LIMIT 1000",
            "artifacts" => " ORDER BY created_at DESC LIMIT 5000",
            "events" => " ORDER BY created_at DESC LIMIT 500",
            "approvals" | "deployments" => " ORDER BY created_at DESC LIMIT 100",
            "pipeline_runs" => " ORDER BY created_at DESC LIMIT 200",
            "pipeline_events" => " ORDER BY created_at DESC LIMIT 500",
            "pipeline_jobs" => " ORDER BY kind DESC, platform ASC",
            _ => " ORDER BY rowid",
        };
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = c.prepare(&format!("SELECT data_json FROM {table}{order}")).map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.map(|r| serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect()
    }
    pub fn get(&self, table: &str, id: &str) -> Result<Option<Value>> {
        let table = Self::table(table)?;
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = c.prepare(&format!("SELECT data_json FROM {table} WHERE id=?1")).map_err(|e| e.to_string())?;
        let mut rows = stmt.query([id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(row) => { let raw: String = row.get(0).map_err(|e| e.to_string())?; Ok(Some(serde_json::from_str(&raw).map_err(|e| e.to_string())?)) }
            None => Ok(None),
        }
    }
    pub fn need(&self, table: &str, id: &str) -> Result<Value> { self.get(table, id)?.ok_or_else(|| "记录不存在或已被删除".into()) }
    pub fn approval_by_key(&self,key:&str)->Result<Option<Value>>{
        let c=self.connection.lock().map_err(|e|e.to_string())?;
        let mut stmt=c.prepare("SELECT data_json FROM approvals WHERE json_extract(data_json,'$.requestKey')=?1 LIMIT 1").map_err(|e|e.to_string())?;
        let mut rows=stmt.query([key]).map_err(|e|e.to_string())?;
        if let Some(row)=rows.next().map_err(|e|e.to_string())?{let raw:String=row.get(0).map_err(|e|e.to_string())?;Ok(Some(serde_json::from_str(&raw).map_err(|e|e.to_string())?))}else{Ok(None)}
    }
    pub fn put(&self, table: &str, v: &Value) -> Result<()> {
        let table = Self::table(table)?;
        let id = required(v, "id")?;
        let raw = serde_json::to_string(v).map_err(|e| e.to_string())?;
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let result = match table {
            "accounts" => c.execute("INSERT INTO accounts(id,provider,name,base_url,auth_type,secret_ref,status,last_checked_at,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET name=excluded.name,base_url=excluded.base_url,status=excluded.status,last_checked_at=excluded.last_checked_at,data_json=excluded.data_json", params![id,text(v,"provider"),text(v,"name"),text(v,"baseUrl"),text(v,"authType"),text(v,"secretRef"),text(v,"status"),text(v,"lastCheckedAt"),raw]),
            "projects" => c.execute("INSERT INTO projects(id,account_id,external_id,full_name,enabled,data_json) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET full_name=excluded.full_name,enabled=excluded.enabled,data_json=excluded.data_json", params![id,text(v,"accountId"),text(v,"externalId"),text(v,"fullName"),v["enabled"].as_bool().unwrap_or(false),raw]),
            "project_pages" => c.execute("INSERT INTO project_pages(id,account_id,query,page,data_json) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json", params![id,text(v,"accountId"),text(v,"query"),v["page"].as_i64().unwrap_or(1),raw]),
            "build_runs" => c.execute("INSERT INTO build_runs(id,account_id,project_id,source_type,status,started_at,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET status=excluded.status,data_json=excluded.data_json", params![id,v["accountId"].as_str(),v["projectId"].as_str(),text(v,"sourceType"),text(v,"status"),text(v,"startedAt"),raw]),
            "artifacts" => c.execute("INSERT INTO artifacts(id,run_id,project_id,account_id,name,created_at,size_bytes,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET size_bytes=excluded.size_bytes,data_json=excluded.data_json", params![id,v["runId"].as_str(),v["projectId"].as_str(),v["accountId"].as_str(),text(v,"name"),text(v,"createdAt"),v["sizeBytes"].as_i64().unwrap_or(0),raw]),
            "events" => c.execute("INSERT INTO events(id,created_at,data_json) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json", params![id,text(v,"createdAt"),raw]),
            "approvals" => c.execute("INSERT INTO approvals(id,operation,status,created_at,args_json,data_json) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET status=excluded.status,data_json=excluded.data_json", params![id,text(v,"operation"),text(v,"status"),text(v,"createdAt"),v["args"].to_string(),raw]),
            "deployments" => c.execute("INSERT INTO deployments(id,artifact_id,target_id,status,created_at,data_json) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET status=excluded.status,data_json=excluded.data_json", params![id,text(v,"artifactId"),text(v,"targetId"),text(v,"status"),text(v,"createdAt"),raw]),
            "build_profiles" => c.execute("INSERT INTO build_profiles(id,account_id,project_id,kind,platform,enabled,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET account_id=excluded.account_id,project_id=excluded.project_id,kind=excluded.kind,platform=excluded.platform,enabled=excluded.enabled,data_json=excluded.data_json", params![id,v["accountId"].as_str(),v["projectId"].as_str(),text(v,"kind"),text(v,"platform"),v["enabled"]==true,raw]),
            "build_runners" => c.execute("INSERT INTO build_runners(id,label,platform,token_hash,disabled,last_seen_at,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET label=excluded.label,platform=excluded.platform,disabled=excluded.disabled,last_seen_at=excluded.last_seen_at,data_json=excluded.data_json", params![id,text(v,"label"),text(v,"platform"),text(v,"tokenHash"),v["disabled"]==true,v["lastSeenAt"].as_str(),raw]),
            "pipeline_runs" => c.execute("INSERT INTO pipeline_runs(id,request_id,request_hash,mode,version,build_number,dependency_run_id,status,create_tags,created_at,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET status=excluded.status,data_json=excluded.data_json", params![id,text(v,"requestId"),text(v,"requestHash"),text(v,"mode"),text(v,"version"),text(v,"buildNumber"),v["dependencyRunId"].as_str(),text(v,"status"),v["createTags"]==true,text(v,"createdAt"),raw]),
            "pipeline_jobs" => c.execute("INSERT INTO pipeline_jobs(id,run_id,profile_id,kind,platform,source_sha,tag,status,attempt,runner_id,lease_hash,lease_until,external_id,data_json) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14) ON CONFLICT(id) DO UPDATE SET status=excluded.status,attempt=excluded.attempt,runner_id=excluded.runner_id,lease_hash=excluded.lease_hash,lease_until=excluded.lease_until,external_id=excluded.external_id,data_json=excluded.data_json", params![id,text(v,"runId"),v["profileId"].as_str(),text(v,"kind"),text(v,"platform"),text(v,"sourceSha"),text(v,"tag"),text(v,"status"),v["attempt"].as_i64().unwrap_or(1),v["runnerId"].as_str(),v["leaseHash"].as_str(),v["leaseUntil"].as_str(),v["externalId"].as_str(),raw]),
            "pipeline_events" => c.execute("INSERT INTO pipeline_events(id,run_id,job_id,created_at,data_json) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json", params![id,text(v,"runId"),v["jobId"].as_str(),text(v,"createdAt"),raw]),
            _ => c.execute(&format!("INSERT INTO {table}(id,data_json) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data_json=excluded.data_json"), params![id,raw]),
        };
        result.map(|_| ()).map_err(|e| e.to_string())
    }
    pub fn delete(&self, table: &str, id: &str) -> Result<()> {
        let table = Self::table(table)?;
        self.connection.lock().map_err(|e| e.to_string())?.execute(&format!("DELETE FROM {table} WHERE id=?1"),[id]).map(|_|()).map_err(|e|e.to_string())
    }
    pub fn clear_project_pages(&self, account_id: &str) -> Result<()> {
        self.connection.lock().map_err(|e|e.to_string())?.execute("DELETE FROM project_pages WHERE account_id=?1", [account_id]).map(|_|()).map_err(|e|e.to_string())
    }
    pub fn discard_project_pages_after(&self, account_id: &str, query: &str, page: u64) -> Result<()> {
        self.connection.lock().map_err(|e|e.to_string())?.execute("DELETE FROM project_pages WHERE account_id=?1 AND query=?2 AND page>?3", params![account_id,query,page as i64]).map(|_|()).map_err(|e|e.to_string())
    }
    pub fn cache_project(&self, mut project: Value) -> Result<Value> {
        use rusqlite::OptionalExtension;
        let c = self.connection.lock().map_err(|e|e.to_string())?;
        let old: Option<String> = c.query_row("SELECT data_json FROM projects WHERE id=?1", [required(&project,"id")?], |r|r.get(0)).optional().map_err(|e|e.to_string())?;
        if let Some(old) = old {
            let old: Value = serde_json::from_str(&old).map_err(|e|e.to_string())?;
            project["enabled"] = json!(old["enabled"].as_bool().unwrap_or(false));
            project["groupTag"] = json!(text(&old,"groupTag"));
        }
        c.execute("INSERT INTO projects(id,account_id,external_id,full_name,enabled,data_json) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET full_name=excluded.full_name,data_json=excluded.data_json", params![text(&project,"id"),text(&project,"accountId"),text(&project,"externalId"),text(&project,"fullName"),project["enabled"]==true,project.to_string()]).map_err(|e|e.to_string())?;
        Ok(project)
    }
    pub fn append_logs(&self, run_id: &str, lines: &[(String,String)]) -> Result<()> {
        if lines.is_empty() { return Ok(()); }
        let mut c = self.connection.lock().map_err(|e|e.to_string())?;
        let tx = c.transaction().map_err(|e|e.to_string())?;
        let mut seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq),0) FROM log_lines WHERE run_id=?1", [run_id], |r|r.get(0)).map_err(|e|e.to_string())?;
        for (stream,text) in lines {
            seq += 1;
            tx.execute("INSERT INTO log_lines(run_id,seq,stream,text) VALUES(?1,?2,?3,?4)",params![run_id,seq,stream,text]).map_err(|e|e.to_string())?;
        }
        tx.commit().map_err(|e|e.to_string())
    }
    pub fn logs(&self, run_id: &str, after: i64, limit: i64) -> Result<Value> {
        let c = self.connection.lock().map_err(|e|e.to_string())?;
        let mut stmt=c.prepare("SELECT seq,stream,text FROM log_lines WHERE run_id=?1 AND seq>?2 ORDER BY seq LIMIT ?3").map_err(|e|e.to_string())?;
        let rows=stmt.query_map(params![run_id,after.max(0),limit.clamp(1,2000)],|r| Ok(json!({"seq":r.get::<_,i64>(0)?,"stream":r.get::<_,String>(1)?,"text":r.get::<_,String>(2)?}))).map_err(|e|e.to_string())?;
        let lines: std::result::Result<Vec<_>,_> = rows.collect();
        Ok(json!(lines.map_err(|e|e.to_string())?))
    }
    pub fn pipeline_run_by_request_id(&self, request_id: &str) -> Result<Option<Value>> {
        use rusqlite::OptionalExtension;
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let raw: Option<String> = c.query_row("SELECT data_json FROM pipeline_runs WHERE request_id=?1", [request_id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s).map_err(|e| e.to_string())?)),
            None => Ok(None),
        }
    }
    pub fn pipeline_jobs_for_run(&self, run_id: &str) -> Result<Vec<Value>> {
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = c.prepare("SELECT data_json FROM pipeline_jobs WHERE run_id=?1 ORDER BY kind DESC, platform ASC").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([run_id], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.map(|r| serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect()
    }
    pub fn pipeline_events_for_run(&self, run_id: &str) -> Result<Vec<Value>> {
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = c.prepare("SELECT data_json FROM pipeline_events WHERE run_id=?1 ORDER BY created_at DESC LIMIT 200").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([run_id], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.map(|r| serde_json::from_str(&r.map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect()
    }
    pub fn append_pipeline_logs(&self, job_id: &str, attempt: i64, lines: &[(i64, String, String)]) -> Result<()> {
        if lines.is_empty() { return Ok(()); }
        let mut c = self.connection.lock().map_err(|e| e.to_string())?;
        let tx = c.transaction().map_err(|e| e.to_string())?;
        for (seq, stream, text) in lines {
            tx.execute("INSERT OR IGNORE INTO pipeline_logs(job_id,attempt,seq,stream,text) VALUES(?1,?2,?3,?4,?5)", params![job_id, attempt, seq, stream, text]).map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())
    }
    pub fn pipeline_logs(&self, job_id: &str, attempt: i64, after: i64, limit: i64) -> Result<Value> {
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let mut stmt = c.prepare("SELECT seq,stream,text FROM pipeline_logs WHERE job_id=?1 AND attempt=?2 AND seq>?3 ORDER BY seq LIMIT ?4").map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![job_id, attempt.max(1), after, limit.clamp(1, 2000)], |r| Ok(json!({"seq":r.get::<_,i64>(0)?,"stream":r.get::<_,String>(1)?,"text":r.get::<_,String>(2)?}))).map_err(|e| e.to_string())?;
        let lines: std::result::Result<Vec<_>, _> = rows.collect();
        Ok(json!(lines.map_err(|e| e.to_string())?))
    }
    pub fn runner_by_token_hash(&self, token_hash: &str) -> Result<Option<Value>> {
        use rusqlite::OptionalExtension;
        let c = self.connection.lock().map_err(|e| e.to_string())?;
        let raw: Option<String> = c.query_row("SELECT data_json FROM build_runners WHERE token_hash=?1", [token_hash], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s).map_err(|e| e.to_string())?)),
            None => Ok(None),
        }
    }
}
