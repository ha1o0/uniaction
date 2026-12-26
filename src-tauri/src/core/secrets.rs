use super::models::*;
use std::{collections::HashMap, sync::Mutex};

pub struct Secrets { cache: Mutex<HashMap<String,String>>, memory_only: bool }
impl Secrets {
    pub fn new() -> Self { Self { cache: Mutex::new(HashMap::new()), memory_only: false } }
    #[cfg(test)]
    pub fn memory() -> Self { Self { cache: Mutex::new(HashMap::new()), memory_only: true } }
    fn entry(key: &str) -> Result<keyring::Entry> { keyring::Entry::new("dev.uniaction.hub", key).map_err(|_| "系统凭据库不可用，请检查系统钥匙串服务".into()) }
    pub fn get(&self, key: &str) -> Result<String> {
        if let Some(v) = self.cache.lock().map_err(|e|e.to_string())?.get(key) { return Ok(v.clone()); }
        check(!self.memory_only, "测试凭据不存在")?;
        let value=Self::entry(key)?.get_password().map_err(|_| "凭据不存在或系统钥匙串被锁定，请重新保存账号".to_string())?;
        self.cache.lock().map_err(|e|e.to_string())?.insert(key.into(), value.clone());
        Ok(value)
    }
    pub fn set(&self,key:&str,value:&str) -> Result<()> {
        if !self.memory_only { Self::entry(key)?.set_password(value).map_err(|_| "无法保存到系统凭据库，账号未保存".to_string())?; }
        self.cache.lock().map_err(|e|e.to_string())?.insert(key.into(),value.into());
        Ok(())
    }
    pub fn remove(&self,key:&str) -> Result<()> {
        if !self.memory_only {
            match Self::entry(key)?.delete_credential() { Ok(()) | Err(keyring::Error::NoEntry) => (), Err(_) => return Err("无法删除系统凭据，请解锁钥匙串后重试".into()) }
        }
        self.cache.lock().map_err(|e|e.to_string())?.remove(key);
        Ok(())
    }
    pub fn redact(&self,input:&str) -> String {
        let extra: Vec<String> = self.cache.lock().map(|c| c.values().cloned().collect()).unwrap_or_default();
        redact_with(input, &extra)
    }
}
pub fn redact_with(input: &str, extra_secrets: &[String]) -> String {
    let mut output = input.to_string();
    for value in extra_secrets {
        if value.len() >= 4 { output = output.replace(value, "[REDACTED]"); }
    }
    static PATTERN: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = PATTERN.get_or_init(|| regex::Regex::new(r"(?i)(?:gh[pousr]_[A-Za-z0-9_]+|github_pat_[A-Za-z0-9_]+|glpat-[A-Za-z0-9_-]+|(?:authorization|password|token|secret|x-amz-signature)[=: ]+[^\s,;]+)").expect("valid secret pattern"));
    re.replace_all(&output, "[REDACTED]").to_string()
}
impl Default for Secrets { fn default()->Self {Self::new()} }
