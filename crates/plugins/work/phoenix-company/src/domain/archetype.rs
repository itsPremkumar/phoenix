use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyArchetype {
    pub archetype: String,
    pub display_name: String,
    pub description: String,
}

/// Archetypes are loaded from persisted catalog data at startup, never
/// embedded from external files at compile time.
static ARCHETYPES: OnceLock<Vec<CompanyArchetype>> = OnceLock::new();

pub fn install_archetypes(catalogue: Vec<CompanyArchetype>) {
    let _ = ARCHETYPES.set(catalogue);
}

pub fn archetype_catalogue() -> Vec<CompanyArchetype> {
    ARCHETYPES.get().cloned().unwrap_or_default()
}
