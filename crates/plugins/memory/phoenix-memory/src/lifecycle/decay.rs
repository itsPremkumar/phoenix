use crate::service::MemoryItem;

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

pub fn decay_factor(item: &MemoryItem, daily_rate: f64) -> f64 {
    if !daily_rate.is_finite() || daily_rate <= 0.0 {
        return 1.0;
    }
    let rate = daily_rate * (1.0 - 0.5 * item.affect.intensity());
    if rate <= 0.0 {
        return 1.0;
    }
    let days = days_since(anchor_of(item));
    (-rate * days).exp().clamp(0.0, 1.0)
}

fn anchor_of(item: &MemoryItem) -> &str {
    item.last_reinforced_at
        .as_deref()
        .or(item.accessed_at.as_deref())
        .unwrap_or(item.created_at.as_str())
}

fn days_since(timestamp: &str) -> f64 {
    let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(timestamp) else {
        return 0.0;
    };
    let age = chrono::Utc::now().signed_duration_since(parsed.with_timezone(&chrono::Utc));
    age.num_seconds().max(0) as f64 / 86_400.0
}

pub fn decayed_salience(item: &MemoryItem) -> f64 {
    let rate = daily_decay_rate(item.memory_type);
    item.salience.clamp(0.0, 1.0) * decay_factor(item, rate)
}

pub fn decayed_importance(item: &MemoryItem) -> f64 {
    let rate = daily_decay_rate(item.memory_type);
    item.importance.clamp(0.0, 1.0) * decay_factor(item, rate)
}
