use chrono::Utc;
use serde_json::{json, Value};

pub type Result<T> = std::result::Result<T, String>;
pub fn now() -> String { Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true) }
pub fn id() -> String { uuid::Uuid::new_v4().to_string() }
pub fn text<'a>(v: &'a Value, key: &str) -> &'a str { v[key].as_str().unwrap_or("") }
pub fn required<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    let s = text(v, key).trim();
    if s.is_empty() { Err(format!("缺少必填字段：{key}")) } else { Ok(s) }
}
pub fn check(ok: bool, message: &str) -> Result<()> { if ok { Ok(()) } else { Err(message.into()) } }
pub fn preferences() -> Value {
    json!({"id":"default","theme":"light","pollIntervalSeconds":60,"closeToTray":true,"autostart":false,"mcpEnabled":false,"mcpAllowWrites":false,"webEnabled":false,"agentLanEnabled":false,"agentLanPort":19422})
}
pub fn status(raw: &str) -> &'static str {
    match raw.to_ascii_lowercase().as_str() {
        "success" | "passed" => "success",
        "failure" | "failed" | "error" | "timed_out" | "action_required" | "unstable" | "startup_failure" => "failed",
        "cancelled" | "canceled" | "aborted" | "skipped" | "neutral" => "cancelled",
        "in_progress" | "running" => "running",
        _ => "queued",
    }
}
pub fn artifact_kind(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if [".exe", ".msi", ".dmg", ".deb", ".rpm", ".appimage"].iter().any(|s| n.ends_with(s)) { "installer" }
    else if [".zip", ".tar", ".gz", ".7z"].iter().any(|s| n.ends_with(s)) { "archive" }
    else if n.ends_with(".wasm") || n.ends_with(".dll") || n.ends_with(".so") { "binary" }
    else { "other" }
}
