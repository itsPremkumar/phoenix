//! Owner-scoped artifact/file grants and violation repository contract.

use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScopeGrant {
    pub record_id: String,
    pub scope_id: String,
    pub kind: String,
    pub target: String,
    pub access: String,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScopeViolation {
    pub target: String,
    pub access: String,
    pub reason: String,
}

#[async_trait]
pub trait ScopeRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScopeRepository>;
    async fn grant(
        &self,
        scope_id: &str,
        kind: &str,
        target: &str,
        access: &str,
        note: Option<&str>,
    ) -> Result<ScopeGrant>;
    async fn revoke(&self, grant_id: &str) -> Result<()>;
    async fn list_grants(&self, scope_id: &str) -> Result<Vec<ScopeGrant>>;
    async fn check_path(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation>;
    async fn check_external(
        &self,
        scope_id: &str,
        target: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation>;
}

pub fn normalize_path(path: &str) -> String {
    let trimmed = path.trim().trim_start_matches("./").trim_end_matches('/');
    trimmed.replace('\\', "/")
}

pub fn grant_covers(grant_target: &str, requested: &str, grant_access: &str, access: &str) -> bool {
    let grant_target = normalize_path(grant_target);
    let requested = normalize_path(requested);
    let access_ok = match (grant_access, access) {
        ("read_write", _) => true,
        ("read", "read") => true,
        ("write", "write") => true,
        ("write", "read") => true,
        _ => false,
    };
    if !access_ok {
        return false;
    }
    if grant_target == requested {
        return true;
    }
    requested == grant_target
        || requested.starts_with(&format!("{grant_target}/"))
        || requested.starts_with(&format!("{grant_target}\\"))
}

pub fn is_valid_access(access: &str) -> bool {
    matches!(access, "read" | "write" | "read_write")
}

pub fn is_valid_kind(kind: &str) -> bool {
    matches!(kind, "path" | "external")
}

pub fn is_safe_target(kind: &str, target: &str) -> bool {
    if kind == "path" {
        let t = normalize_path(target);
        if t.contains("..") {
            return false;
        }
        if t.starts_with("/etc") || t.starts_with("/sys") || t.starts_with("/proc") {
            return false;
        }
        if t.len() > 4096 {
            return false;
        }
        return true;
    }
    target.contains("://") || target.starts_with("bucket:") || target.starts_with("issue:")
}

impl ScopeViolation {
    pub fn path_denied(path: &str, access: &str) -> Self {
        Self {
            target: path.to_string(),
            access: access.to_string(),
            reason: "no matching scope grant".to_string(),
        }
    }
    pub fn external_denied(target: &str, access: &str) -> Self {
        Self {
            target: target.to_string(),
            access: access.to_string(),
            reason: "no matching external scope grant".to_string(),
        }
    }
    pub fn unsafe_target(target: &str) -> Self {
        Self {
            target: target.to_string(),
            access: String::new(),
            reason: "target pattern rejected by safety policy".to_string(),
        }
    }
}

pub fn path_under_root(root: &Path, candidate: &Path) -> bool {
    candidate.starts_with(root)
}
