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
    /// An explicit operator-owned proposal for admitted requests. This is
    /// separate from the maximum: a ceiling is never used as an implicit grant.
    #[serde(default)]
    pub default_capabilities: Capabilities,
    /// Operator-selected local sources. Empty defaults preserve existing
    /// startup behavior; channel transports are deliberately not configured.
    #[serde(default)]
    pub cron_sources: std::collections::BTreeMap<String, crate::engine::cron_source::CronSourceCfg>,
    #[serde(default)]
    pub fs_watch_sources: std::collections::BTreeMap<String, FsWatchRegistrationCfg>,
    #[serde(default)]
    pub prompt_sections: std::collections::HashMap<String, String>,
    /// Host runtime selection; profile/model settings do not grant capabilities.
    #[serde(default)]
    pub execution: ExecutionConfig,
    /// Opt-in references to existing Phoenix projects, not another project store.
    #[serde(default)]
    pub projects: std::collections::BTreeMap<String, ProjectConfig>,
    #[serde(default)]
    pub intelligence: IntelligenceConfig,
    /// The deployment's default scope (plan §5.D D3): the workspace/project
    /// pair stamped on every record written outside an explicitly configured
    /// project instance (`projects.*`). Defaults to the compatibility scope
    /// `local`/`local` ([`crate::project_scope::ProjectScope::local`]), so
    /// existing single-project deployments are unchanged.
    #[serde(default)]
    pub default_scope: crate::project_scope::ProjectScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct IntelligenceConfig {
    #[serde(default = "intelligence_enabled")]
    pub memory: bool,
    #[serde(default)]
    pub graph: bool,
    #[serde(default = "intelligence_enabled")]
    pub rule_beliefs: bool,
    #[serde(default = "context_budget")]
    pub context_budget_bytes: usize,
}
fn intelligence_enabled() -> bool {
    true
}
fn context_budget() -> usize {
    4096
}
impl Default for IntelligenceConfig {
    fn default() -> Self {
        Self {
            memory: true,
            graph: false,
            rule_beliefs: true,
            context_budget_bytes: context_budget(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectConfig {
    #[serde(default = "project_enabled")]
    pub enabled: bool,
    #[serde(default = "project_local")]
    pub owner_id: String,
    #[serde(default = "project_local")]
    pub workspace: String,
    #[serde(default = "project_root")]
    pub root: PathBuf,
    /// Local source instances are constructed separately for each project.
    #[serde(default)]
    pub cron_sources: std::collections::BTreeMap<String, crate::engine::cron_source::CronSourceCfg>,
    #[serde(default)]
    pub fs_watch_sources: std::collections::BTreeMap<String, FsWatchRegistrationCfg>,
    /// Parsed as the existing Policy type by host composition, before activation.
    #[serde(default)]
    pub policy: Option<serde_json::Value>,
    #[serde(default)]
    pub execution: Option<ExecutionConfig>,
    #[serde(default)]
    pub intelligence: Option<IntelligenceConfig>,
    #[serde(default)]
    pub default_capabilities: Option<Capabilities>,
    #[serde(default)]
    pub policy_max_capabilities: Option<Capabilities>,
    #[serde(default)]
    pub prompt_sections: std::collections::HashMap<String, String>,
}

fn project_enabled() -> bool {
    true
}
fn project_local() -> String {
    "local".into()
}
fn project_root() -> PathBuf {
    PathBuf::from(".")
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            owner_id: project_local(),
            workspace: project_local(),
            root: project_root(),
            cron_sources: Default::default(),
            fs_watch_sources: Default::default(),
            policy: None,
            execution: None,
            intelligence: None,
            default_capabilities: None,
            policy_max_capabilities: None,
            prompt_sections: Default::default(),
        }
    }
}

impl ProjectConfig {
    /// The workspace/project pair this project's durable records are stamped
    /// with (plan §5.D D3). The project key is the configuration map key;
    /// the workspace comes from this project's `workspace` setting.
    pub fn scope(&self, project: &str) -> crate::project_scope::ProjectScope {
        crate::project_scope::ProjectScope::new(self.workspace.clone(), project)
    }

    pub fn validate(&self, project: &str) -> Result<(), String> {
        if project.is_empty()
            || project.len() > 128
            || !project
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("project keys must be bounded canonical Phoenix project IDs".into());
        }
        let scope = self.scope(project);
        scope.validate()?;
        crate::engine::runtime::RuntimeScope {
            owner_id: self.owner_id.clone(),
            workspace: scope.workspace,
            project: scope.project,
        }
        .validate()?;
        if self.cron_sources.len() + self.fs_watch_sources.len() > 64 {
            return Err("a project may configure at most 64 source instances".into());
        }
        if let Some(execution) = &self.execution {
            execution.validate()?;
        }
        if let Some(policy) = &self.policy {
            serde_json::from_value::<crate::domain::policy::Policy>(policy.clone()).map_err(
                |_| "project policy must use the canonical Superagent policy schema".to_string(),
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExecutionConfig {
    #[serde(default)]
    pub worker_bot: Option<String>,
    #[serde(default)]
    pub role_bots: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub role_models: std::collections::BTreeMap<String, String>,
    #[serde(default = "default_require_os_sandbox")]
    pub require_os_sandbox: bool,
    #[serde(default)]
    pub completion_checks: Vec<CompletionCheck>,
}

fn default_require_os_sandbox() -> bool {
    true
}

impl Default for ExecutionConfig {
    fn default() -> Self {
        Self {
            worker_bot: None,
            role_bots: Default::default(),
            role_models: Default::default(),
            require_os_sandbox: true,
            completion_checks: Vec::new(),
        }
    }
}

/// Operator-owned independent measurements. Execution still uses the canonical
/// tool/policy/sandbox path, and absence of proof never implies completion.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompletionCheck {
    #[serde(default)]
    pub criterion: String,
    #[serde(default)]
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

impl ExecutionConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.completion_checks.len() > 16 {
            return Err("at most sixteen completion checks may be configured".into());
        }
        for reference in self
            .worker_bot
            .iter()
            .chain(self.role_bots.values())
            .chain(self.role_models.values())
        {
            if reference.trim().is_empty()
                || reference.len() > 256
                || reference.chars().any(char::is_control)
            {
                return Err("bot/model selections must contain 1..=256 non-control bytes".into());
            }
        }
        for check in &self.completion_checks {
            if check.criterion.len() > 4_000
                || check.program.trim().is_empty()
                || check.program.len() > 260
                || check.args.len() > 128
                || check.program.chars().any(char::is_control)
                || check
                    .args
                    .iter()
                    .any(|arg| arg.len() > 4096 || arg.contains('\0'))
            {
                return Err("completion checks require a bounded program and argv".into());
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsWatchRegistrationCfg {
    /// Relative to the host-approved repository root, never an arbitrary
    /// absolute directory. The activation path checks canonical containment.
    #[serde(default = "default_watch_directory")]
    pub directory: String,
    #[serde(default)]
    pub watch: crate::engine::fs_watch_source::FsWatchSourceCfg,
}
fn default_watch_directory() -> String {
    ".".into()
}
impl Default for FsWatchRegistrationCfg {
    fn default() -> Self {
        Self {
            directory: default_watch_directory(),
            watch: Default::default(),
        }
    }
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
            default_capabilities: Capabilities::default(),
            cron_sources: Default::default(),
            fs_watch_sources: Default::default(),
            prompt_sections: Default::default(),
            execution: ExecutionConfig::default(),
            projects: Default::default(),
            intelligence: Default::default(),
            default_scope: crate::project_scope::ProjectScope::default(),
        }
    }
}

impl SuperagentConfig {
    pub fn validate(&self) -> Result<(), String> {
        self.execution.validate()?;
        self.default_scope.validate()?;
        if !(512..=8192).contains(&self.intelligence.context_budget_bytes) {
            return Err("intelligence context budget must be in 512..=8192 bytes".into());
        }
        if self.projects.len() > 32 {
            return Err("at most 32 project instances may be enabled".into());
        }
        for (id, project) in &self.projects {
            project.validate(id)?;
        }
        Ok(())
    }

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
    fn runtime_configuration_is_defaulted_and_cannot_enable_unbounded_checks() {
        let execution: ExecutionConfig = serde_json::from_str("{}").unwrap();
        assert!(execution.require_os_sandbox);
        execution.validate().unwrap();
        let checks = ExecutionConfig {
            completion_checks: vec![CompletionCheck::default(); 17],
            ..Default::default()
        };
        assert!(checks.validate().is_err());
        assert!(serde_json::from_str::<ExecutionConfig>(r#"{"grant_permissions":true}"#).is_err());
    }

    #[test]
    fn project_configuration_is_opt_in_bounded_and_defaults_legacy_settings() {
        let config: SuperagentConfig = serde_json::from_str("{}").unwrap();
        assert!(config.projects.is_empty());
        let project: ProjectConfig = serde_json::from_str("{}").unwrap();
        assert!(project.enabled);
        assert_eq!(project.owner_id, "local");
        project.validate("proj-example").unwrap();
        assert!(project.validate("../another-project").is_err());
        assert!(serde_json::from_str::<ProjectConfig>(r#"{"self_grant":true}"#).is_err());
        let invalid = ProjectConfig {
            policy: Some(serde_json::json!(true)),
            ..Default::default()
        };
        assert!(invalid.validate("proj-example").is_err());
    }

    #[test]
    fn default_scope_defaults_to_the_compatibility_local_scope() {
        use crate::project_scope::ProjectScope;
        let config = SuperagentConfig::default();
        assert_eq!(config.default_scope, ProjectScope::local());
        config.validate().unwrap();

        // A stored config written before the field existed lands in local.
        let legacy: SuperagentConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.default_scope.workspace, "local");
        assert_eq!(legacy.default_scope.project, "local");

        // Per-project records are stamped with the project's workspace and
        // the configuration map key.
        let project = ProjectConfig::default();
        assert_eq!(
            project.scope("proj-alpha"),
            ProjectScope::new("local", "proj-alpha")
        );

        // An invalid deployment default is refused at validation time.
        let mut invalid = SuperagentConfig::default();
        invalid.default_scope.project = "   ".into();
        assert!(invalid.validate().is_err());

        // The lowercase-kebab convention is documented, not enforced: the
        // host's canonical project IDs (which also allow `_`) keep working.
        let mut conventional = SuperagentConfig::default();
        conventional.default_scope = ProjectScope::new("team-ws", "proj-alpha");
        assert!(conventional.default_scope.is_canonical_kebab());
        conventional.validate().unwrap();
    }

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
