use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintRole {
    pub title: String,
    pub seniority: String,
    pub capabilities: Vec<String>,
    pub responsibilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintDepartment {
    pub name: String,
    pub purpose: String,
    pub roles: Vec<BlueprintRole>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlueprintRoom {
    pub name: String,
    pub purpose: String,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyBlueprint {
    pub key: String,
    pub display_name: String,
    pub tagline: String,
    pub departments: Vec<BlueprintDepartment>,
    pub board_name: String,
    pub rooms: Vec<BlueprintRoom>,
    pub seed_projects: Vec<String>,
}

fn role(
    title: &str,
    seniority: &str,
    capabilities: &[&str],
    responsibilities: &[&str],
) -> BlueprintRole {
    BlueprintRole {
        title: title.to_string(),
        seniority: seniority.to_string(),
        capabilities: capabilities.iter().map(|value| value.to_string()).collect(),
        responsibilities: responsibilities
            .iter()
            .map(|value| value.to_string())
            .collect(),
    }
}

fn department(name: &str, purpose: &str, roles: Vec<BlueprintRole>) -> BlueprintDepartment {
    BlueprintDepartment {
        name: name.to_string(),
        purpose: purpose.to_string(),
        roles,
    }
}

fn room(name: &str, purpose: &str, mode: &str) -> BlueprintRoom {
    BlueprintRoom {
        name: name.to_string(),
        purpose: purpose.to_string(),
        mode: mode.to_string(),
    }
}

/// Blueprints are loaded from persisted catalog data at startup, never
/// compiled into the binary from external files.
static BLUEPRINTS: OnceLock<Vec<CompanyBlueprint>> = OnceLock::new();

/// Install blueprint definitions loaded from the database at startup.
pub fn install_blueprints(plans: Vec<CompanyBlueprint>) {
    let _ = BLUEPRINTS.set(plans);
}

pub fn blueprints() -> Vec<CompanyBlueprint> {
    BLUEPRINTS.get().cloned().unwrap_or_default()
}

pub fn blueprint(key: &str) -> Option<CompanyBlueprint> {
    blueprints().into_iter().find(|plan| plan.key == key)
}

pub fn headcount(plan: &CompanyBlueprint) -> usize {
    plan.departments.iter().map(|dept| dept.roles.len()).sum()
}
