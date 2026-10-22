//! The console contract: the counters the operator's console shows.
//!
//! A count the server did not send is `None`, not zero. The agent roster is
//! the counter that can arrive unreadable — it comes from a scan rather than
//! from a query — so it travels with the reason it could not be read, and a
//! reader can say "not reported" instead of claiming a measured zero.

use serde::{Deserialize, Serialize};

/// The counters the console's overview shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsoleStats {
    /// The number of runs the store holds.
    pub runs: u64,
    /// The number of conversations the store holds.
    pub threads: u64,
    /// The number of agent profiles, or `None` when the roster could not be
    /// read. A failed read is not a workspace with no agents.
    #[serde(default)]
    pub agents: Option<u64>,
    /// Why the agent roster could not be read, when it could not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_agents_reason: Option<String>,
    /// The tokens the workspace consumed.
    pub tokens: u64,
    /// What the workspace cost, in the currency named below. `None` when
    /// nothing was priced — an unpriced workspace is not a free one.
    #[serde(default)]
    pub total_cost: Option<f64>,
    /// The currency `total_cost` is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// One run, as the console's list shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConsoleRun {
    pub run_id: String,
    pub thread_id: String,
    /// The conversation's title, or `None` when the run's conversation is gone.
    #[serde(default)]
    pub thread_title: Option<String>,
    /// The run's state: `running`, `completed`, `failed`, `cancelled`.
    pub status: String,
    /// The model that served the run, or `None` when the run named none.
    #[serde(default)]
    pub model: Option<String>,
    /// The tokens the run consumed, in and out.
    pub tokens: u64,
    /// What the run cost, in the currency the console names.
    #[serde(default)]
    pub cost: Option<f64>,
    pub created_at: String,
}

/// The currency the console's costs are in.
pub const CURRENCY: &str = "USD";

/// The cost of a run, given in micro-units, as the console's currency.
pub fn cost_in_currency(cost_micros: i64) -> Option<f64> {
    if cost_micros == 0 {
        return Some(0.0);
    }
    Some(cost_micros as f64 / 1_000_000.0)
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
