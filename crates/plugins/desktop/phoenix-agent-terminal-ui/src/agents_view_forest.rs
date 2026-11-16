use serde_json::Value;

use crate::agents_view_state::Section;

mod lineage;
mod rows;
mod selection;
mod summary;

pub use lineage::{compute_rollups, has_session_children, scope_ancestors, scope_to_subtree};
pub(crate) use lineage::{scope_root, subtree_contains, ScopeRoot};
pub(crate) use rows::build_rows;
pub use selection::{ancestor_session_ids, resolve_selection};
pub(crate) use summary::session_model;
pub use summary::{selection_key, session_title, summary_identity};

#[derive(Debug, Clone, PartialEq)]
pub struct AgentsViewScope {
    pub session_id: Option<String>,
    pub active_session_id: Option<String>,
    pub session_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentsViewRow {
    pub kind: RowKind,
    pub section: Section,
    pub identity: String,
    pub parent_identity: Option<String>,
    pub summary: Value,
    pub title: String,
    pub model: String,
    pub cost: f64,
    pub age: String,
    pub depth: usize,
    pub descendant_count: usize,
    pub running_subagent_count: usize,
    pub expanded: bool,
    pub has_spawn_code: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Agent,
    SubagentSummary,
    Subagent,
    Code,
    Shells,
    FactoryRuns,
    PersistentShell,
}

pub(crate) const SUMMARY_ROW_PREFIX: &str = "subagents:";
pub(crate) const SHELLS_ROW_PREFIX: &str = "shells:";
pub(crate) const FACTORY_ROW_PREFIX: &str = "factory:";

pub(crate) fn pinned_row_kind(identity: &str) -> Option<RowKind> {
    if identity.starts_with(SUMMARY_ROW_PREFIX) {
        Some(RowKind::SubagentSummary)
    } else if identity.starts_with(SHELLS_ROW_PREFIX) {
        Some(RowKind::Shells)
    } else if identity.starts_with(FACTORY_ROW_PREFIX) {
        Some(RowKind::FactoryRuns)
    } else {
        None
    }
}

impl AgentsViewRow {
    #[must_use]
    pub fn selectable(&self) -> bool {
        match self.kind {
            RowKind::Code => false,
            RowKind::Agent
            | RowKind::SubagentSummary
            | RowKind::Subagent
            | RowKind::Shells
            | RowKind::FactoryRuns
            | RowKind::PersistentShell => true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SelectionKey {
    pub session_id: Option<String>,
    pub active_session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionActivity {
    pub shells: usize,
    pub factory_runs: crate::factory_view::FactoryRunCounts,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rollup {
    pub cost: f64,
    pub descendants: f64,
    pub descendant_count: usize,
}

#[cfg(test)]
mod tests;
