//! Company organization blueprints and template definitions.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyBlueprint {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub departments: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct BlueprintRegistry {
    blueprints: Vec<CompanyBlueprint>,
}

impl BlueprintRegistry {
    pub fn new() -> Self {
        Self {
            blueprints: Vec::new(),
        }
    }

    pub fn register(&mut self, bp: CompanyBlueprint) {
        self.blueprints.push(bp);
    }

    pub fn list(&self) -> &[CompanyBlueprint] {
        &self.blueprints
    }
}
