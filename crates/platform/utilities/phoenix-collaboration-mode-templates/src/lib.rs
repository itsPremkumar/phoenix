//! Collaboration-mode prompt templates.
//!
//! Template bodies can be installed at startup from persisted data; nothing is
//! compiled into this crate from external data files.
use std::sync::OnceLock;

static PLAN: OnceLock<String> = OnceLock::new();
static DEFAULT: OnceLock<String> = OnceLock::new();

/// Populate the plan/default template bodies at startup from database rows.
pub fn install(plan: String, default: String) {
    let _ = PLAN.set(plan);
    let _ = DEFAULT.set(default);
}

pub fn plan() -> Option<&'static str> {
    PLAN.get().map(String::as_str)
}

pub fn default_template() -> Option<&'static str> {
    DEFAULT.get().map(String::as_str)
}
