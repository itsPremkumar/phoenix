//! Forgetting: how a memory fades when it is not used.
//!
//! Ebbinghaus's forgetting curve is the reason a memory system needs a decay at all:
//! a record that never fades is a log, not a memory. But the interesting part is not
//! the curve — it is *what* the curve is anchored on.
//!
//! Phoenix anchors the decay on the last time the record was **used**, not the last
//! time it was written. A memory the agent keeps reaching for stays sharp; a memory
//! nobody touches fades. Reinforcement is therefore the mechanism that keeps a
//! memory alive, and forgetting is what happens in its absence.
//!
//! Two records fade at different rates. A strongly felt one — a failed deployment, a
//! user's frustration — fades more slowly than a flat one, because its arousal is
//! itself evidence that it mattered. And a type with a zero decay rate never fades at
//! all: the standing profile is always current by construction.

use crate::service::MemoryItem;

/// The default decay rate per day, by memory type.
pub fn daily_decay_rate(memory_type: crate::types::MemoryType) -> f64 {
    use crate::types::MemoryType;
    match memory_type {
        MemoryType::Sensory | MemoryType::Working => 0.5,
        MemoryType::ShortTerm => 0.2,
        MemoryType::Conversational => 0.1,
        MemoryType::Event => 0.05,
        MemoryType::Episodic | MemoryType::Reflective => 0.02,
        MemoryType::Summary => 0.01,
        MemoryType::Goal | MemoryType::Task | MemoryType::Prospective => 0.01,
        MemoryType::Semantic
        | MemoryType::Procedural
        | MemoryType::LongTerm
        | MemoryType::Knowledge
        | MemoryType::Temporal
        | MemoryType::Preference
        | MemoryType::Project
        | MemoryType::Workspace
        | MemoryType::Agent
        | MemoryType::Shared
        | MemoryType::Note
        | MemoryType::Declarative => 0.005,
        MemoryType::Parametric => 0.0,
    }
}

/// The fraction of the record's salience that survives, in `[0, 1]`.
///
/// A record that was used an hour ago keeps all of its salience. A record nobody has
/// touched for a year keeps a fraction of it, and a record with a zero decay rate
/// keeps all of it forever.
pub fn decay_factor(item: &MemoryItem, daily_rate: f64) -> f64 {
    if !daily_rate.is_finite() || daily_rate <= 0.0 {
        return 1.0;
    }
    // A strongly felt memory fades more slowly: its arousal is evidence that it
    // mattered, and a flat memory is not.
    let rate = daily_rate * (1.0 - 0.5 * item.affect.intensity());
    if rate <= 0.0 {
        return 1.0;
    }
    let days = days_since(anchor_of(item));
    // The decay is exponential: `exp(-rate * days)`. A record used once keeps its
    // salience; a record untouched for a month keeps almost none of it.
    (-rate * days).exp().clamp(0.0, 1.0)
}

/// The instant the record's decay is measured from.
fn anchor_of(item: &MemoryItem) -> &str {
    item.last_reinforced_at
        .as_deref()
        .or(item.accessed_at.as_deref())
        .unwrap_or(item.created_at.as_str())
}

/// How many days ago an RFC 3339 instant was. A malformed or future instant is zero.
fn days_since(timestamp: &str) -> f64 {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(timestamp) else {
        return 0.0;
    };
    let age = chrono::Utc::now().signed_duration_since(parsed.with_timezone(&chrono::Utc));
    age.num_seconds().max(0) as f64 / 86_400.0
}

/// The record's salience after decay.
pub fn decayed_salience(item: &MemoryItem) -> f64 {
    let rate = daily_decay_rate(item.memory_type);
    item.salience.clamp(0.0, 1.0) * decay_factor(item, rate)
}

/// The record's importance after decay.
pub fn decayed_importance(item: &MemoryItem) -> f64 {
    let rate = daily_decay_rate(item.memory_type);
    item.importance.clamp(0.0, 1.0) * decay_factor(item, rate)
}
