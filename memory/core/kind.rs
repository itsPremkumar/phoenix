use serde::{Deserialize, Serialize};

/// The complete catalog of memory *kinds* this framework can represent.
///
/// This is a superset of `phoenix-memory::MemoryType` (27 variants) plus the
/// additional agentic kinds identified in the project's memory analysis
/// (affective, declarative, shared, sensory, knowledge, …). Each kind maps to
/// exactly one `memory_types/<name>/` folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    // ── Timescale (Axis A) ──────────────────────────────────────────────
    Sensory,
    Working,
    ShortTerm,
    LongTerm,
    // ── Cognitive-science (Axis B) ─────────────────────────────────────
    Episodic,
    Semantic,
    Procedural,
    Prospective,
    Reflective,
    Affective,
    Declarative,
    // ── Content / function (Axis C) ────────────────────────────────────
    Conversational,
    Summary,
    Preference,
    Persona,
    Goal,
    TaskPlan,
    Belief,
    Experience,
    Project,
    Social,
    Negative,
    Spatial,
    Temporal,
    Confidence,
    Parametric,
    Event,
    Note,
    Knowledge,
    Shared,
}

impl MemoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryKind::Sensory => "sensory",
            MemoryKind::Working => "working",
            MemoryKind::ShortTerm => "short_term",
            MemoryKind::LongTerm => "long_term",
            MemoryKind::Episodic => "episodic",
            MemoryKind::Semantic => "semantic",
            MemoryKind::Procedural => "procedural",
            MemoryKind::Prospective => "prospective",
            MemoryKind::Reflective => "reflective",
            MemoryKind::Affective => "affective",
            MemoryKind::Declarative => "declarative",
            MemoryKind::Conversational => "conversational",
            MemoryKind::Summary => "summary",
            MemoryKind::Preference => "preference",
            MemoryKind::Persona => "persona",
            MemoryKind::Goal => "goal",
            MemoryKind::TaskPlan => "task_plan",
            MemoryKind::Belief => "belief",
            MemoryKind::Experience => "experience",
            MemoryKind::Project => "project",
            MemoryKind::Social => "social",
            MemoryKind::Negative => "negative",
            MemoryKind::Spatial => "spatial",
            MemoryKind::Temporal => "temporal",
            MemoryKind::Confidence => "confidence",
            MemoryKind::Parametric => "parametric",
            MemoryKind::Event => "event",
            MemoryKind::Note => "note",
            MemoryKind::Knowledge => "knowledge",
            MemoryKind::Shared => "shared",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "sensory" => MemoryKind::Sensory,
            "working" => MemoryKind::Working,
            "short_term" => MemoryKind::ShortTerm,
            "long_term" => MemoryKind::LongTerm,
            "episodic" => MemoryKind::Episodic,
            "semantic" => MemoryKind::Semantic,
            "procedural" => MemoryKind::Procedural,
            "prospective" => MemoryKind::Prospective,
            "reflective" => MemoryKind::Reflective,
            "affective" => MemoryKind::Affective,
            "declarative" => MemoryKind::Declarative,
            "conversational" => MemoryKind::Conversational,
            "summary" => MemoryKind::Summary,
            "preference" => MemoryKind::Preference,
            "persona" => MemoryKind::Persona,
            "goal" => MemoryKind::Goal,
            "task_plan" => MemoryKind::TaskPlan,
            "belief" => MemoryKind::Belief,
            "experience" => MemoryKind::Experience,
            "project" => MemoryKind::Project,
            "social" => MemoryKind::Social,
            "negative" => MemoryKind::Negative,
            "spatial" => MemoryKind::Spatial,
            "temporal" => MemoryKind::Temporal,
            "confidence" => MemoryKind::Confidence,
            "parametric" => MemoryKind::Parametric,
            "event" => MemoryKind::Event,
            "note" => MemoryKind::Note,
            "knowledge" => MemoryKind::Knowledge,
            "shared" => MemoryKind::Shared,
            _ => return None,
        })
    }
}
