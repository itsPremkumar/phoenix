use std::collections::BTreeMap;

use serde_json::Value;

/// Translate persisted status words into the collaboration activity vocabulary.
pub(super) fn activity_from_presence(status: &str) -> &'static str {
    match status.trim().to_ascii_lowercase().as_str() {
        "working" | "busy" | "running" => "working",
        "idle" | "online" | "ready" | "available" => "idle",
        "blocked" | "waiting" | "waiting_approval" | "paused" => "blocked",
        "unresponsive" | "stale" | "stalled" => "unresponsive",
        "crashed" | "dead" => "crashed",
        "offline" | "sleeping" | "away" => "offline",
        _ => "unknown",
    }
}

/// Map the collaboration activity vocabulary to its display tone.
pub(super) fn tone_from_activity(activity: &str) -> &'static str {
    match activity {
        "working" => "busy",
        "idle" => "ok",
        "blocked" | "unresponsive" => "warn",
        "crashed" => "bad",
        "offline" => "off",
        _ => "unknown",
    }
}

/// Return a stored health verdict while leaving non-health statuses unclassified.
pub(super) fn health_from_presence(status: &str) -> Option<&'static str> {
    match status.trim().to_ascii_lowercase().as_str() {
        "healthy" => Some("healthy"),
        "stale" => Some("stale"),
        "stalled" => Some("stalled"),
        "sleeping" => Some("sleeping"),
        "dead" => Some("dead"),
        _ => None,
    }
}

/// Parse a persisted RFC 3339 timestamp into Unix seconds.
pub(super) fn rfc3339_seconds(value: &str) -> Option<f64> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|at| at.timestamp_millis() as f64 / 1000.0)
}

/// Count an agent's activity and tone and return its activity value.
pub(super) fn record_activity_tallies(
    by_activity: &mut BTreeMap<String, usize>,
    by_tone: &mut BTreeMap<String, usize>,
    agent: &Value,
) -> String {
    let activity = agent
        .get("activity")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let tone = agent
        .get("tone")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    *by_activity.entry(activity.clone()).or_default() += 1;
    *by_tone.entry(tone).or_default() += 1;
    activity
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_tallies_keep_unknown_values_when_agent_fields_are_missing() {
        let mut by_activity = BTreeMap::new();
        let mut by_tone = BTreeMap::new();

        let activity = record_activity_tallies(&mut by_activity, &mut by_tone, &Value::Null);

        assert_eq!(activity, "unknown");
        assert_eq!(by_activity.get("unknown"), Some(&1));
        assert_eq!(by_tone.get("unknown"), Some(&1));
    }
}
