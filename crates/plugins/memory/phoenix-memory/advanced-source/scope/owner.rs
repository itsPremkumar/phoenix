use crate::core::{OwnerId, ScopeId};

/// Resolve the effective owner/scope for an operation. A `None` scope means the
/// owner's default (private) scope.
pub fn resolve(owner: OwnerId, scope: Option<ScopeId>) -> (OwnerId, ScopeId) {
    let scope = scope.unwrap_or_else(|| format!("private:{}", owner));
    (owner, scope)
}

/// Well-known scope namespaces used across the framework.
pub mod scopes {
    pub const GLOBAL: &str = "global";
    pub const WORKSPACE: &str = "workspace";
    pub const PROJECT: &str = "project";
    pub const SESSION: &str = "session";
    pub const SHARED: &str = "shared";
}

/// Build a private scope id for an owner.
pub fn private_scope(owner: &str) -> String {
    format!("private:{}", owner)
}
