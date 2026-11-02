//! Contract invariants and safety verification for governance.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContractRule {
    pub name: String,
    pub description: String,
    pub enforced: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ContractManager {
    rules: Vec<ContractRule>,
}

impl ContractManager {
    pub fn new() -> Self {
        Self {
            rules: Vec::new(),
        }
    }

    pub fn add_rule(&mut self, rule: ContractRule) {
        self.rules.push(rule);
    }

    pub fn list_rules(&self) -> &[ContractRule] {
        &self.rules
    }
}
