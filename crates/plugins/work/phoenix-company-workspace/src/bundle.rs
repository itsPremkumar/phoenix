//! Portable company bundles.
//!
//! A bundle is the whole company: aggregate, roster, projects, board, rooms,
//! policy and rules. It is the unit of demo data, backup and migration, and the
//! only format that has to stay readable across versions.

use phoenix_company::CompanySpec;
use phoenix_kanban::KanbanBoard;
use serde::{Deserialize, Serialize};

use crate::automation::AutomationRuleSet;
use crate::{Bot, CompanyPolicy, CompanyRoom, Project};

/// The bundle format version this build writes.
pub const BUNDLE_VERSION: u32 = 1;

/// One complete company.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyBundle {
    /// Format version.
    #[serde(default = "bundle_version")]
    pub version: u32,
    /// The company aggregate.
    pub company: CompanySpec,
    /// Roster.
    #[serde(default)]
    pub bots: Vec<Bot>,
    /// Projects.
    #[serde(default)]
    pub projects: Vec<Project>,
    /// Board.
    pub board: KanbanBoard,
    /// Rooms with transcripts.
    #[serde(default)]
    pub rooms: Vec<CompanyRoom>,
    /// Operating envelope.
    #[serde(default)]
    pub policy: CompanyPolicy,
    /// Automation rules.
    #[serde(default)]
    pub rules: AutomationRuleSet,
}

fn bundle_version() -> u32 {
    BUNDLE_VERSION
}

impl CompanyBundle {
    /// Reject a bundle this build cannot read.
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
