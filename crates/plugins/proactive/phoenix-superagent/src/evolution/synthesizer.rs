//! Autonomous Skill Synthesizer & Prompt Optimizer.
//!
//! Converts recurring successful tool call sequences and friction resolutions into
//! persistent, reusable Skill definitions (`SKILL.md`) and optimized prompt directives.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthesizedSkill {
    pub name: String,
    pub description: String,
    pub domain: String,
    pub instruction_markdown: String,
    pub required_tools: Vec<String>,
    pub source_friction_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub struct SkillSynthesizer;

impl SkillSynthesizer {
    /// Generates a structured SKILL.md specification from an observed resolution pattern.
    pub fn synthesize_skill(
        name: &str,
        description: &str,
        domain: &str,
        tools: Vec<String>,
        workflow_steps: &[&str],
        friction_id: Option<String>,
    ) -> SynthesizedSkill {
        let mut doc = String::new();
        doc.push_str(&format!(
            "---\nname: {}\ndescription: {}\ndomain: {}\n---\n\n",
            name, description, domain
        ));
        doc.push_str(&format!("# {}\n\n{}\n\n", name, description));
        doc.push_str("## Workflow Instructions\n\n");

        for (i, step) in workflow_steps.iter().enumerate() {
            doc.push_str(&format!("{}. {}\n", i + 1, step));
        }

        doc.push_str("\n## Required Capabilities\n\n");
        for t in &tools {
            doc.push_str(&format!("- `{}`\n", t));
        }

        SynthesizedSkill {
            name: name.to_string(),
            description: description.to_string(),
            domain: domain.to_string(),
            instruction_markdown: doc,
            required_tools: tools,
            source_friction_id: friction_id,
            created_at: Utc::now(),
        }
    }
}
