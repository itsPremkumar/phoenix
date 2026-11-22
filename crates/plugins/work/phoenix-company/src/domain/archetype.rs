use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyArchetype {
    pub archetype: String,
    pub display_name: String,
    pub description: String,
}

pub fn archetype_catalogue() -> Vec<CompanyArchetype> {
    match serde_json::from_str(include_str!(
        "../../../../../../seed/templates/company-archetypes.json"
    )) {
        Ok(catalogue) => catalogue,
        Err(error) => {
            tracing::error!(%error, "company archetype data is invalid");
            Vec::new()
        }
    }
}
