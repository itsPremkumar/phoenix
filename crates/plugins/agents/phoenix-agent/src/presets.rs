//! The subagent presets.
//!
//! A preset is a specialist that is ready to be used: a role, a system prompt and a
//! budget. The `deep-research` preset is the one Alpha ships — a research specialist
//! with an expanded 150-turn budget and strict citation guidelines.
//!
//! A preset is not a bot. A bot is a profile the operator owns and may change; a preset
//! is the starting point a profile is made from, and the two are kept apart so that
//! editing a bot never silently changes what a preset means.

use serde_json::{json, Value};

/// A subagent preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubagentPreset {
    /// The preset's identifier, as the delegation names it.
    pub id: &'static str,
    /// The name a bot made from this preset carries.
    pub name: &'static str,
    /// What the preset is for.
    pub description: &'static str,
    /// The role the specialist takes.
    pub role: &'static str,
    /// The specialist's system prompt.
    pub soul: &'static str,
    /// The rules the specialist has to follow.
    pub guidelines: &'static [&'static str],
    /// The turn budget the specialist gets.
    pub max_steps: u64,
}

/// Plugin-facing contribution for one built-in specialist preset. The host registry owns
/// availability and lifecycle; the original static catalog remains available to compatibility
/// callers that construct an `AgentRunner` without the plugin host.
pub struct PresetExtension(pub SubagentPreset);

#[async_trait::async_trait]
impl phoenix_subagents::SubagentExtension for PresetExtension {
    fn kind(&self) -> phoenix_subagents::SubagentExtensionKind {
        phoenix_subagents::SubagentExtensionKind::Preset
    }

    fn id(&self) -> &str {
        self.0.id
    }

    fn description(&self) -> &str {
        self.0.description
    }

    fn preset_definition(&self) -> Option<phoenix_subagents::SubagentPresetDefinition> {
        Some(phoenix_subagents::SubagentPresetDefinition {
            id: self.0.id.into(),
            name: self.0.name.into(),
            description: self.0.description.into(),
            role: self.0.role.into(),
            soul: self.0.soul.into(),
            guidelines: self
                .0
                .guidelines
                .iter()
                .map(|line| (*line).into())
                .collect(),
            max_steps: self.0.max_steps,
            budget: self.0.budget(),
        })
    }
}

/// The citation guidelines the research preset works under.
const CITATION_GUIDELINES: &[&str] = &[
    "Every claim is followed by the source that supports it, in the form [S1], [S2].",
    "A claim with no source is marked as unverified, not left out.",
    "A source is a document that was actually read, not one that is remembered.",
    "When two sources disagree, say so and give both.",
];

/// The research preset: an expanded budget and strict citation guidelines.
pub const DEEP_RESEARCH: SubagentPreset = SubagentPreset {
    id: "deep-research",
    name: "deep-research",
    description: "A research specialist with an expanded turn budget and strict citation guidelines.",
    role: "researcher",
    soul: "You are a research specialist. Gather the evidence before you answer, and say what you could not find.",
    guidelines: CITATION_GUIDELINES,
    max_steps: 150,
};

/// Every preset.
pub const PRESETS: &[SubagentPreset] = &[DEEP_RESEARCH];

/// The preset with an identifier.
pub fn preset(id: &str) -> Option<&'static SubagentPreset> {
    let id = id.trim().to_lowercase();
    PRESETS.iter().find(|preset| preset.id == id)
}

impl SubagentPreset {
    /// The soul a bot made from this preset carries: the prompt and the guidelines.
    pub fn soul_text(&self) -> String {
        let mut soul = String::from(self.soul);
        soul.push_str("\n\nRules:\n");
        for guideline in self.guidelines {
            soul.push_str("- ");
            soul.push_str(guideline);
            soul.push('\n');
        }
        soul
    }

    /// The budget a bot made from this preset carries.
    ///
    /// The turn budget is the preset's own; the rest is the ordinary subagent budget,
    /// widened to match the number of turns.
    pub fn budget(&self) -> Value {
        json!({
            "max_total_tokens": 400_000,
            "max_cost_micros": 2_000_000,
            "max_steps": self.max_steps,
            "max_tool_calls": self.max_steps.saturating_mul(2),
            "max_wall_clock_secs": 3_600,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_research_preset_is_found_by_its_identifier() {
        let preset = preset("deep-research").unwrap();
        assert_eq!(preset.role, "researcher");
        assert_eq!(preset.max_steps, 150);
    }

    #[test]
    fn an_unknown_preset_is_not_found() {
        assert!(preset("nothing").is_none());
    }

    #[test]
    fn the_soul_carries_the_citation_guidelines() {
        let soul = DEEP_RESEARCH.soul_text();
        assert!(soul.contains("Rules:"));
        assert!(soul.contains("[S1], [S2]"));
    }

    #[test]
    fn the_budget_carries_the_expanded_turn_budget() {
        let budget = DEEP_RESEARCH.budget();
        assert_eq!(budget["max_steps"], json!(150));
        assert_eq!(budget["max_tool_calls"], json!(300));
    }

    #[test]
    fn plugin_contribution_preserves_the_existing_preset_contract() {
        let contribution = PresetExtension(DEEP_RESEARCH);
        let definition = phoenix_subagents::SubagentExtension::preset_definition(&contribution)
            .expect("preset contributes its public definition");
        assert_eq!(definition.id, DEEP_RESEARCH.id);
        assert_eq!(definition.role, DEEP_RESEARCH.role);
        assert_eq!(definition.soul, DEEP_RESEARCH.soul);
        assert_eq!(definition.max_steps, DEEP_RESEARCH.max_steps);
        assert_eq!(definition.guidelines.len(), DEEP_RESEARCH.guidelines.len());
        assert_eq!(definition.budget, DEEP_RESEARCH.budget());

        let registry = phoenix_subagents::SubagentExtensionRegistry::new();
        registry
            .register(std::sync::Arc::new(contribution))
            .expect("existing preset satisfies the extension contract");
        assert_eq!(
            registry
                .preset("deep-research")
                .map(|preset| preset.max_steps),
            Some(DEEP_RESEARCH.max_steps)
        );
    }
}
