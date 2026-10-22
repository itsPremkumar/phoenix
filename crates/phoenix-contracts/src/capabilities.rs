//! The capability contract: what this installation can actually do.
//!
//! A capability is one of three things, and the three are never collapsed:
//! **on**, **off**, and **not reported**. "Not reported" is the honest
//! answer to a question the server did not answer, and it is what a failed
//! read produces. A capability that is off because it was measured off is a
//! different claim from one that is off because nobody looked.

use serde::{Deserialize, Serialize};

/// One capability, and the state the server measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    /// `true` when the capability is on.
    pub enabled: bool,
}

/// The four capabilities the operator's surfaces ask about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityReport {
    /// The custom-agents API: the roster of specialist roles.
    pub agents_api: Capability,
    /// A live browser the agent drives. Phoenix has no such tool.
    pub browser_control: Capability,
    /// Tasks dispatched through an MCP server.
    pub mcp_tasks: Capability,
    /// The subagent batch worker, and whether it is running.
    pub subagent_batches: SubagentBatches,
}

/// The subagent batch worker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubagentBatches {
    /// Whether the worker is running.
    pub worker_running: bool,
    /// Whether the worker is enabled at all. A worker that is enabled but not
    /// running is a different state from one that is switched off.
    #[serde(default)]
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capability_publishes_its_state() {
        let value = serde_json::to_value(Capability { enabled: true }).unwrap();
        assert_eq!(value["enabled"], true);
    }

    #[test]
    fn the_report_publishes_the_four_capabilities() {
        let report = CapabilityReport {
            agents_api: Capability { enabled: true },
            browser_control: Capability { enabled: false },
            mcp_tasks: Capability { enabled: false },
            subagent_batches: SubagentBatches {
                worker_running: false,
                enabled: true,
            },
        };
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["agents_api"]["enabled"], true);
        assert_eq!(value["browser_control"]["enabled"], false);
        assert_eq!(value["mcp_tasks"]["enabled"], false);
        assert_eq!(value["subagent_batches"]["worker_running"], false);
    }
}
