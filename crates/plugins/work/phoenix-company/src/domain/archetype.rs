//! Company Archetypes and Blueprint Catalog matching Alpha.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyArchetype {
    pub archetype: String,
    pub display_name: String,
    pub description: String,
}

pub fn archetype_catalogue() -> Vec<CompanyArchetype> {
    vec![
        CompanyArchetype {
            archetype: "software_agency".into(),
            display_name: "Software Engineering Agency".into(),
            description: "Full-stack development shop with frontend, backend, QA, and security specialists.".into(),
        },
        CompanyArchetype {
            archetype: "research_lab".into(),
            display_name: "Autonomous Research Lab".into(),
            description: "Deep research, hypothesis synthesis, scientific verification, and citation analysis.".into(),
        },
        CompanyArchetype {
            archetype: "customer_support".into(),
            display_name: "Customer Operations & Support".into(),
            description: "Ticket triaging, customer care, escalation loops, and knowledge-base curation.".into(),
        },
        CompanyArchetype {
            archetype: "content_studio".into(),
            display_name: "Creative Content Studio".into(),
            description: "Multimodal content generation, technical writing, design, and editorial workflows.".into(),
        },
    ]
}
