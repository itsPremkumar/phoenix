//! Configuration Schema for Phoenix Superagent Plugin.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::domain::limits::SuperagentLimits;
use crate::mandate::Capabilities;
use crate::slots::{MAX_WORKERS_CEILING, MIN_WORKERS};

/// Plan §5.B B4 default for `max_workers`.
pub const DEFAULT_MAX_WORKERS: usize = 3;

/// Plan §5.C C4 default eval deadline in milliseconds: the deadline starts when
/// the candidate actually reaches the router session, never while queued.
pub const DEFAULT_EVAL_TIMEOUT_MS: i64 = 120_000;

/// The default capability ceiling applied to every mandate at accept time
/// (plan §5.A A6): deny-by-default in every dimension. The assessment can only
/// ever narrow; an empty ceiling grants nothing beyond the proposal itself.
pub fn default_policy_max_capabilities() -> Capabilities {
    Capabilities::default()
}

fn default_max_workers() -> usize {
    DEFAULT_MAX_WORKERS
}

fn default_eval_timeout_ms() -> i64 {
    DEFAULT_EVAL_TIMEOUT_MS
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SuperagentConfig {
    pub enabled: bool,
    pub repo_root: PathBuf,
    pub worktree_base_dir: PathBuf,
    pub limits: SuperagentLimits,
    pub auto_schema: bool,
    /// Maximum number of concurrently running workers (plan §5.B B4: default 3,
    /// bounds 1–16). Applied at use time via [`SuperagentConfig::clamped_max_workers`];
    /// the coordinator consumes it through `SuperagentCoordinator::with_max_workers`.
    #[serde(default = "default_max_workers")]
    pub max_workers: usize,
    /// Eval deadline in milliseconds (plan §5.C C4: an expired Eval requeues,
    /// then records `unavailable`; the deadline starts when the candidate
    /// reaches the router session, never while queued).
    #[serde(default = "default_eval_timeout_ms")]
    pub eval_timeout_ms: i64,
    /// The policy-maximum capability set every mandate is clamped against at
    /// accept time (plan §5.A A6: `Capabilities::clamp(proposed, policy_max)`).
    /// Deny-by-default: a mandate can only hold rights this ceiling grants.
    #[serde(default = "default_policy_max_capabilities")]
    pub policy_max_capabilities: Capabilities,
}

impl Default for SuperagentConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            repo_root: PathBuf::from("."),
            worktree_base_dir: PathBuf::from("data/superagent/work"),
            limits: SuperagentLimits::default(),
            auto_schema: true,
            max_workers: DEFAULT_MAX_WORKERS,
            eval_timeout_ms: DEFAULT_EVAL_TIMEOUT_MS,
            policy_max_capabilities: Capabilities::default(),
        }
    }
}

impl SuperagentConfig {
    /// `max_workers` clamped into the plan §5.B B4 bounds `1..=16`
    /// (`crate::slots::MIN_WORKERS`..=`crate::slots::MAX_WORKERS_CEILING`):
    /// `0` becomes 1 and anything above 16 is capped at 16.
    pub fn clamped_max_workers(&self) -> usize {
        self.max_workers.clamp(MIN_WORKERS, MAX_WORKERS_CEILING)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_workers_defaults_to_the_plan_value_and_clamps_at_use() {
        let config = SuperagentConfig::default();
        assert_eq!(config.max_workers, 3, "plan §5.B B4 default");
        assert_eq!(config.clamped_max_workers(), 3);

        let mut clamped = SuperagentConfig::default();
        clamped.max_workers = 0;
        assert_eq!(clamped.clamped_max_workers(), 1, "0 clamps up to the floor");
        clamped.max_workers = 99;
        assert_eq!(
            clamped.clamped_max_workers(),
            16,
            "99 clamps to the ceiling"
        );
        clamped.max_workers = 8;
        assert_eq!(clamped.clamped_max_workers(), 8, "in-bounds passes through");
    }

    #[test]
    fn eval_timeout_defaults_to_the_plan_value() {
        assert_eq!(SuperagentConfig::default().eval_timeout_ms, 120_000);
    }

    #[test]
    fn new_fields_roundtrip_from_legacy_configs_missing_them() {
        // A stored config written before the wave-2 fields existed must still
        // deserialize: every new field carries a serde default.
        let legacy: SuperagentConfig = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "repo_root": ".",
            "worktree_base_dir": "data/superagent/work",
            "limits": {
                "max_worker_slots": 4,
                "reserved_human_slots": 1,
                "foreground_shell_seconds": 5,
                "background_job_timeout_seconds": 1800,
                "prepare_timeout_seconds": 600
            },
            "auto_schema": true
        }))
        .expect("legacy config must deserialize");
        assert_eq!(legacy.max_workers, 3);
        assert_eq!(legacy.eval_timeout_ms, 120_000);
        assert_eq!(
            legacy.policy_max_capabilities,
            Capabilities::default(),
            "deny-by-default ceiling"
        );

        let full = SuperagentConfig::default();
        let back: SuperagentConfig =
            serde_json::from_value(serde_json::to_value(&full).unwrap()).unwrap();
        assert_eq!(back, full);
    }

    #[test]
    fn policy_max_capabilities_roundtrips_through_serde() {
        let mut config = SuperagentConfig::default();
        config.policy_max_capabilities = Capabilities {
            fs: vec![crate::mandate::PathSpec {
                glob: "src/**".into(),
                write: true,
            }],
            max_turns: 40,
            ..Capabilities::default()
        };
        let back: SuperagentConfig =
            serde_json::from_value(serde_json::to_value(&config).unwrap()).unwrap();
        assert_eq!(back.policy_max_capabilities.fs.len(), 1);
        assert!(back.policy_max_capabilities.fs[0].write);
        assert_eq!(back.policy_max_capabilities.max_turns, 40);
    }
}
