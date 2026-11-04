//! Project crew and specialist workforce composition.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrewMemberAssignment {
    pub agent_handle: String,
    pub title: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCrew {
    pub project_id: String,
    pub name: String,
    pub lead_agent: Option<String>,
    pub members: Vec<CrewMemberAssignment>,
}

impl ProjectCrew {
    pub fn new(project_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            name: name.into(),
            lead_agent: None,
            members: Vec::new(),
        }
    }
}
