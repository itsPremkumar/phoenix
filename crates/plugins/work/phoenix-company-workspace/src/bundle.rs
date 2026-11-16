use phoenix_company::CompanySpec;
use phoenix_kanban::KanbanBoard;
use serde::{Deserialize, Serialize};

use crate::automation::AutomationRuleSet;
use crate::{Bot, CompanyPolicy, CompanyRoom, Project};

pub const BUNDLE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyBundle {
    #[serde(default = "bundle_version")]
    pub version: u32,
    pub company: CompanySpec,
    #[serde(default)]
    pub bots: Vec<Bot>,
    #[serde(default)]
    pub projects: Vec<Project>,
    pub board: KanbanBoard,
    #[serde(default)]
    pub rooms: Vec<CompanyRoom>,
    #[serde(default)]
    pub policy: CompanyPolicy,
    #[serde(default)]
    pub rules: AutomationRuleSet,
}

fn bundle_version() -> u32 {
    BUNDLE_VERSION
}

impl CompanyBundle {
    pub fn validate(&self) -> Result<(), String> {
        if self.version > BUNDLE_VERSION {
            return Err(format!(
                "bundle version {} is newer than this build supports ({BUNDLE_VERSION})",
                self.version
            ));
        }
        if self.company.name.trim().is_empty() {
            return Err("bundle company has no name".into());
        }
        if self.board.cards.iter().any(|card| {
            card.company_id
                .as_deref()
                .is_some_and(|id| id != self.company.company_id)
        }) {
            return Err("bundle contains a card owned by another company".into());
        }
        Ok(())
    }
}
