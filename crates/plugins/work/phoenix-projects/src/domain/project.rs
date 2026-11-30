use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    Active,
    Archived,
}

impl ProjectStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "archived" => Self::Archived,
            _ => Self::Active,
        }
    }
}

impl Default for ProjectStatus {
    fn default() -> Self {
        Self::Active
    }
}

impl std::fmt::Display for ProjectStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PresentationSettings {
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub instructions: String,
    pub presentation: serde_json::Value,
    pub status: ProjectStatus,
    pub owner_id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub company_id: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    // Carried through to ProjectRow so a domain save does not overwrite the
    // operator-managed columns with hard-coded values. Older persisted Project
    // JSON keeps its historical behaviour via these defaults.
    #[serde(default = "default_constitution")]
    pub constitution: String,
    #[serde(default = "default_phase")]
    pub phase: String,
}

fn default_constitution() -> String {
    "{}".to_string()
}

fn default_phase() -> String {
    "executing".to_string()
}

impl Project {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        owner_id: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: id.into(),
            name: name.into(),
            instructions: String::new(),
            presentation: serde_json::json!({}),
            status: ProjectStatus::Active,
            owner_id: owner_id.into(),
            created_at: now,
            updated_at: now,
            company_id: None,
            folder: None,
            constitution: default_constitution(),
            phase: default_phase(),
        }
    }

    pub fn for_company(mut self, company_id: impl Into<String>) -> Self {
        self.company_id = Some(company_id.into());
        self
    }

    pub fn in_folder(mut self, folder: impl Into<String>) -> Self {
        self.folder = Some(folder.into());
        self
    }

    pub fn with_instructions(mut self, instructions: impl Into<String>) -> Self {
        self.instructions = instructions.into();
        self
    }

    pub fn with_presentation(mut self, presentation: serde_json::Value) -> Self {
        self.presentation = presentation;
        self
    }

    pub fn archive(&mut self) {
        self.status = ProjectStatus::Archived;
        self.updated_at = Utc::now();
    }

    pub fn restore(&mut self) {
        self.status = ProjectStatus::Active;
        self.updated_at = Utc::now();
    }
}
