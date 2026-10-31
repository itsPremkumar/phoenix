//! Harness execution, candidate selection, and learned lesson record types.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessRunRow {
    pub id: String,
    pub task_id: String,
    pub domain: String,
    pub mode: String,
    pub k: i64,
    pub namespace: String,
    pub status: String,
    pub ledger_json: Option<String>,
    pub record_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessSelectionRow {
    pub id: String,
    pub run_id: String,
    pub task_id: String,
    pub mode: String,
    pub chosen_label: String,
    pub chosen_run_id: String,
    pub chosen_is_base: bool,
    pub why: String,
    pub experience_json: Option<String>,
    pub record_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessLessonRow {
    pub id: String,
    pub domain: String,
    pub mode: String,
    pub task_id: String,
    pub cue: String,
    pub lesson: String,
    pub evidence: String,
    pub confidence: String,
    pub harness_json: Option<String>,
    pub created_at: String,
}
