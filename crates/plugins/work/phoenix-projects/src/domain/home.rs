use serde::{Deserialize, Serialize};

/// A bot's optional home project: the project its new work defaults to.
///
/// The project's folder and instructions travel with the assignment so a
/// caller that resolved a home project never has to re-open the project just
/// to know where the bot's work lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeProject {
    pub bot_id: String,
    pub project_id: String,
    pub folder: Option<String>,
    pub instructions: String,
}

/// The typed answer to "what is this bot's home project?".
///
/// The unassigned variant names the bot it was asked about: a lookup keyed by
/// one bot id can never answer with another bot's assignment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeProjectResolution {
    Assigned(HomeProject),
    NoHomeProject { bot_id: String },
}

impl HomeProjectResolution {
    pub fn assigned(&self) -> Option<&HomeProject> {
        match self {
            Self::Assigned(home) => Some(home),
            Self::NoHomeProject { .. } => None,
        }
    }

    pub fn bot_id(&self) -> &str {
        match self {
            Self::Assigned(home) => &home.bot_id,
            Self::NoHomeProject { bot_id } => bot_id,
        }
    }
}
