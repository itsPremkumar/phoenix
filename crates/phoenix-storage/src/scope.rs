//! Declared file and artifact scopes.
//!
//! Tools may only read or write paths the operator has explicitly allowed, plus
//! declared external targets (URLs, buckets, issue trackers) the run is permitted
//! to touch. Scopes are enforced centrally so individual tools do not each
//! re-implement the policy, and every grant is recorded for audit. Artifact
//! lineage itself is handled by [`crate::ArtifactRepository`]; this module owns
//! the *permission surface* around it.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// A single allowed scope entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScopeGrant {
    /// Phoenix record id (`scope_grant:<uuid>`).
    pub record_id: String,
    /// Owning goal or run id this grant is scoped to.
    pub scope_id: String,
    /// `path` (local filesystem) or `external` (URL/bucket/issue target).
    pub kind: String,
    /// The literal path prefix or external target pattern.
    pub target: String,
    /// `read` | `write` | `read_write`.
    pub access: String,
    /// Optional human note.
    pub note: Option<String>,
    /// ISO timestamp.
    pub created_at: String,
}

/// A violation reported by enforcement.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScopeViolation {
    /// The requested target.
    pub target: String,
    /// The requested access.
    pub access: String,
    /// Why it was denied.
    pub reason: String,
}

/// Owner-bound scope registry and enforcement.
#[async_trait]
pub trait ScopeRepository: Send + Sync {
    /// Return an owner-scoped view of this repository.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScopeRepository>;

    /// Declare an allowed path prefix or external target for a scope.
    async fn grant(
        &self,
        scope_id: &str,
        kind: &str,
        target: &str,
        access: &str,
        note: Option<&str>,
    ) -> Result<ScopeGrant>;

    /// Revoke a grant by id.
    async fn revoke(&self, grant_id: &str) -> Result<()>;

    /// List grants for a scope.
    async fn list_grants(&self, scope_id: &str) -> Result<Vec<ScopeGrant>>;

    /// Enforce a requested path access against the scope's grants. Returns the
    /// matching grant on success, or a [`ScopeViolation`] in the error.
    async fn check_path(
        &self,
        scope_id: &str,
        path: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation>;

    /// Enforce a requested external target access.
    async fn check_external(
        &self,
        scope_id: &str,
        target: &str,
        access: &str,
    ) -> std::result::Result<ScopeGrant, ScopeViolation>;
}

/// Normalise a path for prefix comparison (lossy on Windows separators is fine;
/// callers pass repository-normalised paths).
pub fn normalize_path(path: &str) -> String {
    let trimmed = path.trim().trim_start_matches("./").trim_end_matches('/');
    trimmed.replace('\\', "/")
}

/// Determine whether `grant_target` (a prefix) covers `requested` under `access`.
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
    // Prefix coverage: requested must start with grant_target + '/'.
    requested == grant_target
        || requested.starts_with(&format!("{grant_target}/"))
        || requested.starts_with(&format!("{grant_target}\\"))
}

/// Validate an access string.
pub fn is_valid_access(access: &str) -> bool {
    matches!(access, "read" | "write" | "read_write")
}

/// Validate a scope kind.
pub fn is_valid_kind(kind: &str) -> bool {
    matches!(kind, "path" | "external")
}

/// Reject obviously unsafe targets (absolute Windows roots, `/etc`, traversal).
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
    // external targets: must be a scheme-prefixed token.
    target.contains("://") || target.starts_with("bucket:") || target.starts_with("issue:")
}

impl ScopeViolation {
    /// Build a violation for a denied path.
    pub fn path_denied(path: &str, access: &str) -> Self {
        Self {
            target: path.to_string(),
            access: access.to_string(),
            reason: "no matching scope grant".to_string(),
        }
    }

    /// Build a violation for a denied external target.
    pub fn external_denied(target: &str, access: &str) -> Self {
        Self {
            target: target.to_string(),
            access: access.to_string(),
            reason: "no matching external scope grant".to_string(),
        }
    }

    /// Build a violation for an unsafe target pattern.
    pub fn unsafe_target(target: &str) -> Self {
        Self {
            target: target.to_string(),
            access: String::new(),
            reason: "target pattern rejected by safety policy".to_string(),
        }
    }
}

/// Convenience: does a normalized request map under the declared root?
pub fn path_under_root(root: &Path, candidate: &Path) -> bool {
    candidate.starts_with(root)
}

#[allow(dead_code)]
fn _assert_error_type(_: PhoenixError) {}
