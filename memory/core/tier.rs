use serde::{Deserialize, Serialize};

/// The five cognitive-science tiers a memory can belong to.
///
/// Mirrors `phoenix-storage::Tier` (Episodic / Semantic / Procedural /
/// Working / Prospective) so the new framework keeps vocabulary parity with
/// the existing codebase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CognitiveTier {
    /// "What happened when" — events, observations, sequences.
    Episodic,
    /// General facts, concepts, definitions, world knowledge.
    Semantic,
    /// "How to" — skills, workflows, tool strategies.
    Procedural,
    /// The active context window / scratchpad of the current turn.
    Working,
    /// Future-directed intent: reminders, scheduled follow-ups, triggers.
    Prospective,
}

impl CognitiveTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            CognitiveTier::Episodic => "episodic",
            CognitiveTier::Semantic => "semantic",
            CognitiveTier::Procedural => "procedural",
            CognitiveTier::Working => "working",
            CognitiveTier::Prospective => "prospective",
        }
    }
}
