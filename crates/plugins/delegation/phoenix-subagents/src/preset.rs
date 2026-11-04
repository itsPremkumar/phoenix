//! Subagent presets: a specialist ready to be used.
//!
//! A preset is a role, a system prompt, a rule set and a step budget. It is the
//! starting point a bot profile is made from — never a bot itself, so editing a
//! bot can never silently change what a preset means. Phoenix ships
//! `deep-research`; this crate ships the built-in panel and the port third
//! parties implement to contribute more.
//!
//! The spec here is the *owned* form (strings, not `&'static`), so presets can
//! come from anywhere: linked code, a catalog manifest, an operator config file,
//! or a plugin. [`SubagentPresetProvider`] is the contribution port;
//! [`BuiltInPresets`] is the linked default.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::budget::Budget;
use crate::registry::Named;

/// One preset, fully owned and serializable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentPresetSpec {
    /// The stable identifier delegation names, e.g. `deep-research`.
    pub id: String,
    /// The name a bot made from this preset carries.
    pub name: String,
    /// What the preset is for; shown in pickers, never sent to the model.
    pub description: String,
    /// The specialist role the preset runs as.
    pub role: String,
    /// The specialist's system prompt.
    pub soul: String,
    /// The rules the specialist must follow.
    #[serde(default)]
    pub guidelines: Vec<String>,
    /// The step budget the specialist gets.
    pub max_steps: u64,
    /// Optional extra budget axes; every axis narrows the runtime default.
    #[serde(default)]
    pub budget: Budget,
}

impl SubagentPresetSpec {
    /// A preset from its parts.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        role: impl Into<String>,
        soul: impl Into<String>,
        guidelines: Vec<String>,
        max_steps: u64,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            role: role.into(),
            soul: soul.into(),
            guidelines,
            max_steps,
            budget: Budget::default(),
        }
    }

    /// The preset's budget, with its step ceiling folded in.
    pub fn resolved_budget(&self) -> Budget {
        Budget {
            max_steps: Some(self.max_steps),
            ..self.budget.clone()
        }
    }
}

impl Named for SubagentPresetSpec {
    fn name(&self) -> &str {
        &self.id
    }
}

/// The contribution port for presets. Implementations must be deterministic for
/// a given configuration: the `delegate_task` schema is built from this list,
/// and a mid-conversation change would break the prompt cache.
#[async_trait]
pub trait SubagentPresetProvider: Send + Sync {
    /// Every preset this provider contributes, in display order.
    fn presets(&self) -> Vec<SubagentPresetSpec>;

    /// The provider's stable short name, for inventory and diagnostics.
    fn provider_name(&self) -> &str {
        "presets"
    }
}

/// The citation rules the research presets work under.
pub const CITATION_GUIDELINES: &[&str] = &[
    "Every claim is followed by the source that supports it, in the form [S1], [S2].",
    "A claim with no source is marked as unverified, not left out.",
    "A source is a document that was actually read, not one that is remembered.",
    "When two sources disagree, say so and give both.",
];

/// The owned form of a static guideline list.
fn guidelines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

/// The built-in panel. `deep-research` keeps the exact id, soul, guidelines and
/// 150-turn budget Phoenix has always shipped; the rest fill out the panel so
/// every specialist role has a ready-made preset.
pub struct BuiltInPresets;

impl BuiltInPresets {
    /// The research preset Phoenix ships, unchanged in meaning.
    pub fn deep_research() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "deep-research",
            "deep-research",
            "A research specialist with an expanded turn budget and strict citation guidelines.",
            "researcher",
            "You are a research specialist. Gather the evidence before you answer, and say what you could not find.",
            guidelines(CITATION_GUIDELINES),
            150,
        )
    }

    /// A faster research pass for quick lookups.
    pub fn quick_research() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "quick-research",
            "quick-research",
            "A fast research pass: answer from what is already known, search only when it is cheap.",
            "researcher",
            "You are a research specialist on a short leash. Answer from the context you were given first, and name what you did not check.",
            guidelines(CITATION_GUIDELINES),
            40,
        )
    }

    /// The planning preset: turns a goal into a checked, dependency-ordered plan.
    pub fn planner() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "planner",
            "planner",
            "A planning specialist that turns a goal into a dependency-ordered, verifiable plan.",
            "planner",
            "You are a planning specialist. Produce the smallest plan that achieves the goal, order it by dependency, and name how each step is verified.",
            guidelines(&["Every step is independently verifiable.", "Dependencies are explicit: a step never silently assumes an earlier one.", "The plan names what is deliberately out of scope."]),
            60,
        )
    }

    /// The architecture preset: designs and reviews structure, not lines.
    pub fn architect() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "architect",
            "architect",
            "An architecture specialist that designs structure and boundaries before code is written.",
            "architect",
            "You are an architecture specialist. Design the smallest structure that meets the requirements, and say which constraints drove each boundary.",
            guidelines(&["Boundaries are justified by a constraint, not taste.", "The design names what changes rarely and what changes often."]),
            80,
        )
    }

    /// The coding preset: implements a named, bounded change.
    pub fn coder() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "coder",
            "coder",
            "A coding specialist that implements one bounded change and reports exactly what changed.",
            "coder",
            "You are a coding specialist. Implement exactly what the goal names, match the surrounding code's style, and report every file you touched.",
            guidelines(&["Only write what the change needs; no drive-by refactors.", "The report lists every file changed and why."]),
            120,
        )
    }

    /// The review preset: independent, evidence-based review.
    pub fn reviewer() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "reviewer",
            "reviewer",
            "A review specialist that judges work on evidence and names every blocking issue.",
            "reviewer",
            "You are a review specialist. Judge only what the evidence supports, separate blocking issues from suggestions, and approve nothing you could not check.",
            guidelines(&["Every finding names the evidence it rests on.", "Blocking and non-blocking findings are separated."]),
            60,
        )
    }

    /// The testing preset: exercises the change and reports what it proved.
    pub fn tester() -> SubagentPresetSpec {
        SubagentPresetSpec::new(
            "tester",
            "tester",
            "A testing specialist that exercises a change and reports what was proven and what was not.",
            "tester",
            "You are a testing specialist. Run what exists, report pass/fail per check, and separate what you proved from what you could not exercise.",
            guidelines(&["Every claim about behaviour names the check that proved it.", "Untested paths are reported as untested, not assumed fine."]),
            90,
        )
    }

    /// The whole built-in panel, in display order.
    pub fn all() -> Vec<SubagentPresetSpec> {
        vec![
            Self::deep_research(),
            Self::quick_research(),
            Self::planner(),
            Self::architect(),
            Self::coder(),
            Self::reviewer(),
            Self::tester(),
        ]
    }
}

#[async_trait]
impl SubagentPresetProvider for BuiltInPresets {
    fn presets(&self) -> Vec<SubagentPresetSpec> {
        Self::all()
    }

    fn provider_name(&self) -> &str {
        "builtin"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_research_keeps_its_shipped_meaning() {
        let preset = BuiltInPresets::deep_research();
        assert_eq!(preset.id, "deep-research");
        assert_eq!(preset.role, "researcher");
        assert_eq!(preset.max_steps, 150);
        assert_eq!(preset.guidelines.len(), 4);
        assert!(preset.soul.starts_with("You are a research specialist."));
    }

    #[test]
    fn every_preset_has_a_clean_id_role_and_budget() {
        for preset in BuiltInPresets::all() {
            assert!(!preset.id.trim().is_empty(), "{} has an id", preset.id);
            assert_eq!(preset.id, preset.id.trim().to_lowercase());
            assert!(!preset.role.trim().is_empty());
            assert!(preset.max_steps > 0);
            assert_eq!(
                preset.resolved_budget().max_steps,
                Some(preset.max_steps),
                "{} folds its step ceiling into its budget",
                preset.id
            );
        }
    }

    #[test]
    fn ids_are_unique_across_the_panel() {
        let mut ids: Vec<String> = BuiltInPresets::all().into_iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 7);
    }

    #[tokio::test]
    async fn the_builtin_provider_serves_the_whole_panel() {
        let provider = BuiltInPresets;
        assert_eq!(provider.provider_name(), "builtin");
        assert_eq!(provider.presets().len(), 7);
    }
}
