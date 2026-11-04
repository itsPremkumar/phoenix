//! Procedural Memory & Operating Recipes.
//!
//! Encapsulates reusable Standard Operating Procedures (SOPs), multi-step tool
//! recipes, parameter validation rules, and proven execution patterns.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProceduralStep {
    pub name: String,
    pub capability: String,
    pub description: String,
    pub input_template: serde_json::Value,
    pub required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProceduralRecipe {
    pub id: String,
    pub name: String,
    pub description: String,
    pub domain: String,
    pub tags: Vec<String>,
    pub steps: Vec<ProceduralStep>,
    pub success_count: u64,
    pub failure_count: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ProceduralRecipe {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        domain: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            domain: domain.into(),
            tags: Vec::new(),
            steps: Vec::new(),
            success_count: 0,
            failure_count: 0,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn add_step(&mut self, step: ProceduralStep) {
        self.steps.push(step);
        self.updated_at = Utc::now();
    }

    pub fn record_success(&mut self) {
        self.success_count += 1;
        self.updated_at = Utc::now();
    }

    pub fn record_failure(&mut self) {
        self.failure_count += 1;
        self.updated_at = Utc::now();
    }

    pub fn reliability_rate(&self) -> f32 {
        let total = self.success_count + self.failure_count;
        if total == 0 {
            1.0
        } else {
            self.success_count as f32 / total as f32
        }
    }
}

pub struct ProceduralRegistry {
    recipes: HashMap<String, ProceduralRecipe>,
}

impl Default for ProceduralRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ProceduralRegistry {
    pub fn new() -> Self {
        Self {
            recipes: HashMap::new(),
        }
    }

    pub fn register(&mut self, recipe: ProceduralRecipe) {
        self.recipes.insert(recipe.id.clone(), recipe);
    }

    pub fn get(&self, id: &str) -> Option<&ProceduralRecipe> {
        self.recipes.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ProceduralRecipe> {
        self.recipes.get_mut(id)
    }

    pub fn find_by_domain(&self, domain: &str) -> Vec<&ProceduralRecipe> {
        self.recipes
            .values()
            .filter(|r| r.domain.eq_ignore_ascii_case(domain))
            .collect()
    }
}
