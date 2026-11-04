//! Project instruction documents and associated conversation record types.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInstructionRow {
    pub id: String,
    pub project_id: String,
    pub owner_id: Option<String>,
    pub body: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectThreadRow {
    pub project_id: String,
    pub thread_id: String,
    pub owner_id: Option<String>,
    pub created_at: String,
}
