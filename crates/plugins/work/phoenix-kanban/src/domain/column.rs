//! Kanban Column domain model.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanColumn {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub order: u32,
}

impl KanbanColumn {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        hint: impl Into<String>,
        order: u32,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            hint: hint.into(),
            order,
        }
    }
}

/// Returns the 8 standard columns matching the frontend Kanban Board.
pub fn default_columns() -> Vec<KanbanColumn> {
    vec![
        KanbanColumn::new("backlog", "Backlog", "Ideas, not started", 0),
        KanbanColumn::new("todo", "Ready", "Defined, can start", 1),
        KanbanColumn::new("in_progress", "Doing", "Someone is on it", 2),
        KanbanColumn::new("blocked", "Blocked", "Needs unblocking", 3),
        KanbanColumn::new("review", "Review", "Needs a check", 4),
        KanbanColumn::new("testing", "Testing", "Being verified", 5),
        KanbanColumn::new("approval", "Approval", "Needs sign-off", 6),
        KanbanColumn::new("done", "Done", "Finished + evidenced", 7),
    ]
}
