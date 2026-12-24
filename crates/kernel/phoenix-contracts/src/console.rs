use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsoleStats {
    pub runs: u64,
    pub threads: u64,
    #[serde(default)]
    pub agents: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_agents_reason: Option<String>,
    pub tokens: u64,
    #[serde(default)]
    pub total_cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsoleRun {
    pub run_id: String,
    pub thread_id: String,
    #[serde(default)]
    pub thread_title: Option<String>,
    pub status: String,
    #[serde(default)]
    pub model: Option<String>,
    pub tokens: u64,
    #[serde(default)]
    pub cost: Option<f64>,
    pub created_at: String,
}

pub const CURRENCY: &str = "USD";

#[expect(
    clippy::unnecessary_wraps,
    reason = "public API; dropping Option ripples to phoenix-api-execution and is tracked as a follow-up"
)]
#[must_use]
pub fn cost_in_currency(cost_micros: i64) -> Option<f64> {
    if cost_micros == 0 {
        return Some(0.0);
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "micros to f64 has no checked conversion; i64 to f64 is lossy by definition"
    )]
    let amount = cost_micros as f64 / 1_000_000.0;
    Some(amount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cost_in_micros_reads_as_the_console_s_currency() {
        assert_eq!(cost_in_currency(0), Some(0.0));
        assert_eq!(cost_in_currency(1_500_000), Some(1.5));
        assert_eq!(cost_in_currency(250), Some(0.00025));
    }

    #[test]
    fn an_unreadable_roster_is_absent_with_its_reason() {
        let stats = ConsoleStats {
            runs: 3,
            threads: 2,
            agents: None,
            total_agents_reason: Some("the roster could not be read".to_string()),
            tokens: 10,
            total_cost: None,
            currency: None,
        };
        let value = serde_json::to_value(&stats).unwrap();
        assert!(value["agents"].is_null());
        assert_eq!(value["total_agents_reason"], "the roster could not be read");
        assert!(value["total_cost"].is_null());
    }

    #[test]
    fn a_measured_roster_is_a_number() {
        let stats = ConsoleStats {
            agents: Some(4),
            ..ConsoleStats::default()
        };
        let value = serde_json::to_value(&stats).unwrap();
        assert_eq!(value["agents"], 4);
    }
}
