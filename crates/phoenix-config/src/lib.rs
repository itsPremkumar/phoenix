//! Typed configuration with environment-aware credential resolution.
//!
//! Configuration is loaded from a single TOML file and validated eagerly. Secrets referenced
//! via `env:VAR`, `$VAR` or `file:/path` are resolved at load time so that runtime code never
//! holds raw credential strings.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use phoenix_core::{Budget, Capabilities, FallbackMode, Pricing, ProcessSandboxMode, ProviderKind};
use phoenix_hooks::HookConfig;
use phoenix_mcp::McpServerConfig;
use phoenix_plugins::PluginActivation;
use phoenix_security::Secret;

pub mod profile;

pub use profile::{
    apply_profile, builtin_profiles, AuthType, ProfileWireApi, ProviderProfile,
    ProviderProfileRegistry, BUILTIN_PROFILES,
};

/// Custom (de)serialization for credentials in config files: resolves env/file references on
/// load, redacts on save.
pub mod serde_secret {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Secret, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Secret::resolve(&raw).map_err(serde::de::Error::custom)
    }

    pub fn serialize<S: Serializer>(_value: &Secret, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("***")
    }
}

/// Optional secret field encoding for server credentials.
pub mod serde_optional_secret {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Secret>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|raw| Secret::resolve(&raw).map_err(serde::de::Error::custom))
            .transpose()
    }

    pub fn serialize<S: Serializer>(
        value: &Option<Secret>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(_) => serializer.serialize_some("***"),
            None => serializer.serialize_none(),
        }
    }
}

/// High-level Phoenix configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub database: DatabaseConfig,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub tools: ToolsConfig,
    /// Workspace-local slash command settings.
    #[serde(default)]
    pub commands: CommandsConfig,
    /// Workspace directive files used as durable agent context.
    #[serde(default)]
    pub brain: BrainConfig,
    /// Settings for Code Mode, where the model writes a program that calls the tools.
    #[serde(default)]
    pub code_mode: CodeModeSettings,
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
    /// The settings for the stateful-agent layer: memory blocks, the memory
    /// filesystem, subagents, custom commands, message search, dreaming and mods.
    ///
    /// The layer is off unless it is turned on, because it opens its own store and
    /// its own repository, and an installation that did not ask for those should
    /// not get them.
    #[serde(default)]
    pub letta: LettaConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    /// The permission posture sessions run under.
    #[serde(default)]
    pub permissions: PermissionsConfig,
    /// The cross-session messaging settings.
    #[serde(default)]
    pub messaging: MessagingConfig,
    #[serde(default)]
    pub observability: ObservabilityConfig,
    #[serde(default)]
    pub python: PythonConfig,
    #[serde(default)]
    pub orchestrator: OrchestratorConfig,
    /// Delegation v3 settings: the named backend `delegate_task` routes through, the
    /// per-backend settings blocks its providers own, and the per-child execution
    /// knobs. The shape mirrors Hermes Agent's `delegation` section.
    #[serde(default)]
    pub delegation: DelegationConfig,
    #[serde(default)]
    pub auth: AuthConfig,
    /// Skill curation and runtime mutation settings.
    #[serde(default)]
    pub skills: SkillsConfig,
    /// Background learning settings (memory review and skill curation).
    #[serde(default)]
    pub learning: LearningConfig,
    /// Settings for the self-evolution subsystem.
    ///
    /// The subsystem is off until a target is named explicitly, but its bounds are always
    /// validated: an evolution run that cannot be bounded is refused at load time rather than
    /// at run time.
    #[serde(default)]
    pub evolution: EvolutionSettings,
    /// Settings for the recursive agent harnessing subsystem.
    ///
    /// The subsystem optimises the harness around the model with the weights fixed. Its
    /// bounds are validated at load time, like the evolution subsystem's.
    #[serde(default)]
    pub harness: HarnessSettings,
    /// Settings for the automation scheduler.
    #[serde(default)]
    pub automations: AutomationsSettings,
    /// Settings for the always-on service: the supervisor that keeps the server alive.
    #[serde(default)]
    pub service: ServiceConfig,
    /// Operator-selected configuration for linked plugins. Plugin code is still statically
    /// linked; this configuration never loads arbitrary files from disk.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginActivation>,
    /// Operator-defined toolsets. A toolset names a group of tools so the model can be given
    /// a narrow view of the catalogue.
    #[serde(default)]
    pub toolsets: BTreeMap<String, ToolsetConfig>,
    /// Operator-defined provider profiles. A profile replaces the built-in of the same name.
    #[serde(default)]
    pub provider_profiles: BTreeMap<String, profile::ProviderProfileConfig>,
    /// The scheduler settings.
    #[serde(default)]
    pub scheduler: SchedulerConfig,
    /// The auxiliary model routing and credential pool settings.
    #[serde(default)]
    pub auxiliary: AuxiliarySettings,
    /// The execution environments. The shell tools run in the default one.
    #[serde(default)]
    pub environments: phoenix_environments::EnvironmentRegistry,
    /// The webhook automations: the events that start a turn without an operator present.
    #[serde(default)]
    pub webhooks: WebhooksConfig,
}

/// Workspace-local slash command catalogue settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandsConfig {
    /// Whether the slash-command catalogue is enabled.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Command definitions file, resolved relative to the Phoenix state directory.
    #[serde(default = "default_commands_path")]
    pub path: PathBuf,
}

/// Operator-owned instruction files and their prompt loading policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_brain_root")]
    pub root: PathBuf,
    #[serde(default = "default_brain_core_files")]
    pub core_files: Vec<String>,
    #[serde(default = "default_brain_contextual_files")]
    pub contextual_files: Vec<String>,
    #[serde(default = "default_brain_preamble")]
    pub preamble: String,
    #[serde(default = "default_brain_max_bytes")]
    pub max_bytes_per_file: usize,
    #[serde(default = "default_true")]
    pub seed_templates: bool,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            root: default_brain_root(),
            core_files: default_brain_core_files(),
            contextual_files: default_brain_contextual_files(),
            preamble: default_brain_preamble(),
            max_bytes_per_file: default_brain_max_bytes(),
            seed_templates: true,
        }
    }
}

impl Default for CommandsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            path: default_commands_path(),
        }
    }
}

/// An operator-defined toolset.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsetConfig {
    /// A one-line description of what the toolset is for.
    #[serde(default)]
    pub description: String,
    /// The tool names the toolset contributes.
    #[serde(default)]
    pub tools: Vec<String>,
    /// Other toolsets this one includes. Their tools are added to this one.
    #[serde(default)]
    pub includes: Vec<String>,
    /// Whether the toolset is active.
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// The auxiliary model settings.
///
/// A side task — compaction, the approval reviewer, the goal judge — is not the
/// conversation. It gets its own route, so a cheap model can answer it and a failure in it
/// cannot fail the turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuxiliarySettings {
    /// The routes to try, in order.
    #[serde(default)]
    pub routes: Vec<AuxiliaryRouteConfig>,
    /// Whether only free models may be used.
    #[serde(default)]
    pub free_only: bool,
    /// The model to use when the chain is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    /// The credential pool settings.
    #[serde(default)]
    pub credentials: CredentialSettings,
}

impl Default for AuxiliarySettings {
    fn default() -> Self {
        Self {
            routes: Vec::new(),
            free_only: false,
            fallback_model: None,
            credentials: CredentialSettings::default(),
        }
    }
}

/// One auxiliary route.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuxiliaryRouteConfig {
    /// The provider's id.
    pub provider: String,
    /// The model to ask.
    pub model: String,
    /// The provider's base URL, when it is not the configured one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

/// The credential pool settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialSettings {
    /// How long a failed credential is skipped, in seconds.
    #[serde(default = "default_credential_cooldown_seconds")]
    pub cooldown_seconds: u64,
    /// The extra keys a provider may hold, beyond the configured one.
    #[serde(default)]
    pub extra_keys: BTreeMap<String, Vec<String>>,
}

impl Default for CredentialSettings {
    fn default() -> Self {
        Self {
            cooldown_seconds: default_credential_cooldown_seconds(),
            extra_keys: BTreeMap::new(),
        }
    }
}

fn default_credential_cooldown_seconds() -> u64 {
    60
}

/// Skill curation and runtime mutation settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillsConfig {
    /// Require an explicit operator approval before a runtime skill mutation is applied.
    #[serde(default = "default_true")]
    pub write_approval: bool,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            write_approval: true,
        }
    }
}

/// Background learning settings.
///
/// The learning loop reviews completed turns for durable memories and reusable procedures.
/// It is off by default and every write it proposes needs an approval.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LearningConfig {
    /// Review completed user turns for durable memories and reusable procedures.
    #[serde(default)]
    pub background_review_enabled: bool,
    /// Require approval before background review memories affect future retrieval.
    #[serde(default = "default_true")]
    pub memory_write_approval: bool,
    /// File a turn scorecard after every reviewed turn: the self-review verdict,
    // three efficacy scores and the one improvement the next turn should attempt.
    // Off by default; it costs one auxiliary call per turn and needs a scorecard
    // repository to record into.
    #[serde(default)]
    pub scorecards_enabled: bool,
    /// Periodically archive stale, unpinned, agent-managed skills.
    #[serde(default)]
    pub curator_enabled: bool,
    /// How often the curator runs.
    #[serde(default = "default_curator_interval_hours")]
    pub curator_interval_hours: u64,
    /// After how many days an unpinned skill counts as stale.
    #[serde(default = "default_curator_stale_days")]
    pub curator_stale_after_days: u64,
    /// After how many days an unpinned skill is archived. The curator never deletes.
    #[serde(default = "default_curator_archive_days")]
    pub curator_archive_after_days: u64,
    /// How many curator backups to keep.
    #[serde(default = "default_curator_backup_keep")]
    pub curator_backup_keep: usize,
    /// How many turns pass between memory nudges. `0` disables the nudge.
    #[serde(default = "default_nudge_interval")]
    pub memory_nudge_interval: u64,
    /// How many turns pass between skill nudges. `0` disables the nudge.
    #[serde(default = "default_nudge_interval")]
    pub skill_nudge_interval: u64,
    /// The model the background review uses. Unset means the default model.
    #[serde(default)]
    pub review_model: Option<String>,
    /// How many steps a background review may take.
    #[serde(default = "default_review_max_turns")]
    pub review_max_turns: u64,
    /// Whether the curated `MEMORY.md` / `USER.md` files are injected into the prompt.
    #[serde(default = "default_true")]
    pub curated_memory_enabled: bool,
}

impl Default for LearningConfig {
    fn default() -> Self {
        Self {
            background_review_enabled: false,
            memory_write_approval: true,
            curator_enabled: false,
            curator_interval_hours: default_curator_interval_hours(),
            curator_stale_after_days: default_curator_stale_days(),
            curator_archive_after_days: default_curator_archive_days(),
            curator_backup_keep: default_curator_backup_keep(),
            memory_nudge_interval: default_nudge_interval(),
            skill_nudge_interval: default_nudge_interval(),
            review_model: None,
            review_max_turns: default_review_max_turns(),
            curated_memory_enabled: true,
            scorecards_enabled: false,
        }
    }
}

/// Settings for the automation scheduler.
///
/// The scheduler runs inside the Phoenix process. It is on by default because a schedule that
/// silently does not fire is worse than one that does, but an operator who never wants
/// scheduled work can turn it off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationsSettings {
    /// Whether the scheduler may run automations.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// How often the scheduler looks for due automations, in seconds.
    #[serde(default = "default_automations_tick_seconds")]
    pub tick_seconds: u64,
}

fn default_automations_tick_seconds() -> u64 {
    5
}

impl Default for AutomationsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            tick_seconds: default_automations_tick_seconds(),
        }
    }
}

/// What the supervisor does when the process it watches dies.
///
/// The distinction between the policies is the difference between a service that comes
/// back and a service that stays down. `Never` is for an operator who wants to decide
/// every restart by hand. `OnFailure` is for a process that exits cleanly when it has
/// nothing to do. `Always` is for an agent that must answer at any hour.
///
/// The configuration spells them `never`, `on_failure` and `always`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestartPolicy {
    /// Never restart. The service stays down until an operator starts it again.
    Never,
    /// Restart only after a failure. A clean exit is treated as a deliberate stop.
    OnFailure,
    /// Always restart, including after a clean exit.
    Always,
}

impl RestartPolicy {
    /// The stable label used in reports and in the generated service unit.
    pub fn as_str(&self) -> &'static str {
        match self {
            RestartPolicy::Never => "never",
            RestartPolicy::OnFailure => "on-failure",
            RestartPolicy::Always => "always",
        }
    }

    /// Parse the label.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "never" | "no" | "off" => Some(RestartPolicy::Never),
            "on-failure" | "on_failure" | "onfailure" | "failure" => Some(RestartPolicy::OnFailure),
            "always" | "yes" | "on" => Some(RestartPolicy::Always),
            _ => None,
        }
    }
}

impl Default for RestartPolicy {
    /// The always-on default: an agent that must answer at any hour comes back.
    fn default() -> Self {
        RestartPolicy::Always
    }
}

/// Where the service is registered with the operating system.
///
/// A per-user registration starts when the operator logs in and needs no privileges. A
/// machine-wide registration starts when the machine boots and needs an administrator to
/// install it, but it is the only kind that survives a reboot nobody is around for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceScope {
    /// A per-user registration.
    User,
    /// A machine-wide registration.
    System,
}

impl ServiceScope {
    /// The stable label used in reports and in the generated service unit.
    pub fn as_str(&self) -> &'static str {
        match self {
            ServiceScope::User => "user",
            ServiceScope::System => "system",
        }
    }

    /// Parse the label.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "user" | "per-user" | "login" => Some(ServiceScope::User),
            "system" | "machine" | "system-wide" => Some(ServiceScope::System),
            _ => None,
        }
    }
}

impl Default for ServiceScope {
    /// The default is the scope that needs no privileges to install.
    fn default() -> Self {
        ServiceScope::User
    }
}

/// Settings for the always-on service.
///
/// The service is a supervisor: it owns the Phoenix server process, restarts it when it
/// dies, probes it while it lives, and repairs the state it leaves behind. Every bound
/// here is a bound on how long the service may keep trying, because a service that
/// retries forever without telling anybody is not self-healing, it is a loop that
/// outlives the operator's attention.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    /// Whether the always-on supervisor is enabled.
    ///
    /// The supervisor is opt-in: it runs a second process, and a second process is a
    /// second thing to understand. `phoenix service install` turns it on.
    #[serde(default)]
    pub enabled: bool,
    /// Whether the registration starts the service by itself.
    ///
    /// This is the auto-start switch. It is on by default because a service that has to
    /// be started by hand after a reboot is not an always-on service.
    #[serde(default = "default_true")]
    pub autostart: bool,
    /// Where the service is registered.
    #[serde(default)]
    pub scope: ServiceScope,
    /// What the supervisor does when the process it watches dies.
    #[serde(default)]
    pub restart_policy: RestartPolicy,
    /// How many restarts are allowed inside the restart window.
    ///
    /// Reaching the bound is a crash loop, and a crash loop is reported rather than
    /// retried: the condition is surfaced to the operator instead of being hidden
    /// behind an endless restart.
    #[serde(default = "default_service_max_restarts")]
    pub max_restarts: u32,
    /// The window the restarts are counted in, in seconds.
    #[serde(default = "default_service_restart_window_seconds")]
    pub restart_window_seconds: u64,
    /// The first restart delay, in milliseconds.
    #[serde(default = "default_service_backoff_base_ms")]
    pub backoff_base_ms: u64,
    /// The longest restart delay, in milliseconds.
    #[serde(default = "default_service_backoff_max_ms")]
    pub backoff_max_ms: u64,
    /// How much the delay grows after each failure.
    #[serde(default = "default_service_backoff_multiplier")]
    pub backoff_multiplier: f64,
    /// How much of the delay is randomised, between `0.0` and `1.0`.
    ///
    /// Jitter is what keeps two instances that failed at the same moment from failing
    /// at the same moment again.
    #[serde(default = "default_service_backoff_jitter")]
    pub backoff_jitter: f64,
    /// How often the supervisor probes the server, in seconds.
    #[serde(default = "default_service_health_interval_seconds")]
    pub health_check_interval_seconds: u64,
    /// How long one probe may take, in seconds.
    #[serde(default = "default_service_health_timeout_seconds")]
    pub health_check_timeout_seconds: u64,
    /// How many probes in a row must fail before the server is restarted.
    #[serde(default = "default_service_health_failure_threshold")]
    pub health_check_failure_threshold: u32,
    /// How long the server may take to become ready before it is considered failed, in seconds.
    #[serde(default = "default_service_startup_grace_seconds")]
    pub startup_grace_seconds: u64,
    /// How long the server may take to stop before it is killed, in seconds.
    #[serde(default = "default_service_shutdown_grace_seconds")]
    pub shutdown_grace_seconds: u64,
    /// How much free disk the service insists on, in megabytes.
    ///
    /// Below this the service refuses to start, because a database that cannot be
    /// written is a service that cannot answer.
    #[serde(default = "default_service_min_free_disk_mb")]
    pub min_free_disk_mb: u64,
    /// Where the supervisor writes its logs.
    ///
    /// Empty means the log directory inside the Phoenix state directory.
    #[serde(default)]
    pub log_dir: String,
    /// How large one log file may grow before it is rotated, in bytes.
    #[serde(default = "default_service_log_max_bytes")]
    pub log_max_bytes: u64,
    /// How many rotated log files are kept.
    #[serde(default = "default_service_log_max_files")]
    pub log_max_files: u32,
    /// How often the recovery pass runs, in seconds. Zero disables the pass.
    #[serde(default = "default_service_recovery_interval_seconds")]
    pub recovery_interval_seconds: u64,
    /// How often the database is checkpointed, in seconds. Zero disables the pass.
    #[serde(default = "default_service_vacuum_interval_seconds")]
    pub vacuum_interval_seconds: u64,
}

fn default_service_max_restarts() -> u32 {
    10
}

fn default_service_restart_window_seconds() -> u64 {
    300
}

fn default_service_backoff_base_ms() -> u64 {
    1_000
}

fn default_service_backoff_max_ms() -> u64 {
    60_000
}

fn default_service_backoff_multiplier() -> f64 {
    2.0
}

fn default_service_backoff_jitter() -> f64 {
    0.5
}

fn default_service_health_interval_seconds() -> u64 {
    15
}

fn default_service_health_timeout_seconds() -> u64 {
    5
}

fn default_service_health_failure_threshold() -> u32 {
    3
}

fn default_service_startup_grace_seconds() -> u64 {
    30
}

fn default_service_shutdown_grace_seconds() -> u64 {
    30
}

fn default_service_min_free_disk_mb() -> u64 {
    512
}

fn default_service_log_max_bytes() -> u64 {
    64 * 1024 * 1024
}

fn default_service_log_max_files() -> u32 {
    10
}

fn default_service_recovery_interval_seconds() -> u64 {
    300
}

fn default_service_vacuum_interval_seconds() -> u64 {
    3_600
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            autostart: true,
            scope: ServiceScope::User,
            restart_policy: RestartPolicy::Always,
            max_restarts: default_service_max_restarts(),
            restart_window_seconds: default_service_restart_window_seconds(),
            backoff_base_ms: default_service_backoff_base_ms(),
            backoff_max_ms: default_service_backoff_max_ms(),
            backoff_multiplier: default_service_backoff_multiplier(),
            backoff_jitter: default_service_backoff_jitter(),
            health_check_interval_seconds: default_service_health_interval_seconds(),
            health_check_timeout_seconds: default_service_health_timeout_seconds(),
            health_check_failure_threshold: default_service_health_failure_threshold(),
            startup_grace_seconds: default_service_startup_grace_seconds(),
            shutdown_grace_seconds: default_service_shutdown_grace_seconds(),
            min_free_disk_mb: default_service_min_free_disk_mb(),
            log_dir: String::new(),
            log_max_bytes: default_service_log_max_bytes(),
            log_max_files: default_service_log_max_files(),
            recovery_interval_seconds: default_service_recovery_interval_seconds(),
            vacuum_interval_seconds: default_service_vacuum_interval_seconds(),
        }
    }
}

impl ServiceConfig {
    /// Validate the service bounds.
    ///
    /// Every bound is checked here, at load time, so an unbounded service is refused
    /// before it can run rather than discovered when it is looping at three in the
    /// morning.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.max_restarts > 1_000 {
            errors.push(ValidationError {
                path: "service.max_restarts".into(),
                message: "must be between 0 and 1000".into(),
            });
        }
        if !(1..=86_400).contains(&self.restart_window_seconds) {
            errors.push(ValidationError {
                path: "service.restart_window_seconds".into(),
                message: "must be between 1 and 86400 seconds".into(),
            });
        }
        if !(1..=600_000).contains(&self.backoff_base_ms) {
            errors.push(ValidationError {
                path: "service.backoff_base_ms".into(),
                message: "must be between 1 and 600000 milliseconds".into(),
            });
        }
        if !(1..=3_600_000).contains(&self.backoff_max_ms) {
            errors.push(ValidationError {
                path: "service.backoff_max_ms".into(),
                message: "must be between 1 and 3600000 milliseconds".into(),
            });
        }
        if self.backoff_max_ms < self.backoff_base_ms {
            errors.push(ValidationError {
                path: "service.backoff_max_ms".into(),
                message: "must not be smaller than service.backoff_base_ms".into(),
            });
        }
        if !(1.0..=10.0).contains(&self.backoff_multiplier) {
            errors.push(ValidationError {
                path: "service.backoff_multiplier".into(),
                message: "must be between 1.0 and 10.0".into(),
            });
        }
        if !(0.0..=1.0).contains(&self.backoff_jitter) {
            errors.push(ValidationError {
                path: "service.backoff_jitter".into(),
                message: "must be between 0.0 and 1.0".into(),
            });
        }
        if !(1..=3_600).contains(&self.health_check_interval_seconds) {
            errors.push(ValidationError {
                path: "service.health_check_interval_seconds".into(),
                message: "must be between 1 and 3600 seconds".into(),
            });
        }
        if !(1..=600).contains(&self.health_check_timeout_seconds) {
            errors.push(ValidationError {
                path: "service.health_check_timeout_seconds".into(),
                message: "must be between 1 and 600 seconds".into(),
            });
        }
        if !(1..=100).contains(&self.health_check_failure_threshold) {
            errors.push(ValidationError {
                path: "service.health_check_failure_threshold".into(),
                message: "must be between 1 and 100".into(),
            });
        }
        if self.startup_grace_seconds > 3_600 {
            errors.push(ValidationError {
                path: "service.startup_grace_seconds".into(),
                message: "must be between 0 and 3600 seconds".into(),
            });
        }
        if !(1..=600).contains(&self.shutdown_grace_seconds) {
            errors.push(ValidationError {
                path: "service.shutdown_grace_seconds".into(),
                message: "must be between 1 and 600 seconds".into(),
            });
        }
        if self.min_free_disk_mb > 1_048_576 {
            errors.push(ValidationError {
                path: "service.min_free_disk_mb".into(),
                message: "must be between 0 and 1048576 megabytes".into(),
            });
        }
        if self.log_max_bytes > 1024 * 1024 * 1024 {
            errors.push(ValidationError {
                path: "service.log_max_bytes".into(),
                message: "must be between 0 and 1073741824 bytes".into(),
            });
        }
        if self.log_max_files > 1_000 {
            errors.push(ValidationError {
                path: "service.log_max_files".into(),
                message: "must be between 0 and 1000 files".into(),
            });
        }
        if self.recovery_interval_seconds > 86_400 {
            errors.push(ValidationError {
                path: "service.recovery_interval_seconds".into(),
                message: "must be between 0 and 86400 seconds".into(),
            });
        }
        if self.vacuum_interval_seconds > 86_400 {
            errors.push(ValidationError {
                path: "service.vacuum_interval_seconds".into(),
                message: "must be between 0 and 86400 seconds".into(),
            });
        }
        errors
    }
}

/// Settings for the self-evolution subsystem.
///
/// Every field has a bound. A run that exceeds its iteration, time, token or cost budget
/// stops rather than continuing, and a promoted candidate always keeps the previous version so
/// it can be restored.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionSettings {
    /// How many optimisation iterations a run performs.
    #[serde(default = "default_evolution_iterations")]
    pub iterations: usize,
    /// How many candidates are generated per iteration.
    #[serde(default = "default_evolution_population")]
    pub population_size: usize,
    /// The model that generates candidates and writes the reflections.
    ///
    /// Empty means "use the evaluation model".
    #[serde(default)]
    pub optimizer_model: String,
    /// The model that evaluates a candidate.
    #[serde(default)]
    pub eval_model: String,
    /// The model that generates the evaluation dataset.
    ///
    /// Empty means "use the evaluation model".
    #[serde(default)]
    pub judge_model: String,

    /// The largest a skill file may be, in characters.
    #[serde(default = "default_evolution_max_skill_size")]
    pub max_skill_size: usize,
    /// The largest a tool description may be, in characters.
    #[serde(default = "default_evolution_max_tool_desc_size")]
    pub max_tool_desc_size: usize,
    /// The largest relative growth a candidate may show against the baseline, as a fraction.
    #[serde(default = "default_evolution_max_growth")]
    pub max_growth: f64,

    /// How many examples the evaluation dataset holds.
    #[serde(default = "default_evolution_dataset_size")]
    pub eval_dataset_size: usize,
    /// The fraction of examples used for training.
    #[serde(default = "default_evolution_train_ratio")]
    pub train_ratio: f64,
    /// The fraction used for validation.
    #[serde(default = "default_evolution_val_ratio")]
    pub val_ratio: f64,
    /// The fraction held out for the final comparison.
    #[serde(default = "default_evolution_holdout_ratio")]
    pub holdout_ratio: f64,

    /// The minimum improvement a candidate must show.
    #[serde(default)]
    pub min_improvement: f64,
    /// The largest regression the gate tolerates, as a fraction of the baseline.
    #[serde(default = "default_evolution_max_regression")]
    pub max_regression: f64,
    /// The number of standard deviations below which a score difference is treated as noise.
    #[serde(default)]
    pub confidence_threshold: f64,

    /// The wall-clock budget for one iteration, in seconds.
    #[serde(default = "default_evolution_iteration_timeout")]
    pub iteration_timeout_secs: u64,
    /// The wall-clock budget for one run, in seconds.
    #[serde(default = "default_evolution_run_timeout")]
    pub run_timeout_secs: u64,
    /// How many times a failed provider call is retried.
    #[serde(default = "default_evolution_max_retries")]
    pub max_retries: u32,
    /// How many evolution jobs may run at once.
    #[serde(default = "default_evolution_max_concurrent")]
    pub max_concurrent_jobs: usize,
    /// The token budget for one run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<i64>,
    /// The spending budget for one run, in micro-units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_micros: Option<i64>,

    /// Require an explicit approval before a candidate is promoted.
    ///
    /// On by default. Turning it off is only meaningful for narrowly scoped, low-risk targets;
    /// the promotion gate still refuses a candidate that fails a constraint or regresses.
    #[serde(default = "default_true")]
    pub require_approval: bool,
    /// Allow historical session transcripts to be used as evaluation examples.
    ///
    /// Off by default: private conversation history must not be used for optimization without
    /// an explicit authorization.
    #[serde(default)]
    pub allow_session_history: bool,
}

fn default_evolution_iterations() -> usize {
    10
}
fn default_evolution_population() -> usize {
    5
}
fn default_evolution_max_skill_size() -> usize {
    15_000
}
fn default_evolution_max_tool_desc_size() -> usize {
    500
}
fn default_evolution_max_growth() -> f64 {
    0.2
}
fn default_evolution_dataset_size() -> usize {
    20
}
fn default_evolution_train_ratio() -> f64 {
    0.5
}
fn default_evolution_val_ratio() -> f64 {
    0.25
}
fn default_evolution_holdout_ratio() -> f64 {
    0.25
}
fn default_evolution_max_regression() -> f64 {
    0.02
}
fn default_evolution_iteration_timeout() -> u64 {
    300
}
fn default_evolution_run_timeout() -> u64 {
    3_600
}
fn default_evolution_max_retries() -> u32 {
    2
}
fn default_evolution_max_concurrent() -> usize {
    1
}

impl Default for EvolutionSettings {
    fn default() -> Self {
        Self {
            iterations: default_evolution_iterations(),
            population_size: default_evolution_population(),
            optimizer_model: String::new(),
            eval_model: String::new(),
            judge_model: String::new(),
            max_skill_size: default_evolution_max_skill_size(),
            max_tool_desc_size: default_evolution_max_tool_desc_size(),
            max_growth: default_evolution_max_growth(),
            eval_dataset_size: default_evolution_dataset_size(),
            train_ratio: default_evolution_train_ratio(),
            val_ratio: default_evolution_val_ratio(),
            holdout_ratio: default_evolution_holdout_ratio(),
            min_improvement: 0.0,
            max_regression: default_evolution_max_regression(),
            confidence_threshold: 0.0,
            iteration_timeout_secs: default_evolution_iteration_timeout(),
            run_timeout_secs: default_evolution_run_timeout(),
            max_retries: default_evolution_max_retries(),
            max_concurrent_jobs: default_evolution_max_concurrent(),
            max_tokens: None,
            max_cost_micros: None,
            require_approval: true,
            allow_session_history: false,
        }
    }
}

/// Settings for the recursive agent harnessing subsystem.
///
/// The subsystem optimises the *harness* -- the prompts, tools, memory, skills and
/// orchestration around the model -- with the model weights fixed. The bounds here are the
/// ones the method itself imposes: `k` is the width or the depth of the recursion, and the
/// budget identity (`R = 4k` rollouts, `P = 3k` stages) follows from it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HarnessSettings {
    /// The width or the depth of the recursion. `k = 1` runs one candidate per dimension and
    /// one composition.
    pub k: usize,
    /// The recursion modes to run: `agg` (parallel) and `seq` (sequential).
    pub modes: Vec<String>,
    /// The model that proposes the harness edits and composes the final.
    /// Empty means "use the default model".
    pub proposer_model: String,
    /// The model that chooses the final output.
    /// Empty means "use the proposer model".
    pub selector_model: String,
    /// The seed that fixes the task-stream order.
    pub seed: Option<i64>,
    /// A tag that separates this run's namespace from another's.
    pub tag: String,
    /// The benchmark split to run.
    pub split: String,
    /// The only domains to run.
    pub only_domains: Vec<String>,
    /// The only tasks to run.
    pub only_tasks: Vec<String>,
    /// The largest number of tasks to run per domain.
    pub max_tasks: Option<usize>,
    /// Where the runs are written.
    pub runs_dir: String,
    /// Where the per-domain experience libraries are written.
    pub library_dir: String,
    /// The harness directory the base harness is read from.
    pub base_harness_dir: String,
    /// The task file the tasks are read from. A JSON list of task ids.
    pub tasks_file: String,
    /// The solver substrate: `phoenix`, `oc` (OpenCode) or `cx` (Codex).
    pub substrate: String,
    /// The improving-session channel: `phoenix`, `claude_cli` or `opencode`.
    pub channel: String,
    /// The OpenCode checkout, when the OpenCode substrate or channel is used.
    pub opencode_dir: String,
    /// The bun binary, when the OpenCode substrate or channel is used.
    pub bun_path: String,
    /// The Claude CLI binary, when the `claude_cli` channel is used.
    pub claude_path: String,
    /// The codex CLI binary, when the Codex substrate is used.
    pub codex_path: String,
    /// The Codex home directory. The custom provider comes from here.
    pub codex_home: String,
    /// The largest number of steps one improving session may take.
    pub max_steps: usize,
    /// The wall-clock budget of one improving session, in seconds.
    pub session_timeout_secs: u64,
    /// The largest always-on text a harness may carry, in characters.
    pub always_on_max: usize,
}

fn default_harness_k() -> usize {
    1
}
fn default_harness_modes() -> Vec<String> {
    vec!["agg".to_string()]
}
fn default_harness_split() -> String {
    "all".to_string()
}
fn default_harness_runs_dir() -> String {
    "runs/harness".to_string()
}
fn default_harness_library_dir() -> String {
    "runs/harness/library".to_string()
}
fn default_harness_base_harness_dir() -> String {
    "harness/base".to_string()
}
fn default_harness_tasks_file() -> String {
    "harness/tasks.json".to_string()
}
fn default_harness_substrate() -> String {
    "phoenix".to_string()
}
fn default_harness_channel() -> String {
    "phoenix".to_string()
}
fn default_harness_opencode_dir() -> String {
    "vendor/opencode".to_string()
}
fn default_harness_bun_path() -> String {
    "bun".to_string()
}
fn default_harness_claude_path() -> String {
    "claude".to_string()
}
fn default_harness_codex_path() -> String {
    "codex".to_string()
}
fn default_harness_codex_home() -> String {
    ".codex".to_string()
}
fn default_harness_max_steps() -> usize {
    24
}
fn default_harness_session_timeout() -> u64 {
    3_600
}
fn default_harness_always_on_max() -> usize {
    24_000
}

impl Default for HarnessSettings {
    fn default() -> Self {
        Self {
            k: default_harness_k(),
            modes: default_harness_modes(),
            proposer_model: String::new(),
            selector_model: String::new(),
            seed: None,
            tag: String::new(),
            split: default_harness_split(),
            only_domains: Vec::new(),
            only_tasks: Vec::new(),
            max_tasks: None,
            runs_dir: default_harness_runs_dir(),
            library_dir: default_harness_library_dir(),
            base_harness_dir: default_harness_base_harness_dir(),
            tasks_file: default_harness_tasks_file(),
            substrate: default_harness_substrate(),
            channel: default_harness_channel(),
            opencode_dir: default_harness_opencode_dir(),
            bun_path: default_harness_bun_path(),
            claude_path: default_harness_claude_path(),
            codex_path: default_harness_codex_path(),
            codex_home: default_harness_codex_home(),
            max_steps: default_harness_max_steps(),
            session_timeout_secs: default_harness_session_timeout(),
            always_on_max: default_harness_always_on_max(),
        }
    }
}

impl HarnessSettings {
    /// Validate the settings.
    ///
    /// The bounds are checked at load time rather than at run time, so an unbounded harnessing
    /// run is refused before it can spend anything.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if self.k < 1 {
            errors.push(ValidationError {
                path: "harness.k".to_string(),
                message: "k must be at least 1".to_string(),
            });
        }
        if self.modes.is_empty() {
            errors.push(ValidationError {
                path: "harness.modes".to_string(),
                message: "at least one recursion mode is required".to_string(),
            });
        }
        for mode in &self.modes {
            if !matches!(mode.as_str(), "agg" | "seq" | "parallel" | "sequential") {
                errors.push(ValidationError {
                    path: "harness.modes".to_string(),
                    message: format!("unknown recursion mode {mode:?}; expected agg | seq"),
                });
            }
        }
        if self.max_steps < 1 {
            errors.push(ValidationError {
                path: "harness.max_steps".to_string(),
                message: "max_steps must be at least 1".to_string(),
            });
        }
        if self.max_tasks == Some(0) {
            errors.push(ValidationError {
                path: "harness.max_tasks".to_string(),
                message: "max_tasks must be at least 1 when it is set".to_string(),
            });
        }
        if !matches!(
            self.substrate.as_str(),
            "phoenix" | "oc" | "cx" | "opencode" | "codex"
        ) {
            errors.push(ValidationError {
                path: "harness.substrate".to_string(),
                message: format!(
                    "unknown substrate {:?}; expected phoenix | oc (OpenCode) | cx (Codex)",
                    self.substrate
                ),
            });
        }
        if !matches!(self.channel.as_str(), "phoenix" | "claude_cli" | "opencode") {
            errors.push(ValidationError {
                path: "harness.channel".to_string(),
                message: format!(
                    "unknown channel {:?}; expected phoenix | claude_cli | opencode",
                    self.channel
                ),
            });
        }
        errors
    }
}

/// Identity and authorization settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    /// Require an authenticated principal for every `/api/*` route.
    ///
    /// When disabled, Phoenix runs in single-operator mode: the local static token (if any)
    /// resolves to a service principal, and there are no user accounts.
    #[serde(default)]
    pub enabled: bool,
    /// Allow self-service account registration.
    ///
    /// Off by default: the first account is created with `initialize` and further accounts are
    /// created by an owner. Turning this on exposes registration to anyone who can reach the
    /// listener.
    #[serde(default)]
    pub allow_registration: bool,
    /// Session lifetime in hours.
    #[serde(default = "default_session_ttl_hours")]
    pub session_ttl_hours: i64,
    /// Name of the browser session cookie.
    #[serde(default = "default_session_cookie")]
    pub session_cookie: String,
    /// Mark the session cookie `Secure`. Disable only for plain-HTTP local development.
    #[serde(default = "default_true")]
    pub secure_cookies: bool,
    /// Role granted to the account created by `initialize`.
    #[serde(default = "default_owner_role")]
    pub owner_role: String,
    /// Custom role grants. Each entry maps a role name to `"resource:action"` permissions.
    ///
    /// Empty means "use the built-in policy".
    #[serde(default)]
    pub roles: BTreeMap<String, Vec<String>>,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_registration: false,
            session_ttl_hours: default_session_ttl_hours(),
            session_cookie: default_session_cookie(),
            secure_cookies: true,
            owner_role: default_owner_role(),
            roles: BTreeMap::new(),
        }
    }
}

fn default_syntax_guard() -> bool {
    true
}

fn default_plan_lint() -> String {
    "warn".to_string()
}

fn default_curator_interval_hours() -> u64 {
    24
}

fn default_curator_stale_days() -> u64 {
    90
}

fn default_curator_archive_days() -> u64 {
    180
}

fn default_curator_backup_keep() -> usize {
    2
}

fn default_nudge_interval() -> u64 {
    10
}

fn default_review_max_turns() -> u64 {
    8
}
fn default_scheduler_max_parallel_jobs() -> usize {
    2
}
fn default_scheduler_catch_up_grace_seconds() -> i64 {
    120
}
fn default_scheduler_inactivity_timeout_seconds() -> i64 {
    600
}
fn default_scheduler_tick_seconds() -> u64 {
    30
}

fn default_session_ttl_hours() -> i64 {
    24
}

fn default_session_cookie() -> String {
    "phoenix_session".to_string()
}

fn default_owner_role() -> String {
    "owner".to_string()
}

/// `sandbox_network_access` defaults to `true` (Codex keeps network restricted by default;
/// Phoenix documents this divergence).
fn default_sandbox_network_access() -> bool {
    true
}

/// The generic `true` default used by boolean settings that are opt-in.
fn default_true() -> bool {
    true
}

/// Options controlling configuration discovery and loading.
#[derive(Debug, Clone, Default)]
pub struct ConfigLoadOptions {
    /// Skip on-disk configuration entirely and return built-in defaults.
    pub ignore_user_config: bool,
    /// Reject unrecognized top-level keys instead of silently ignoring them.
    pub strict: bool,
    /// `[profiles.NAME]` layer merged over the base document before deserialization.
    pub profile: Option<String>,
    /// `key=value` overrides applied after the profile merge. The value is parsed as TOML
    /// and falls back to a literal string, matching Codex's `-c` semantics.
    pub overrides: Vec<String>,
}

impl Config {
    /// Search for a configuration file and load it.
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_with_options(ConfigLoadOptions::default())
    }

    /// Load configuration with explicit discovery behavior.
    pub fn load_with_options(options: ConfigLoadOptions) -> Result<Self, ConfigError> {
        if options.ignore_user_config {
            return Ok(Config::default());
        }
        let path = Self::discover_path()?;
        let contents = std::fs::read_to_string(&path).map_err(|e| ConfigError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        if options.strict {
            Self::reject_unknown_top_level_keys(&path, &contents)?;
        }
        let mut config = Self::from_toml_layers(&path, &contents, &options)?;
        config.providers.retain(|p| p.enabled);
        let errs = config.validate();
        if !errs.is_empty() {
            return Err(ConfigError::Validation(errs));
        }
        Ok(config)
    }

    /// Deserialize a TOML document with the selected profile layer merged in and the
    /// command-line overrides applied.
    fn from_toml_layers(
        path: &std::path::Path,
        contents: &str,
        options: &ConfigLoadOptions,
    ) -> Result<Config, ConfigError> {
        let value: toml::Value =
            contents
                .parse::<toml::Value>()
                .map_err(|e| ConfigError::Parse {
                    path: path.display().to_string(),
                    message: e.to_string(),
                })?;
        let toml::Value::Table(mut table) = value else {
            return Err(ConfigError::Parse {
                path: path.display().to_string(),
                message: "the configuration root must be a table".into(),
            });
        };
        // Profiles are a loader concern; they are stripped before deserialization so the
        // rest of the system only ever sees the merged configuration.
        let profiles = match table.remove("profiles") {
            None => toml::map::Map::new(),
            Some(toml::Value::Table(profiles)) => profiles,
            Some(_) => {
                return Err(ConfigError::Parse {
                    path: path.display().to_string(),
                    message: "`profiles` must be a table of profile tables".into(),
                })
            }
        };
        let mut merged = toml::Value::Table(table);
        if let Some(name) = options.profile.as_deref() {
            if let Some(layer) = profiles.get(name) {
                merged = deep_merge(merged, layer.clone());
            } else {
                // Codex's v2 profiles live in `<home>/<name>.config.toml`; accept that file
                // when the base document has no inline `[profiles.<name>]` table.
                let layer = Self::profile_path(name)
                    .map(|path| {
                        std::fs::read_to_string(&path)
                            .map_err(|error| (path.display().to_string(), error.to_string()))
                            .and_then(|contents| {
                                contents.parse::<toml::Value>().map_err(|error| {
                                    (path.display().to_string(), error.to_string())
                                })
                            })
                    })
                    .transpose();
                match layer {
                    Ok(Some(layer)) => merged = deep_merge(merged, layer),
                    Ok(None) => {
                        let mut available: Vec<&String> = profiles.keys().collect();
                        available.sort();
                        let hint = if available.is_empty() {
                            "the file defines no [profiles.*] sections and no profile file was found"
                                .to_string()
                        } else {
                            format!(
                                "available profiles: {}",
                                available
                                    .iter()
                                    .map(|name| name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        };
                        return Err(ConfigError::Validation(vec![ValidationError {
                            path: "profiles".into(),
                            message: format!("profile `{name}` does not exist; {hint}"),
                        }]));
                    }
                    Err((path, message)) => {
                        return Err(ConfigError::Parse { path, message });
                    }
                }
            }
        }
        for raw in &options.overrides {
            apply_override(&mut merged, raw).map_err(|message| {
                ConfigError::Validation(vec![ValidationError {
                    path: "config override".into(),
                    message,
                }])
            })?;
        }
        let mut config: Config = merged.try_into().map_err(|e| ConfigError::Parse {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        // A `default_model` that names an alias is normalized to the model id the router
        // needs; an unknown name is left for `validate()` to report.
        if let Some(resolved) = config
            .default_model
            .as_deref()
            .and_then(|name| config.resolve_model_id(name))
        {
            config.default_model = Some(resolved);
        }
        Ok(config)
    }

    /// Reject top-level keys this version does not recognize. Nested sections keep their own
    /// strictness ([security] and [tools] already reject unknown fields unconditionally).
    fn reject_unknown_top_level_keys(
        path: &std::path::Path,
        contents: &str,
    ) -> Result<(), ConfigError> {
        let value: toml::Value =
            contents
                .parse::<toml::Value>()
                .map_err(|e| ConfigError::Parse {
                    path: path.display().to_string(),
                    message: e.to_string(),
                })?;
        let toml::Value::Table(table) = value else {
            return Ok(());
        };
        // Serializing a fully populated template makes the recognized key set authoritative
        // instead of a hand-maintained list that could drift from the struct definitions.
        let known = known_top_level_keys();
        let mut unknown: Vec<String> = table
            .keys()
            .filter(|key| !known.iter().any(|known_key| known_key == *key))
            .cloned()
            .collect();
        if unknown.is_empty() {
            return Ok(());
        }
        unknown.sort();
        Err(ConfigError::Validation(
            unknown
                .into_iter()
                .map(|key| ValidationError {
                    path: key,
                    message: format!(
                        "unrecognized configuration key (strict mode); recognized keys: {}",
                        known.join(", ")
                    ),
                })
                .collect(),
        ))
    }

    /// Profile files live in `$PHOENIX_HOME` (Windows: `%APPDATA%\phoenix`; Unix:
    /// `$XDG_CONFIG_HOME/phoenix` or `~/.config/phoenix`) as `<name>.config.toml`.
    fn profile_path(name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".." {
            return None;
        }
        let home = std::env::var_os("PHOENIX_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("phoenix"))
            })
            .or_else(|| {
                std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .map(|xdg| xdg.join("phoenix"))
            })
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".config").join("phoenix"))
            })?;
        let path = home.join(format!("{name}.config.toml"));
        path.is_file().then_some(path)
    }

    /// Find the configuration file this build would load.
    ///
    /// The path is public because the always-on service has to hand it to the server
    /// it supervises: a supervisor that runs from a different working directory would
    /// otherwise start a server that reads a different configuration.
    pub fn discover_path() -> Result<PathBuf, ConfigError> {
        if let Ok(env) = std::env::var("PHOENIX_CONFIG") {
            return Ok(env.into());
        }
        let mut candidates: Vec<PathBuf> = ["phoenix.toml", "config.toml", ".phoenix.toml"]
            .iter()
            .map(PathBuf::from)
            .collect();
        if let Ok(appdata) = std::env::var("APPDATA") {
            candidates.push(PathBuf::from(appdata).join("phoenix").join("config.toml"));
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            candidates.push(PathBuf::from(xdg).join("phoenix").join("config.toml"));
        } else if let Ok(home) = std::env::var("HOME") {
            candidates.push(
                PathBuf::from(home)
                    .join(".config")
                    .join("phoenix")
                    .join("config.toml"),
            );
        }
        for candidate in &candidates {
            if candidate.is_file() {
                return Ok(candidate.clone());
            }
        }
        Err(ConfigError::NotFound(candidates))
    }

    /// Validate cross-section references and security-critical settings.
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errs = Vec::new();
        // Identity settings.
        if self.auth.enabled {
            if self.auth.session_cookie.trim().is_empty() {
                errs.push(ValidationError {
                    path: "auth.session_cookie".into(),
                    message: "the session cookie name must not be empty".into(),
                });
            }
            if self.auth.session_ttl_hours < 1 {
                errs.push(ValidationError {
                    path: "auth.session_ttl_hours".into(),
                    message: "the session lifetime must be at least one hour".into(),
                });
            }
            if self.auth.owner_role.trim().is_empty() {
                errs.push(ValidationError {
                    path: "auth.owner_role".into(),
                    message: "the owner role must not be empty".into(),
                });
            }
        }
        let mut model_ids = std::collections::HashSet::new();
        let mut model_aliases = std::collections::HashSet::new();
        // Recursive agent harnessing settings. A run that cannot be bounded is refused at
        // load time, exactly like the evolution subsystem's.
        errs.extend(self.harness.validate());
        // The permission posture. An unrecognised mode name is refused rather than
        // silently falling back to the conservative one: an operator who wrote
        // `acceptEdits` and got `default` would have no way to tell.
        if let Some(raw) = self.permissions.default_mode.as_deref() {
            if phoenix_trust::SessionMode::parse(raw).is_none() {
                errs.push(ValidationError {
                    path: "permissions.default_mode".into(),
                    message: format!(
                        "`{raw}` is not a permission mode; use one of: {}",
                        phoenix_trust::SessionMode::all()
                            .iter()
                            .map(|mode| mode.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
            }
        }
        // The `auto` mode's own ceiling. An unrecognised risk level is refused rather
        // than silently falling back to the conservative one.
        if let Some(raw) = self.permissions.auto_max_risk.as_deref() {
            if phoenix_core::RiskLevel::parse(raw.trim()).is_none() {
                errs.push(ValidationError {
                    path: "permissions.auto_max_risk".into(),
                    message: format!(
                        "`{raw}` is not a risk level; use one of: read_only | mutating | \
                         destructive | external | privileged"
                    ),
                });
            }
        }
        // The cross-session messaging policy. The same rule: an unrecognised inbound
        // policy is a configuration error, not a silent change of behaviour.
        if phoenix_trust::InboundPolicy::parse(&self.messaging.cross_session_inbound).is_none() {
            errs.push(ValidationError {
                path: "messaging.cross_session_inbound".into(),
                message: "must be one of accept, ask or refuse".into(),
            });
        }
        if self.messaging.dialog_expiry_minutes == Some(0) {
            errs.push(ValidationError {
                path: "messaging.dialog_expiry_minutes".into(),
                message: "a held message must wait at least one minute".into(),
            });
        }
        // The always-on service settings. A supervisor without bounds is a loop that
        // outlives the operator, so the bounds are refused at load time.
        errs.extend(self.service.validate());
        // Tool catalogue settings. An unrecognised tool search mode is refused rather than
        // silently falling back: an operator who asked for the bridge and did not get it
        // would have no way to tell.
        if !matches!(
            self.tools.tool_search.trim(),
            "off" | "on" | "auto" | "false" | "true" | "always" | "disabled"
        ) {
            errs.push(ValidationError {
                path: "tools.tool_search".into(),
                message: "must be one of off, on or auto".into(),
            });
        }
        if self.tools.tool_search_threshold == 0 {
            errs.push(ValidationError {
                path: "tools.tool_search_threshold".into(),
                message: "must be at least one tool".into(),
            });
        }
        // Code Mode settings. An unrecognised mode is a configuration error rather than a
        // silent fallback, for the same reason: an operator who asked for `full` and got
        // `off` would have no way to tell.
        if !matches!(
            self.code_mode.mode.trim(),
            "off" | "bridge" | "full" | "false" | "true" | "disabled" | "enabled" | "replace"
        ) {
            errs.push(ValidationError {
                path: "code_mode.mode".into(),
                message: "must be one of off, bridge or full".into(),
            });
        }
        if self.code_mode.timeout_ms == 0 {
            errs.push(ValidationError {
                path: "code_mode.timeout_ms".into(),
                message: "must be greater than zero".into(),
            });
        }
        if self.code_mode.max_output_bytes == 0 {
            errs.push(ValidationError {
                path: "code_mode.max_output_bytes".into(),
                message: "must be greater than zero".into(),
            });
        }
        if self.code_mode.max_code_bytes == 0 {
            errs.push(ValidationError {
                path: "code_mode.max_code_bytes".into(),
                message: "must be greater than zero".into(),
            });
        }
        if self.code_mode.worker_slots == 0 {
            errs.push(ValidationError {
                path: "code_mode.worker_slots".into(),
                message: "must be at least one worker".into(),
            });
        }
        // A toolset selection that names a toolset nobody defines would silently produce an
        // empty catalogue, so it is a configuration error.
        let mut known_toolsets: std::collections::BTreeSet<&str> = [
            "core",
            "filesystem",
            "read",
            "write",
            "shell",
            "memory",
            "skills",
            "web",
            "research",
            "planning",
            "code",
            "orchestration",
        ]
        .into_iter()
        .collect();
        for name in self.toolsets.keys() {
            known_toolsets.insert(name.as_str());
        }
        for name in self.tools.enabled_toolsets.iter().flatten() {
            if !known_toolsets.contains(name.as_str()) {
                errs.push(ValidationError {
                    path: "tools.enabled_toolsets".into(),
                    message: format!("`{name}` is not a known toolset"),
                });
            }
        }
        for name in &self.tools.disabled_toolsets {
            if !known_toolsets.contains(name.as_str()) {
                errs.push(ValidationError {
                    path: "tools.disabled_toolsets".into(),
                    message: format!("`{name}` is not a known toolset"),
                });
            }
        }
        for (name, toolset) in &self.toolsets {
            if toolset.tools.is_empty() && toolset.includes.is_empty() {
                errs.push(ValidationError {
                    path: format!("toolsets.{name}"),
                    message: "a toolset must name at least one tool or include another toolset"
                        .into(),
                });
            }
            for included in &toolset.includes {
                if !known_toolsets.contains(included.as_str()) {
                    errs.push(ValidationError {
                        path: format!("toolsets.{name}.includes"),
                        message: format!("`{included}` is not a known toolset"),
                    });
                }
            }
        }
        // A provider that names a profile nobody defines would silently send its traffic
        // somewhere else, so the name is checked at load time.
        let profiles = self.provider_profiles();
        for provider in &self.providers {
            if let Some(name) = &provider.profile {
                if profiles.get(name).is_none() {
                    errs.push(ValidationError {
                        path: format!("providers.{}.profile", provider.id),
                        message: format!("`{name}` is not a known provider profile"),
                    });
                }
            }
        }
        // Self-evolution settings. A run that cannot be bounded is refused at load time.
        if self.evolution.iterations == 0 || self.evolution.iterations > 1_000 {
            errs.push(ValidationError {
                path: "evolution.iterations".into(),
                message: "must be between 1 and 1000".into(),
            });
        }
        if self.evolution.population_size == 0 || self.evolution.population_size > 64 {
            errs.push(ValidationError {
                path: "evolution.population_size".into(),
                message: "must be between 1 and 64".into(),
            });
        }
        if self.evolution.max_skill_size == 0 || self.evolution.max_tool_desc_size == 0 {
            errs.push(ValidationError {
                path: "evolution.max_skill_size".into(),
                message: "the size limits must be greater than zero".into(),
            });
        }
        if !(0.0..=1.0).contains(&self.evolution.max_growth) {
            errs.push(ValidationError {
                path: "evolution.max_growth".into(),
                message: "must be between 0 and 1".into(),
            });
        }
        let ratio_sum =
            self.evolution.train_ratio + self.evolution.val_ratio + self.evolution.holdout_ratio;
        if (ratio_sum - 1.0).abs() > 0.01 {
            errs.push(ValidationError {
                path: "evolution.holdout_ratio".into(),
                message: "the train, val and holdout ratios must sum to 1".into(),
            });
        }
        if self.evolution.eval_dataset_size == 0 {
            errs.push(ValidationError {
                path: "evolution.eval_dataset_size".into(),
                message: "must be greater than zero".into(),
            });
        }
        if self.evolution.max_concurrent_jobs == 0 {
            errs.push(ValidationError {
                path: "evolution.max_concurrent_jobs".into(),
                message: "must be at least one".into(),
            });
        }
        if self.evolution.max_regression < 0.0 {
            errs.push(ValidationError {
                path: "evolution.max_regression".into(),
                message: "must not be negative".into(),
            });
        }
        for m in &self.models {
            if !model_ids.insert(m.id.clone()) {
                errs.push(ValidationError {
                    path: format!("models.{}", m.id),
                    message: "duplicate model id".into(),
                });
            }
            if !self.providers.iter().any(|p| p.id == m.provider) {
                errs.push(ValidationError {
                    path: format!("models.{}", m.id),
                    message: format!("references unknown provider `{}`", m.provider),
                });
            }
            for alias in &m.aliases {
                let alias = alias.trim();
                if alias.is_empty() {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: "model aliases must not be empty".into(),
                    });
                    continue;
                }
                if self.models.iter().any(|other| other.id == alias) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("alias `{alias}` shadows a model id"),
                    });
                    continue;
                }
                if !model_aliases.insert(alias.to_string()) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("duplicate model alias `{alias}`"),
                    });
                }
            }
        }
        if let Some(ref default) = self.default_model {
            if !self.models.iter().any(|m| m.id == *default) {
                errs.push(ValidationError {
                    path: "default_model".into(),
                    message: format!("default model `{}` not found in models list", default),
                });
            }
        }
        if !(1..=100).contains(&self.agent.max_steps) {
            errs.push(ValidationError {
                path: "agent.max_steps".into(),
                message: "must be between 1 and 100".into(),
            });
        }
        if !(1..=3_600).contains(&self.agent.request_timeout_seconds) {
            errs.push(ValidationError {
                path: "agent.request_timeout_seconds".into(),
                message: "must be between 1 and 3600 seconds".into(),
            });
        }
        if self.agent.max_consecutive_tool_errors > 20 {
            errs.push(ValidationError {
                path: "agent.max_consecutive_tool_errors".into(),
                message: "must be between 0 and 20".into(),
            });
        }
        for provider in &self.providers {
            if provider.retry_base_delay_ms == 0 || provider.retry_base_delay_ms > 300_000 {
                errs.push(ValidationError {
                    path: format!("providers.{}.retry_base_delay_ms", provider.id),
                    message: "must be between 1 and 300000 milliseconds".into(),
                });
            }
            if provider.retry_max_delay_ms < provider.retry_base_delay_ms
                || provider.retry_max_delay_ms > 3_600_000
            {
                errs.push(ValidationError {
                    path: format!("providers.{}.retry_max_delay_ms", provider.id),
                    message: "must be at least the base delay and at most one hour".into(),
                });
            }
            if provider.max_retries > 12 {
                errs.push(ValidationError {
                    path: format!("providers.{}.max_retries", provider.id),
                    message: "must be between 0 and 12".into(),
                });
            }
        }
        for model in &self.models {
            let mode = model
                .fallback_mode
                .unwrap_or(if model.fallbacks.is_empty() {
                    FallbackMode::Disabled
                } else {
                    FallbackMode::Configured
                });
            if mode == FallbackMode::Configured && model.fallbacks.is_empty() {
                errs.push(ValidationError {
                    path: format!("models.{}.fallbacks", model.id),
                    message: "fallback_mode is `configured` but no fallbacks are listed".into(),
                });
            }
            for fallback in &model.fallbacks {
                if fallback == &model.id {
                    errs.push(ValidationError {
                        path: format!("models.{}.fallbacks", model.id),
                        message: "a model cannot fall back to itself".into(),
                    });
                } else if !self.models.iter().any(|other| &other.id == fallback) {
                    errs.push(ValidationError {
                        path: format!("models.{}.fallbacks", model.id),
                        message: format!("unknown fallback model `{fallback}`"),
                    });
                }
            }
        }
        if self.providers.is_empty() {
            errs.push(ValidationError {
                path: "providers".into(),
                message: "at least one enabled provider is required".into(),
            });
        }
        if self.server.api_token.as_ref().is_some_and(Secret::is_empty) {
            errs.push(ValidationError {
                path: "server.api_token".into(),
                message: "must not be empty when configured".into(),
            });
        }
        if !(1..=128).contains(&self.orchestrator.max_concurrency) {
            errs.push(ValidationError {
                path: "orchestrator.max_concurrency".into(),
                message: "must be between 1 and 128".into(),
            });
        }
        match self.orchestrator.collaboration.as_str() {
            "single" | "pair" | "swarm" => {}
            other => errs.push(ValidationError {
                path: "orchestrator.collaboration".into(),
                message: format!(
                    "unknown collaboration mode `{other}`; expected single, pair or swarm"
                ),
            }),
        }
        if self.orchestrator.max_delegation_depth > 4 {
            errs.push(ValidationError {
                path: "orchestrator.max_delegation_depth".into(),
                message: "must be between 0 and 4".into(),
            });
        }
        let backend = self.delegation.configured_backend();
        if !is_valid_delegation_backend_name(backend) {
            errs.push(ValidationError {
                path: "delegation.backend".into(),
                message: format!(
                    "backend name `{backend}` must match {DELEGATION_BACKEND_NAME_PATTERN}"
                ),
            });
        }
        for name in self.delegation.backends.keys() {
            if !is_valid_delegation_backend_name(name) {
                errs.push(ValidationError {
                    path: format!("delegation.backends.{name}"),
                    message: format!(
                        "backend name `{name}` must match {DELEGATION_BACKEND_NAME_PATTERN}"
                    ),
                });
            }
        }
        let effort = self.delegation.reasoning_effort.trim();
        if !effort.is_empty()
            && !matches!(
                effort,
                "none" | "false" | "disabled"
                    | "minimal"
                    | "low"
                    | "medium"
                    | "high"
                    | "xhigh"
                    | "max"
                    | "ultra"
            )
        {
            errs.push(ValidationError {
                path: "delegation.reasoning_effort".into(),
                message: "must be one of none, minimal, low, medium, high, xhigh, max, ultra"
                    .into(),
            });
        }
        if self.delegation.max_iterations == 0 {
            errs.push(ValidationError {
                path: "delegation.max_iterations".into(),
                message: "must be at least 1".into(),
            });
        }
        if self.delegation.max_summary_chars == 0 {
            errs.push(ValidationError {
                path: "delegation.max_summary_chars".into(),
                message: "must be at least 1".into(),
            });
        }
        if matches!(self.delegation.child_timeout_seconds, 1..=29) {
            errs.push(ValidationError {
                path: "delegation.child_timeout_seconds".into(),
                message: "must be 0 (disabled) or at least 30 seconds".into(),
            });
        }
        if !(1..=128).contains(&self.delegation.max_concurrent_children) {
            errs.push(ValidationError {
                path: "delegation.max_concurrent_children".into(),
                message: "must be between 1 and 128".into(),
            });
        }
        if self.delegation.max_spawn_depth > 4 {
            errs.push(ValidationError {
                path: "delegation.max_spawn_depth".into(),
                message: "must be between 0 and 4".into(),
            });
        }
        // A malformed MCP cost table is a configuration error, never a silent
        // pass: the metering would quietly not gate.
        for server in &self.tools.mcp_servers {
            if let Err(error) = phoenix_mcp::costs::CostPolicy::parse(
                server.tool_costs.as_ref(),
                server.spend_limit,
                server.cost_unit.as_deref(),
            ) {
                errs.push(ValidationError {
                    path: format!("tools.mcp_servers.{}", server.id),
                    message: error,
                });
            }
        }
        for root in &self.security.workspace_roots {
            if !root.is_dir() {
                errs.push(ValidationError {
                    path: "security.workspace_roots".into(),
                    message: format!(
                        "workspace root `{}` does not exist or is not a directory",
                        root.display()
                    ),
                });
            }
        }
        if self.memory.retention_days > 36_500 {
            errs.push(ValidationError {
                path: "memory.retention_days".into(),
                message: "must not exceed 36500 days".into(),
            });
        }
        if !self.security.max_auto_risk.trim().is_empty()
            && phoenix_core::RiskLevel::parse(self.security.max_auto_risk.trim()).is_none()
        {
            errs.push(ValidationError {
                path: "security.max_auto_risk".into(),
                message: "must be one of read_only, mutating, destructive, external, privileged"
                    .into(),
            });
        }
        if self.security.allow_shell && self.tools.shell_allowlist.is_empty() {
            errs.push(ValidationError {
                path: "tools.shell_allowlist".into(),
                message: "must list at least one executable when security.allow_shell is enabled"
                    .into(),
            });
        }
        if self.security.allow_shell
            && self.security.process_sandbox == ProcessSandboxMode::Disabled
        {
            errs.push(ValidationError {
                path: "security.process_sandbox".into(),
                message:
                    "must be `trusted_local` (reduced-trust local execution) or `os_enforced` \
                     (requires a detected platform backend); disable the shell or pick a mode"
                        .into(),
            });
        }
        if self.security.allow_shell
            && self.security.process_sandbox == ProcessSandboxMode::OsEnforced
        {
            let capability = phoenix_sandbox::detect();
            if !capability.available {
                errs.push(ValidationError {
                    path: "security.process_sandbox".into(),
                    message: format!(
                        "os_enforced was requested but the {} backend is not available: {}",
                        capability.backend.name(),
                        capability
                            .reason
                            .unwrap_or_else(|| "no reason reported".into())
                    ),
                });
            }
        }
        if !self.security.sandbox_allowed_hosts.is_empty() {
            if let Err(error) =
                phoenix_sandbox::proxy::HostMatcher::new(&self.security.sandbox_allowed_hosts)
            {
                errs.push(ValidationError {
                    path: "security.sandbox_allowed_hosts".into(),
                    message: error,
                });
            }
        }
        let mut allowlist = std::collections::HashSet::new();
        for command in &self.tools.shell_allowlist {
            let trimmed = command.trim();
            if trimmed.is_empty()
                || trimmed.len() > 260
                || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
                || trimmed.contains(['/', '\\'])
            {
                errs.push(ValidationError {
                    path: "tools.shell_allowlist".into(),
                    message: format!(
                        "entries must be bare executable names (no paths or whitespace); `{command}` is invalid"
                    ),
                });
                continue;
            }
            if !allowlist.insert(trimmed.to_ascii_lowercase()) {
                errs.push(ValidationError {
                    path: "tools.shell_allowlist".into(),
                    message: format!("duplicate executable `{command}`"),
                });
            }
        }
        if !(1..=8).contains(&self.memory.retrieval_limit) {
            errs.push(ValidationError {
                path: "memory.retrieval_limit".into(),
                message: "must be between 1 and 8".into(),
            });
        }
        if !(512..=8192).contains(&self.memory.context_budget_bytes) {
            errs.push(ValidationError {
                path: "memory.context_budget_bytes".into(),
                message: "must be between 512 and 8192 bytes".into(),
            });
        }
        if !(256..=8192).contains(&self.memory.parametric_budget_bytes) {
            errs.push(ValidationError {
                path: "memory.parametric_budget_bytes".into(),
                message: "must be between 256 and 8192 bytes".into(),
            });
        }
        if !(0..=4096).contains(&self.memory.preference_budget_bytes) {
            errs.push(ValidationError {
                path: "memory.preference_budget_bytes".into(),
                message: "must be between 0 and 4096 bytes".into(),
            });
        }
        if self.memory.consolidation_interval_hours > 24 * 365 {
            errs.push(ValidationError {
                path: "memory.consolidation_interval_hours".into(),
                message: "must not exceed 8760 hours".into(),
            });
        }
        if self.memory.max_items_per_type > 100_000 {
            errs.push(ValidationError {
                path: "memory.max_items_per_type".into(),
                message: "must not exceed 100000 items per type".into(),
            });
        }
        errs
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
    /// Optional HTTP bearer token. Prefer `env:NAME` or `file:/path` over a literal.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "serde_optional_secret::deserialize",
        serialize_with = "serde_optional_secret::serialize"
    )]
    pub api_token: Option<Secret>,
    #[serde(default)]
    pub cors_origins: Vec<String>,
}

/// The recognized top-level configuration keys, derived from the struct definitions so the
/// list can never drift from the schema.
fn known_top_level_keys() -> Vec<String> {
    let template = Config {
        default_model: Some(String::new()),
        ..Config::default()
    };
    let mut known: Vec<String> = serde_json::to_value(&template)
        .ok()
        .and_then(|value| {
            value
                .as_object()
                .map(|object| object.keys().cloned().collect::<Vec<_>>())
        })
        .unwrap_or_default();
    // `[profiles.*]` is consumed by the loader before deserialization.
    known.push("profiles".to_string());
    known.sort();
    known.dedup();
    known
}

/// Recursively merge `layer` over `base`: tables merge key-wise, every other value replaces.
fn deep_merge(base: toml::Value, layer: toml::Value) -> toml::Value {
    match (base, layer) {
        (toml::Value::Table(mut base), toml::Value::Table(layer)) => {
            for (key, value) in layer {
                let merged = match base.remove(&key) {
                    Some(existing) => deep_merge(existing, value),
                    None => value,
                };
                base.insert(key, merged);
            }
            toml::Value::Table(base)
        }
        (_, layer) => layer,
    }
}

/// Parse one override value the way Codex's `-c` does: as a TOML literal, falling back to a
/// literal string (with optional surrounding quotes stripped).
fn parse_override_value(raw: &str) -> toml::Value {
    let wrapped = format!("x = {raw}");
    if let Ok(toml::Value::Table(table)) = wrapped.parse::<toml::Value>() {
        if let Some(value) = table.get("x") {
            return value.clone();
        }
    }
    toml::Value::String(raw.trim_matches(|c| c == '"' || c == '\'').to_string())
}

/// Apply one `key=value` override onto the document tree, rejecting unknown top-level keys
/// and paths that walk through non-table values.
fn apply_override(root: &mut toml::Value, raw: &str) -> Result<(), String> {
    let (key, value) = raw
        .split_once('=')
        .ok_or_else(|| format!("override `{raw}` is missing `=`; expected key=value"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(format!("override `{raw}` has an empty key"));
    }
    let unknown_path = || {
        let mut known = known_top_level_keys();
        for key in root
            .as_table()
            .map(|table| table.keys().cloned().collect::<Vec<String>>())
            .unwrap_or_default()
        {
            if !known.contains(&key) {
                known.push(key);
            }
        }
        known.sort();
        format!(
            "unknown configuration key `{key}`; recognized top-level keys: {}",
            known.join(", ")
        )
    };
    let segments: Vec<&str> = key.split('.').map(str::trim).collect();
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(format!("override `{raw}` has an empty path segment"));
    }
    // The first segment must be a known configuration key: either one the schema defines or
    // one the document already carries.
    let known = known_top_level_keys();
    let present = root
        .as_table()
        .map(|table| table.contains_key(segments[0]))
        .unwrap_or(false);
    if !present && !known.iter().any(|candidate| candidate == segments[0]) {
        return Err(unknown_path());
    }
    let mut cursor = &*root;
    for (index, segment) in segments.iter().enumerate().take(segments.len() - 1) {
        match cursor.as_table().and_then(|table| table.get(*segment)) {
            Some(value) if value.is_table() => cursor = value,
            Some(_) => {
                return Err(format!(
                    "`{key}` cannot be set: `{}` is not a table",
                    segments[..=index].join(".")
                ))
            }
            None => break,
        }
    }
    let mut nested = parse_override_value(value.trim());
    // Wrap the value in its parent tables, innermost first, so `a.b.c` becomes
    // `{a: {b: {c: value}}}`; the deep merge then folds it into the document.
    for segment in segments.iter().rev() {
        let mut table = toml::map::Map::new();
        table.insert((*segment).to_string(), nested);
        nested = toml::Value::Table(table);
    }
    *root = deep_merge(root.clone(), nested);
    Ok(())
}
/// Local provider presets used by `--oss`/`--local-provider` (Codex uses the same defaults).
pub const OLLAMA_ID: &str = "ollama";
/// Keyless Ollama OpenAI-compatible endpoint.
pub const OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
/// Codex's default OSS model for Ollama.
pub const OLLAMA_DEFAULT_MODEL: &str = "gpt-oss:20b";
/// LM Studio provider id.
pub const LMSTUDIO_ID: &str = "lmstudio";
/// Keyless LM Studio OpenAI-compatible endpoint.
pub const LMSTUDIO_BASE_URL: &str = "http://127.0.0.1:1234/v1";
/// Codex's default OSS model for LM Studio.
pub const LMSTUDIO_DEFAULT_MODEL: &str = "openai/gpt-oss-20b";

impl Config {
    /// The provider profile catalogue: the built-in profiles with the operator's own
    /// layered over them.
    ///
    /// An operator's profile replaces the built-in of the same name, so a local gateway is
    /// described exactly like a hosted provider.
    pub fn provider_profiles(&self) -> ProviderProfileRegistry {
        let mut registry = ProviderProfileRegistry::builtin();
        for profile in self.provider_profiles.values() {
            registry.register(profile.clone());
        }
        registry
    }

    /// Apply the provider profiles to the configured providers.
    ///
    /// A provider that names a profile takes its base URL and wire protocol from it, unless
    /// the operator set those explicitly. A provider that names a profile nobody defines is
    /// a configuration error: a silent fallback would send the operator's traffic to the
    /// wrong place.
    pub fn resolve_providers(&self) -> Result<Vec<ProviderConfig>, String> {
        let registry = self.provider_profiles();
        let mut resolved = Vec::with_capacity(self.providers.len());
        for provider in &self.providers {
            let mut provider = provider.clone();
            if let Some(name) = &provider.profile {
                let profile = registry
                    .get(name)
                    .ok_or_else(|| format!("`{name}` is not a known provider profile"))?;
                apply_profile(&mut provider, profile)?;
            }
            resolved.push(provider);
        }
        Ok(resolved)
    }

    /// Resolve a model name to a configured model id, accepting ids and aliases.
    pub fn resolve_model_id(&self, name: &str) -> Option<String> {
        if self.models.iter().any(|model| model.id == name) {
            return Some(name.to_string());
        }
        self.models
            .iter()
            .find(|model| model.aliases.iter().any(|alias| alias == name))
            .map(|model| model.id.clone())
    }

    /// Ensure the named local provider and its default OSS model exist, returning the model id.
    pub fn apply_local_provider(&mut self, provider: &str) -> Result<String, ConfigError> {
        let (id, base_url, default_model, kind) = match provider {
            OLLAMA_ID => (
                OLLAMA_ID,
                OLLAMA_BASE_URL,
                OLLAMA_DEFAULT_MODEL,
                ProviderKind::Ollama,
            ),
            LMSTUDIO_ID => (
                LMSTUDIO_ID,
                LMSTUDIO_BASE_URL,
                LMSTUDIO_DEFAULT_MODEL,
                ProviderKind::OpenAiCompatible,
            ),
            other => {
                return Err(ConfigError::Validation(vec![ValidationError {
                    path: "--local-provider".into(),
                    message: format!(
                    "unknown local provider `{other}`; expected `{OLLAMA_ID}` or `{LMSTUDIO_ID}`"
                ),
                }]))
            }
        };
        if let Some(provider) = self.providers.iter_mut().find(|entry| entry.id == id) {
            provider.enabled = true;
            if provider.base_url.trim().is_empty() {
                provider.base_url = base_url.to_string();
            }
            provider.kind = kind;
        } else {
            self.providers.push(ProviderConfig {
                id: id.to_string(),
                enabled: true,
                kind,
                base_url: base_url.to_string(),
                ..ProviderConfig::default()
            });
        }
        let model_id = self.ensure_local_model(id, default_model)?;
        if self.default_model.is_none() {
            self.default_model = Some(model_id.clone());
        }
        Ok(model_id)
    }

    /// Ensure `<provider>/<model>` exists, returning the model id `-m` should use.
    pub fn ensure_local_model(
        &mut self,
        provider: &str,
        model: &str,
    ) -> Result<String, ConfigError> {
        if !self.providers.iter().any(|entry| entry.id == provider) {
            return Err(ConfigError::Validation(vec![ValidationError {
                path: "--local-provider".into(),
                message: format!("provider `{provider}` is not configured"),
            }]));
        }
        let prefix = format!("{provider}/");
        let (id, bare) = match model.strip_prefix(prefix.as_str()) {
            Some(bare) => (model.to_string(), bare.to_string()),
            None => (format!("{provider}/{model}"), model.to_string()),
        };
        if !self.models.iter().any(|entry| entry.id == id) {
            self.models.push(ModelConfig {
                id: id.clone(),
                provider: provider.to_string(),
                model: bare.clone(),
                display_name: bare,
                ..ModelConfig::default()
            });
        }
        Ok(id)
    }
}

fn default_bind() -> String {
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    8181
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
            api_token: None,
            cors_origins: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    /// The path of the SQLite file. Kept for the repositories that have not moved to
    /// the primary engine yet.
    #[serde(default = "default_database_url")]
    pub url: String,
    /// Which engine opens the database. The alpha defaults to SQLite until every
    /// enabled durable repository has a SurrealDB adapter.
    ///
    /// `sqlite` is the complete alpha store. `surreal` is available for the
    /// explicitly integrated SurrealDB paths while the rest of the application is
    /// being ported.
    #[serde(default)]
    pub engine: DatabaseEngine,
    /// The SurrealDB settings, used when the engine is `surreal`.
    #[serde(default)]
    pub surreal: SurrealDatabaseConfig,
}

/// Which engine opens the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseEngine {
    /// The SQLite file used by the complete alpha runtime.
    Sqlite,
    /// SurrealDB, for explicitly supported paths.
    Surreal,
}

impl Default for DatabaseEngine {
    fn default() -> Self {
        Self::Sqlite
    }
}

/// The SurrealDB settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SurrealDatabaseConfig {
    /// The namespace. One per installation.
    #[serde(default = "default_namespace")]
    pub namespace: String,
    /// The database inside the namespace. One per installation.
    #[serde(default = "default_surreal_database")]
    pub database: String,
    /// The user to sign in as. `root` owns the schema.
    #[serde(default)]
    pub username: Option<String>,
    /// The password to sign in with. Never written to the log.
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
    /// The directory the local datastore lives in, when Phoenix owns the data.
    ///
    /// When this is `None`, Phoenix connects to a SurrealDB server named by
    /// `endpoint` instead, and the server is the single owner of the datastore.
    #[serde(default)]
    pub path: Option<String>,
    /// The SurrealDB server, when the data is owned by a server rather than by
    /// Phoenix.
    #[serde(default)]
    pub endpoint: Option<String>,
}

fn default_namespace() -> String {
    "phoenix".into()
}

fn default_surreal_database() -> String {
    "phoenix".into()
}

impl Default for SurrealDatabaseConfig {
    fn default() -> Self {
        Self {
            namespace: default_namespace(),
            database: default_surreal_database(),
            username: None,
            password: None,
            path: None,
            endpoint: None,
        }
    }
}

fn default_database_url() -> String {
    "phoenix.db".into()
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            url: default_database_url(),
            engine: DatabaseEngine::default(),
            surreal: SurrealDatabaseConfig::default(),
        }
    }
}

/// Wire API shape used by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireApi {
    /// OpenAI `/v1/chat/completions` (default for OpenAiCompatible).
    ChatCompletions,
    /// OpenAI `/v1/responses` (Responses API).
    Responses,
}

impl Default for WireApi {
    fn default() -> Self {
        Self::ChatCompletions
    }
}

impl WireApi {
    pub fn path(&self) -> &'static str {
        match self {
            WireApi::ChatCompletions => "/v1/chat/completions",
            WireApi::Responses => "/v1/responses",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    pub kind: ProviderKind,
    /// Wire API shape: `chat_completions` (default) or `responses`. Only applies to
    /// `OpenAiCompatible` providers; other kinds have fixed shapes.
    #[serde(default)]
    pub wire_api: WireApi,
    /// The provider profile to take the base URL and the wire protocol from.
    ///
    /// A profile is a *default*: a field the operator set explicitly always wins. An
    /// operator-defined profile replaces the built-in of the same name.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub base_url: String,
    #[serde(default, with = "serde_secret")]
    pub api_key: Secret,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    /// First retry delay. The delay doubles per attempt, is capped by
    /// `retry_max_delay_ms`, and honours a provider `retry-after` hint instead.
    #[serde(default = "default_retry_base_delay_ms")]
    pub retry_base_delay_ms: u64,
    /// Upper bound for a single retry delay.
    #[serde(default = "default_retry_max_delay_ms")]
    pub retry_max_delay_ms: u64,
    /// Randomise the delay between half and the full exponential value. A `retry-after`
    /// hint is never jittered.
    #[serde(default = "default_true")]
    pub retry_jitter: bool,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    /// Whether the provider's prompt cache is enabled when supported.
    #[serde(default = "default_true")]
    pub cache_enabled: bool,
    /// Provider prompt-cache lifetime in seconds.
    #[serde(default = "default_cache_ttl_secs")]
    pub cache_ttl_secs: u32,
    /// Provider context window override, in tokens.
    #[serde(default)]
    pub context_window: Option<u32>,
    /// Provider model used for image analysis.
    #[serde(default)]
    pub vision_model: Option<String>,
    /// Provider model used for image generation.
    #[serde(default)]
    pub generation_model: Option<String>,
}

impl Default for ProviderConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            kind: ProviderKind::OpenAiCompatible,
            wire_api: WireApi::default(),
            profile: None,
            base_url: String::new(),
            api_key: Secret::new(String::new()),
            timeout_ms: default_timeout_ms(),
            max_retries: default_max_retries(),
            retry_base_delay_ms: default_retry_base_delay_ms(),
            retry_max_delay_ms: default_retry_max_delay_ms(),
            retry_jitter: true,
            headers: HashMap::new(),
            cache_enabled: true,
            cache_ttl_secs: default_cache_ttl_secs(),
            context_window: None,
            vision_model: None,
            generation_model: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelConfig {
    pub id: String,
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub display_name: String,
    /// Alternate names accepted by `-m/--model` and `default_model`.
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    #[serde(default)]
    pub pricing: Pricing,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Ordered fallback model ids.
    #[serde(default)]
    pub fallbacks: Vec<String>,
    /// Whether the ordered fallbacks may be used. Unset preserves the historical behaviour:
    /// a non-empty `fallbacks` list means `configured`, an empty one means `disabled`.
    #[serde(default)]
    pub fallback_mode: Option<FallbackMode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsConfig {
    #[serde(default)]
    pub enabled_builtins: Option<Vec<String>>,
    #[serde(default)]
    pub disabled_builtins: Vec<String>,
    #[serde(default = "default_tool_timeout_ms")]
    pub default_timeout_ms: u64,
    #[serde(default = "default_max_output_bytes")]
    pub default_max_output_bytes: usize,
    #[serde(default)]
    pub shell_allowlist: Vec<String>,
    #[serde(default)]
    pub custom_tools_dir: Option<PathBuf>,
    /// Model Context Protocol servers. Each enabled server's tools are exposed as
    /// `mcp.<server>.<tool>`.
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    /// Hooks executed around tool calls and turns.
    #[serde(default)]
    pub hooks: Vec<HookConfig>,
    /// Whether the `web_search` tool is available. It is off by default because it
    /// reaches the network.
    #[serde(default)]
    pub web_search: bool,
    /// The web search backend: `duckduckgo` (keyless) or an http(s) endpoint that returns
    /// `{"results": [{"title", "url", "snippet"}]}`.
    #[serde(default = "default_web_search_backend")]
    pub web_search_backend: String,
    /// Whether the `image_generate` tool is available. Off by default: it reaches a provider
    /// and costs money.
    #[serde(default)]
    pub image_generation: bool,
    /// The `[[models]]` id used for image generation.
    #[serde(default)]
    pub image_model: Option<String>,
    /// Whether the `vision_analyze` tool is available. Off by default: it sends the image to a
    /// provider.
    #[serde(default)]
    pub vision: bool,
    /// The `[[models]]` id used to inspect images. Defaults to the configured default model.
    #[serde(default)]
    pub vision_model: Option<String>,
    /// Whether the `text_to_speech` tool is available. Off by default: it sends text to a
    /// provider.
    #[serde(default)]
    pub tts: bool,
    /// The full text-to-speech endpoint, e.g. `https://api.openai.com/v1/audio/speech`.
    #[serde(default)]
    pub tts_endpoint: Option<String>,
    /// The text-to-speech model name.
    #[serde(default = "default_tts_model")]
    pub tts_model: String,
    /// The default text-to-speech voice.
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    /// The text-to-speech API key.
    #[serde(default)]
    pub tts_api_key: Option<phoenix_security::Secret>,
    /// Whether the `transcribe_audio` tool is available. Off by default: it sends audio to a
    /// provider.
    #[serde(default)]
    pub stt: bool,
    /// The full transcription endpoint, e.g. `https://api.openai.com/v1/audio/transcriptions`.
    #[serde(default)]
    pub stt_endpoint: Option<String>,
    /// The transcription model name.
    #[serde(default = "default_stt_model")]
    pub stt_model: String,
    /// The transcription API key.
    #[serde(default)]
    pub stt_api_key: Option<phoenix_security::Secret>,
    /// Whether the `deep_research` tool is available. Off by default: it reaches the network
    /// and spends model calls.
    #[serde(default)]
    pub deep_research: bool,
    /// The model used for the research pipeline's verification and synthesis calls. Defaults
    /// to the configured default model.
    #[serde(default)]
    pub research_model: Option<String>,
    /// Whether the keyless live web stack is available. Off by default: it reaches the
    /// network.
    ///
    /// Every source the stack reaches is free: no account, no key and no payment is
    /// needed to turn this on.
    #[serde(default)]
    pub web: bool,
    /// Whether a site may be crawled. Off by default: a crawl reads many pages.
    #[serde(default)]
    pub web_crawl: bool,
    /// Whether the web's archives may be searched. Off by default.
    #[serde(default)]
    pub web_archive: bool,
    /// Whether a page may be rendered in a local browser. Off by default: it starts a
    /// browser process.
    #[serde(default)]
    pub web_render: bool,
    /// The backends a search may use, when the operator names them.
    ///
    /// An empty list means the chain decides, which is the right default: the chain
    /// stops as soon as it has enough results, and a search that names no backend
    /// costs one round trip instead of twenty.
    #[serde(default)]
    pub web_providers: Vec<String>,
    /// How hard a search tries: `fast`, `standard` or `exhaustive`.
    #[serde(default = "default_web_search_mode")]
    pub web_search_mode: String,
    /// The base URL of a self-hosted metasearch instance.
    ///
    /// A self-hosted instance removes the rate limits the public instances impose, and
    /// it is the only way to reach a hundred engines at once.
    #[serde(default)]
    pub web_searxng_url: Option<String>,
    /// The user agent the live web stack identifies itself as.
    ///
    /// The default names Phoenix and gives a contact address, which the large public
    /// APIs require. Wikimedia in particular answers `403` to an anonymous agent.
    #[serde(default)]
    pub web_user_agent: Option<String>,
    /// The most pages one crawl may read.
    #[serde(default = "default_web_crawl_max_pages")]
    pub web_crawl_max_pages: usize,
    /// The toolsets the model may see. `None` means every toolset is active; a list narrows
    /// the catalogue to the union of the named toolsets.
    #[serde(default)]
    pub enabled_toolsets: Option<Vec<String>>,
    /// Toolsets that are inactive even when `enabled_toolsets` is unset.
    #[serde(default)]
    pub disabled_toolsets: Vec<String>,
    /// How the tool search bridge is applied: `off`, `on` or `auto`.
    ///
    /// `auto` hides the deferrable tools behind the bridge once the catalogue is larger than
    /// `tool_search_threshold`.
    #[serde(default = "default_tool_search_mode")]
    pub tool_search: String,
    /// In `auto` mode, the catalogue size at which the bridge takes over.
    #[serde(default = "default_tool_search_threshold")]
    pub tool_search_threshold: usize,
    /// The tools that may be hidden behind the bridge. An empty list means "every tool that is
    /// not core".
    #[serde(default)]
    pub tool_search_defer: Vec<String>,
    /// Offer a compact core tool set and resolve other tools on demand.
    #[serde(default)]
    pub lazy_tools: bool,
    /// Whether the `checkpoint` tool is available. Off by default: it writes refs into the
    /// workspace's repository.
    #[serde(default)]
    pub checkpoints: bool,
    /// The models the `mixture` tool asks. The tool is only offered when this list holds at
    /// least two models: a mixture of one is just a call.
    #[serde(default)]
    pub mixture_models: Vec<String>,
    /// Whether the `execute_code` tool is available. Off by default: it runs arbitrary code.
    #[serde(default)]
    pub execute_code: bool,
    /// The Python interpreter used by `execute_code`. Defaults to `python3` (`python` on
    /// Windows).
    #[serde(default)]
    pub python_program: Option<String>,
    /// The Node interpreter used by `execute_code`. Defaults to `node`.
    #[serde(default)]
    pub node_program: Option<String>,
    /// The default timeout for one `execute_code` program, in milliseconds.
    #[serde(default = "default_code_timeout_ms")]
    pub code_timeout_ms: u64,
    /// Whether the browser toolset is available. Off by default: it launches a browser
    /// process and reaches the network.
    #[serde(default)]
    pub browser: bool,
    /// An explicit Chrome/Edge executable for the browser toolset. When unset, a known
    /// location and `PATH` are searched.
    #[serde(default)]
    pub browser_program: Option<String>,
    /// Run the browser without a window. Defaults to true.
    #[serde(default = "default_browser_headless")]
    pub browser_headless: bool,
    /// How long a browser launch or command may take, in milliseconds.
    #[serde(default = "default_browser_timeout_ms")]
    pub browser_timeout_ms: u64,
    /// Allow the browser to open private and internal addresses (`localhost`,
    /// the RFC1918 ranges, `.lan`/`.internal` names). Off by default; the cloud
    /// metadata endpoints stay blocked even when this is on.
    #[serde(default)]
    pub browser_allow_private_urls: bool,
}
/// The webhook automations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhooksConfig {
    /// The shared secret the GitHub webhook verifies its payload with. The reference is
    /// resolved like every other secret: `env:NAME`, `file:/path` or a literal.
    #[serde(default)]
    pub github_secret: Option<phoenix_security::Secret>,
    /// The GitHub events that start a turn. An empty list accepts every event.
    #[serde(default)]
    pub github_events: Vec<String>,
    /// The workspace the webhook turn runs in. Defaults to the first workspace root.
    #[serde(default)]
    pub github_workspace: Option<PathBuf>,
}

impl Default for WebhooksConfig {
    fn default() -> Self {
        Self {
            github_secret: None,
            github_events: Vec::new(),
            github_workspace: None,
        }
    }
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            enabled_builtins: None,
            disabled_builtins: Vec::new(),
            default_timeout_ms: default_tool_timeout_ms(),
            default_max_output_bytes: default_max_output_bytes(),
            shell_allowlist: Vec::new(),
            custom_tools_dir: None,
            mcp_servers: Vec::new(),
            hooks: Vec::new(),
            web_search: false,
            web_search_backend: default_web_search_backend(),
            image_generation: false,
            image_model: None,
            vision: false,
            vision_model: None,
            tts: false,
            tts_endpoint: None,
            tts_model: default_tts_model(),
            tts_voice: default_tts_voice(),
            tts_api_key: None,
            stt: false,
            stt_endpoint: None,
            stt_model: default_stt_model(),
            stt_api_key: None,
            deep_research: false,
            research_model: None,
            web: false,
            web_crawl: false,
            web_archive: false,
            web_render: false,
            web_providers: Vec::new(),
            web_search_mode: default_web_search_mode(),
            web_searxng_url: None,
            web_user_agent: None,
            web_crawl_max_pages: default_web_crawl_max_pages(),
            enabled_toolsets: None,
            disabled_toolsets: Vec::new(),
            tool_search: default_tool_search_mode(),
            tool_search_threshold: default_tool_search_threshold(),
            tool_search_defer: Vec::new(),
            lazy_tools: false,
            checkpoints: false,
            mixture_models: Vec::new(),
            execute_code: false,
            python_program: None,
            node_program: None,
            code_timeout_ms: default_code_timeout_ms(),
            browser: false,
            browser_program: None,
            browser_headless: default_browser_headless(),
            browser_timeout_ms: default_browser_timeout_ms(),
            browser_allow_private_urls: false,
        }
    }
}

/// Settings for Code Mode, where the model writes a program that calls the tools.
///
/// The section is off by default. Code Mode hands the model a wider surface than a tool
/// call — a program rather than one operation — so an operator turns it on deliberately.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeModeSettings {
    /// How Code Mode is applied: `off`, `bridge` or `full`.
    ///
    /// `bridge` offers the program tool beside the ordinary tools. `full` replaces the
    /// ordinary listing with the program tool, which is where the context saving is real.
    #[serde(default = "default_code_mode_mode")]
    pub mode: String,
    /// How long one program may run, in milliseconds.
    #[serde(default = "default_code_mode_timeout_ms")]
    pub timeout_ms: u64,
    /// The largest output one program may produce, in bytes.
    #[serde(default = "default_code_mode_max_output_bytes")]
    pub max_output_bytes: usize,
    /// The largest program the model may submit, in bytes.
    #[serde(default = "default_code_mode_max_code_bytes")]
    pub max_code_bytes: usize,
    /// How many programs may run at once.
    #[serde(default = "default_code_mode_worker_slots")]
    pub worker_slots: usize,
}

impl Default for CodeModeSettings {
    fn default() -> Self {
        Self {
            mode: default_code_mode_mode(),
            timeout_ms: default_code_mode_timeout_ms(),
            max_output_bytes: default_code_mode_max_output_bytes(),
            max_code_bytes: default_code_mode_max_code_bytes(),
            worker_slots: default_code_mode_worker_slots(),
        }
    }
}

fn default_code_mode_mode() -> String {
    "off".to_string()
}

fn default_code_mode_timeout_ms() -> u64 {
    120_000
}

fn default_code_mode_max_output_bytes() -> usize {
    1024 * 1024
}

fn default_code_mode_max_code_bytes() -> usize {
    128 * 1024
}

fn default_code_mode_worker_slots() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default = "default_max_steps")]
    pub max_steps: u64,
    /// Deadline for one model request, including a streamed response. The provider client
    /// also has a transport timeout; this bound is enforced by the agent loop so a cancelled
    /// or stalled run can be classified even when the transport does not time out.
    #[serde(default = "default_agent_request_timeout_seconds")]
    pub request_timeout_seconds: u64,
    /// Stop a run after this many consecutive tool failures. `0` disables the circuit.
    #[serde(default = "default_max_consecutive_tool_errors")]
    pub max_consecutive_tool_errors: u64,
    /// Refuse a request when a required capability is `NotVerified` instead of proceeding with
    /// a warning. Explicitly `Unsupported` capabilities are always refused.
    #[serde(default)]
    pub strict_capabilities: bool,
    #[serde(default)]
    pub verifier_enabled: bool,
    /// Record Codex's `<turn_aborted>` marker in the thread when the operator interrupts a run,
    /// so the next model request learns the previous turn was interrupted.
    #[serde(default = "default_interrupt_message")]
    pub interrupt_message: bool,
    /// The sampling temperature.
    #[serde(default)]
    pub temperature: Option<f32>,
    /// The reasoning effort used for model requests: `minimal`, `low`, `medium` or `high`.
    /// Unset leaves the provider's default.
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// Resource budget enforced before every model and tool call. Unset fields are unlimited.
    #[serde(default)]
    pub budget: Budget,
    /// Compact the thread history once it grows past this many messages. The oldest turns
    /// are replaced by a persisted summary; `0` disables compaction.
    #[serde(default = "default_compaction_threshold")]
    pub compaction_threshold: usize,
    /// How many of the most recent messages survive compaction untouched.
    #[serde(default = "default_compaction_keep_recent")]
    pub compaction_keep_recent: usize,
    /// Prune old tool results in place once the thread reaches this many messages. This needs
    /// no model call and keeps the message count unchanged; `0` disables it.
    #[serde(default = "default_micro_compaction_threshold")]
    pub micro_compaction_threshold: usize,
    /// How many of the newest tool results micro-compaction never touches.
    #[serde(default = "default_micro_compaction_keep_recent")]
    pub micro_compaction_keep_recent: usize,
    /// The smallest tool result micro-compaction will prune, in bytes. A smaller result is
    /// kept because the marker would cost more than the content.
    #[serde(default = "default_micro_compaction_min_bytes")]
    pub micro_compaction_min_bytes: usize,
    /// The personality to apply: a named overlay on the system prompt.
    ///
    /// `none` (or an empty value) means no overlay. An unknown name is a configuration
    /// error, not a silent fallback.
    #[serde(default)]
    pub personality: Option<String>,
    /// Operator-defined personalities, by name. A name that matches a built-in replaces it.
    #[serde(default)]
    pub personalities: BTreeMap<String, String>,
    /// The project context file settings.
    #[serde(default)]
    pub context_files: ContextFilesConfig,
    /// The context window archive.
    #[serde(default)]
    pub context_archive: ContextArchiveConfig,
}

/// The scheduler settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulerConfig {
    /// How many scheduled jobs may run at the same time.
    #[serde(default = "default_scheduler_max_parallel_jobs")]
    pub max_parallel_jobs: usize,
    /// Whether a job that was due while the scheduler was down is run late.
    ///
    /// Off by default: running yesterday's report today is worse than not running it.
    #[serde(default)]
    pub catch_up_missed: bool,
    /// The grace period for a missed one-shot, in seconds.
    #[serde(default = "default_scheduler_catch_up_grace_seconds")]
    pub catch_up_grace_seconds: i64,
    /// How long a job may sit idle before it is considered stuck, in seconds.
    ///
    /// Zero means no limit.
    #[serde(default = "default_scheduler_inactivity_timeout_seconds")]
    pub inactivity_timeout_seconds: i64,
    /// How often the scheduler ticks, in seconds.
    #[serde(default = "default_scheduler_tick_seconds")]
    pub tick_seconds: u64,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            max_parallel_jobs: default_scheduler_max_parallel_jobs(),
            catch_up_missed: false,
            catch_up_grace_seconds: default_scheduler_catch_up_grace_seconds(),
            inactivity_timeout_seconds: default_scheduler_inactivity_timeout_seconds(),
            tick_seconds: default_scheduler_tick_seconds(),
        }
    }
}

/// The project context file settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextFilesConfig {
    /// Whether context files (`AGENTS.md`, `SOUL.md`, …) are loaded from the working
    /// directory.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The cap on the characters taken from one file.
    #[serde(default = "default_context_file_max_chars")]
    pub max_chars: usize,
    /// The cap on the characters taken from all context files together.
    #[serde(default = "default_context_files_total_max_chars")]
    pub total_max_chars: usize,
    /// How long a single read may take before the file is skipped.
    #[serde(default = "default_context_file_read_timeout_ms")]
    pub read_timeout_ms: u64,
}

impl Default for ContextFilesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_chars: default_context_file_max_chars(),
            total_max_chars: default_context_files_total_max_chars(),
            read_timeout_ms: default_context_file_read_timeout_ms(),
        }
    }
}

/// The context window archive.
///
/// Compaction shortens a conversation so the model can keep working in a window that
/// fits. The archive keeps what compaction throws away: the complete set of messages the
/// model was holding when the window filled up, the request that opened it, and the
/// account of the work it did. A task that spans ten windows can read the first one back.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextArchiveConfig {
    /// Whether the full context window is archived when the conversation is compacted.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// How many new messages must accumulate before the next window is archived.
    ///
    /// A window is a *checkpoint*, not a turn. Without this the archive would hold one
    /// near-identical window per turn, and the sequence would say nothing.
    #[serde(default = "default_context_archive_window_span")]
    pub window_span: usize,
    /// How many archived windows a thread keeps. The oldest are dropped.
    #[serde(default = "default_context_archive_max_windows")]
    pub max_windows: usize,
    /// How many of the newest windows the carried lineage names.
    ///
    /// The lineage is the model's own record of the windows that came before, so it is
    /// what lets a continuing task know what it has already done.
    #[serde(default = "default_context_archive_lineage_windows")]
    pub lineage_windows: usize,
    /// The byte budget of one archived window.
    ///
    /// A window over the budget keeps its head and its tail and drops the middle, and
    /// the row records that it was stored in part. `0` disables the bound.
    #[serde(default = "default_context_archive_max_window_bytes")]
    pub max_window_bytes: usize,
    /// Whether the model may read the archive back through the `context_history`,
    /// `context_window_read` and `context_history_search` tools.
    #[serde(default = "default_true")]
    pub retrieve_enabled: bool,
}

impl Default for ContextArchiveConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window_span: default_context_archive_window_span(),
            max_windows: default_context_archive_max_windows(),
            lineage_windows: default_context_archive_lineage_windows(),
            max_window_bytes: default_context_archive_max_window_bytes(),
            retrieve_enabled: true,
        }
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            system_prompt: None,
            max_steps: default_max_steps(),
            request_timeout_seconds: default_agent_request_timeout_seconds(),
            max_consecutive_tool_errors: default_max_consecutive_tool_errors(),
            strict_capabilities: false,
            verifier_enabled: false,
            interrupt_message: default_interrupt_message(),
            temperature: None,
            reasoning_effort: None,
            budget: Budget::default(),
            compaction_threshold: default_compaction_threshold(),
            compaction_keep_recent: default_compaction_keep_recent(),
            micro_compaction_threshold: default_micro_compaction_threshold(),
            micro_compaction_keep_recent: default_micro_compaction_keep_recent(),
            micro_compaction_min_bytes: default_micro_compaction_min_bytes(),
            personality: None,
            personalities: BTreeMap::new(),
            context_files: ContextFilesConfig::default(),
            context_archive: ContextArchiveConfig::default(),
        }
    }
}

/// The settings for the stateful-agent layer.
///
/// The layer is the part of Phoenix that gives an agent a *memory it owns* rather
/// than a memory it merely has: named blocks it can rewrite, a filesystem of
/// memories with a history, subagents with their own identity, and a background
/// pass that turns a conversation into a lesson.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaConfig {
    /// Whether the layer runs at all.
    ///
    /// It is off by default because it opens its own store and its own memory
    /// repository. An installation that did not ask for those should not get them.
    #[serde(default)]
    pub enabled: bool,
    /// Where the memory repository lives.
    ///
    /// When this is `None`, the layer uses `$PHOENIX_HOME/memory`.
    #[serde(default)]
    pub memory_root: Option<String>,
    /// The memory filesystem layout: `root_marker` or `legacy_only`.
    #[serde(default = "default_letta_memory_layout")]
    pub memory_layout: String,
    /// The constraints the memory filesystem is held to.
    #[serde(default)]
    pub memory_constraints: LettaConstraintsConfig,
    /// The dreaming settings.
    #[serde(default)]
    pub dreaming: LettaDreamingConfig,
    /// The subagent settings.
    #[serde(default)]
    pub subagents: LettaSubagentConfig,
    /// The message search settings.
    #[serde(default)]
    pub search: LettaSearchConfig,
    /// The mod settings.
    #[serde(default)]
    pub mods: LettaModsConfig,
}

impl Default for LettaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            memory_root: None,
            memory_layout: default_letta_memory_layout(),
            memory_constraints: LettaConstraintsConfig::default(),
            dreaming: LettaDreamingConfig::default(),
            subagents: LettaSubagentConfig::default(),
            search: LettaSearchConfig::default(),
            mods: LettaModsConfig::default(),
        }
    }
}

/// The default memory filesystem layout.
fn default_letta_memory_layout() -> String {
    "root_marker".to_string()
}

/// The constraints the memory filesystem is held to.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaConstraintsConfig {
    /// The deepest a memory file may sit.
    #[serde(default = "default_letta_max_depth")]
    pub max_depth: usize,
    /// The most characters one memory file may hold.
    #[serde(default = "default_letta_max_file_characters")]
    pub max_file_characters: usize,
    /// The most characters the always-resident memory may hold together.
    #[serde(default = "default_letta_max_core_characters")]
    pub max_core_memory_characters: usize,
    /// The paths the agent may not change.
    #[serde(default)]
    pub read_only_files: Vec<String>,
}

impl Default for LettaConstraintsConfig {
    fn default() -> Self {
        Self {
            max_depth: default_letta_max_depth(),
            max_file_characters: default_letta_max_file_characters(),
            max_core_memory_characters: default_letta_max_core_characters(),
            read_only_files: Vec::new(),
        }
    }
}

/// The default depth of the memory filesystem.
fn default_letta_max_depth() -> usize {
    2
}

/// The default character limit of one memory file.
fn default_letta_max_file_characters() -> usize {
    20_000
}

/// The default character limit of the always-resident memory.
fn default_letta_max_core_characters() -> usize {
    65_536
}

/// The dreaming settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaDreamingConfig {
    /// Whether dreaming runs.
    #[serde(default)]
    pub enabled: bool,
    /// What makes it run: `steps`, `compaction`, `scheduled` or `manual`.
    #[serde(default = "default_letta_dream_trigger")]
    pub trigger: String,
    /// How many assistant steps trigger a dream.
    #[serde(default = "default_letta_dream_interval")]
    pub interval_steps: u32,
    /// Whether a compaction triggers a dream.
    #[serde(default = "default_true")]
    pub on_compaction: bool,
    /// Whether a second pass reviews the proposals before they are offered.
    #[serde(default = "default_true")]
    pub review_before_apply: bool,
    /// The most proposals one run may produce.
    #[serde(default = "default_letta_max_proposals")]
    pub max_proposals: usize,
}

impl Default for LettaDreamingConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger: default_letta_dream_trigger(),
            interval_steps: default_letta_dream_interval(),
            on_compaction: true,
            review_before_apply: true,
            max_proposals: default_letta_max_proposals(),
        }
    }
}

/// The default dream trigger.
fn default_letta_dream_trigger() -> String {
    "steps".to_string()
}

/// The default dream interval, in assistant steps.
fn default_letta_dream_interval() -> u32 {
    20
}

/// The default number of proposals one dream may make.
fn default_letta_max_proposals() -> usize {
    16
}

/// The subagent settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaSubagentConfig {
    /// The most subagents that may run at once.
    #[serde(default = "default_letta_max_concurrent_subagents")]
    pub max_concurrent: usize,
    /// The most steps a subagent may take.
    #[serde(default = "default_letta_max_subagent_steps")]
    pub max_steps: u32,
    /// The most depth a chain of subagents may reach.
    #[serde(default = "default_letta_max_subagent_depth")]
    pub max_depth: u8,
    /// Whether a subagent may be started in the background.
    #[serde(default = "default_true")]
    pub background: bool,
}

impl Default for LettaSubagentConfig {
    fn default() -> Self {
        Self {
            max_concurrent: default_letta_max_concurrent_subagents(),
            max_steps: default_letta_max_subagent_steps(),
            max_depth: default_letta_max_subagent_depth(),
            background: true,
        }
    }
}

/// The default number of concurrent subagents.
fn default_letta_max_concurrent_subagents() -> usize {
    4
}

/// The default number of steps a subagent may take.
fn default_letta_max_subagent_steps() -> u32 {
    64
}

/// The default depth of a chain of subagents.
fn default_letta_max_subagent_depth() -> u8 {
    2
}

/// The message search settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaSearchConfig {
    /// Whether messages are indexed for search.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// How many results a search returns.
    #[serde(default = "default_letta_search_limit")]
    pub limit: usize,
    /// Which halves a search runs: `lexical`, `vector` or `hybrid`.
    #[serde(default = "default_letta_search_mode")]
    pub mode: String,
}

impl Default for LettaSearchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            limit: default_letta_search_limit(),
            mode: default_letta_search_mode(),
        }
    }
}

/// The default number of search results.
fn default_letta_search_limit() -> usize {
    20
}

/// The default search mode.
fn default_letta_search_mode() -> String {
    "hybrid".to_string()
}

/// The mod settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaModsConfig {
    /// Whether mods are loaded.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The capabilities a mod may hold when it names none.
    ///
    /// This is empty by default. A mod that names no capability gets no surface,
    /// because a mod that did not ask for anything should not get anything.
    #[serde(default)]
    pub allowed_capabilities: Vec<String>,
}

impl Default for LettaModsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allowed_capabilities: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryConfig {
    #[serde(default)]
    pub embedding_provider: Option<String>,
    #[serde(default)]
    pub embedding_model: Option<String>,
    #[serde(default = "default_retention_days")]
    pub retention_days: u64,
    #[serde(default)]
    pub vector_dim: Option<usize>,
    #[serde(default = "default_memory_retrieval_enabled")]
    pub retrieval_enabled: bool,
    #[serde(default = "default_memory_retrieval_limit")]
    pub retrieval_limit: usize,
    #[serde(default = "default_memory_context_budget_bytes")]
    pub context_budget_bytes: usize,
    /// Whether retrieval consults the lexical index, the vector index, or both.
    #[serde(default = "default_true")]
    pub hybrid_search: bool,
    /// Whether the built-in local embedder is used when no embedding provider is
    /// configured. The local embedder needs no API key and no network, so hybrid
    /// retrieval works out of the box.
    #[serde(default = "default_true")]
    pub local_embedder: bool,
    /// The byte budget of the standing profile that is always in context.
    #[serde(default = "default_memory_parametric_budget_bytes")]
    pub parametric_budget_bytes: usize,
    /// The byte budget of the stated-preferences block.
    #[serde(default = "default_memory_preference_budget_bytes")]
    pub preference_budget_bytes: usize,
    /// Whether contradictions between records are detected.
    #[serde(default = "default_true")]
    pub conflict_detection: bool,
    /// Whether a completed turn is recorded as an episodic memory.
    #[serde(default = "default_true")]
    pub record_episodes: bool,
    /// Whether the consolidation pipeline may run.
    #[serde(default)]
    pub consolidation_enabled: bool,
    /// How often the consolidation pipeline may run, in hours.
    #[serde(default = "default_memory_consolidation_interval_hours")]
    pub consolidation_interval_hours: u64,
    /// The maximum number of live records of one type in one scope. Zero is unbounded.
    #[serde(default)]
    pub max_items_per_type: usize,
    /// The scope the runtime reads and writes agent memory in.
    #[serde(default)]
    pub scope: Option<String>,
    /// The base URL of the embedding provider. Defaults to the base URL of the
    /// provider named by `embedding_provider`.
    #[serde(default)]
    pub embedding_base_url: Option<String>,
    /// The request timeout for an embedding call, in milliseconds.
    #[serde(default = "default_memory_embedding_timeout_ms")]
    pub embedding_timeout_ms: u64,
    /// Whether a record fades when it is not used.
    #[serde(default = "default_true")]
    pub decay_enabled: bool,
    /// Whether a model confirms each conflict candidate.
    ///
    /// The heuristic detector finds the candidates and the model decides. It costs a
    /// model call per candidate, so it is off by default.
    #[serde(default)]
    pub model_conflict_detection: bool,
    /// Whether a conversation is summarized by a model rather than by the extractive
    /// summarizer.
    #[serde(default)]
    pub model_summarization: bool,
    /// The cognition superstructure: the bi-temporal knowledge graph, hippocampal
    /// retrieval, reflection, forgetting, the retrieval bandit, affect, metamemory,
    /// the swarm blackboard and the sensory/working buffers.
    #[serde(default)]
    pub cognition: CognitionConfig,
}

/// The cognition superstructure's configuration, under `[memory.cognition]`.
///
/// Every pure-Rust subsystem defaults on; every subsystem that needs a model call
/// defaults off, so the memory layer costs nothing extra out of the box.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CognitionConfig {
    /// Master switch for the whole superstructure.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// The bi-temporal entity knowledge graph (Zep/Graphiti style).
    #[serde(default = "default_true")]
    pub knowledge_graph: bool,
    /// HippoRAG-style personalized PageRank retrieval over the graph.
    #[serde(default = "default_true")]
    pub ppr_retrieval: bool,
    /// Label-propagation communities over the graph.
    #[serde(default = "default_true")]
    pub communities: bool,
    /// A-MEM style agentic linking and evolution.
    #[serde(default = "default_true")]
    pub zettel: bool,
    /// Generative-Agents memory-stream scoring on every recall.
    #[serde(default = "default_true")]
    pub stream_scoring: bool,
    /// The reflection tree, grown by the dream orchestrator.
    #[serde(default)]
    pub reflection: bool,
    /// Ebbinghaus decay, SM-2 scheduling and capacity eviction.
    #[serde(default = "default_true")]
    pub forgetting: bool,
    /// The adaptive retrieval bandit (UCB1 over strategies).
    #[serde(default = "default_true")]
    pub bandit: bool,
    /// Affect state and mood-congruent recall biasing.
    #[serde(default = "default_true")]
    pub affect: bool,
    /// Metamemory: calibration, known-unknowns, the health report.
    #[serde(default = "default_true")]
    pub metamemory: bool,
    /// The prospective cue engine.
    #[serde(default = "default_true")]
    pub prospective: bool,
    /// The swarm blackboard.
    #[serde(default = "default_true")]
    pub blackboard: bool,
    /// Distilled entity/user/bot/project profiles.
    #[serde(default = "default_true")]
    pub profiles: bool,
    /// The in-process sensory ring buffer.
    #[serde(default = "default_true")]
    pub sensory: bool,
    /// The paged working set.
    #[serde(default = "default_true")]
    pub working: bool,
    /// Generic memory handoffs between agents.
    #[serde(default = "default_true")]
    pub handoff: bool,
    /// The Voyager-style skill library with ledger-driven promotion.
    #[serde(default = "default_true")]
    pub skills: bool,
    /// The multi-resolution summary hierarchy.
    #[serde(default = "default_true")]
    pub hierarchy: bool,
    /// Theory-of-mind models between agents.
    #[serde(default = "default_true")]
    pub tomind: bool,
    /// Causal chain walks over `causes` edges.
    #[serde(default = "default_true")]
    pub causality: bool,
    /// Contextual compression of recall blocks.
    #[serde(default = "default_true")]
    pub compress: bool,
    /// The memory-OS coordinator over the buffers.
    #[serde(default = "default_true")]
    pub memory_os: bool,
    /// Memory import/export bundles.
    #[serde(default = "default_true")]
    pub portable: bool,
    /// The sleep-time (dream) orchestrator. Needs model calls for reflection and
    /// profile distillation; heuristics still run when off or when no model answers.
    #[serde(default)]
    pub dreaming: bool,
    /// Consecutive successes before a candidate skill is promoted.
    #[serde(default = "default_cognition_skill_promote")]
    pub skill_promote_successes: usize,
    /// Consecutive failures before a skill is retired.
    #[serde(default = "default_cognition_skill_retire")]
    pub skill_retire_failures: usize,
    /// The hierarchy window rollup cadence, in hours.
    #[serde(default = "default_cognition_hierarchy_window")]
    pub hierarchy_window_hours: u64,
    /// The memory-stream recency weight.
    #[serde(default = "default_cognition_w_recency")]
    pub stream_w_recency: f64,
    /// The memory-stream importance weight.
    #[serde(default = "default_cognition_w_importance")]
    pub stream_w_importance: f64,
    /// The memory-stream relevance weight.
    #[serde(default = "default_cognition_w_relevance")]
    pub stream_w_relevance: f64,
    /// The recency half-life, in days.
    #[serde(default = "default_cognition_half_life_days")]
    pub recency_half_life_days: f64,
    /// The Ebbinghaus stability used before a record has reinforcement history, in days.
    #[serde(default = "default_cognition_stability_days")]
    pub default_stability_days: f64,
    /// The bandit's exploration constant.
    #[serde(default = "default_cognition_bandit_c")]
    pub bandit_c: f64,
    /// The mood-congruence recall bias in `[0, 1]`; 0 disables biasing.
    #[serde(default = "default_cognition_affect_bias")]
    pub affect_bias: f64,
    /// The sensory buffer capacity, in entries.
    #[serde(default = "default_cognition_sensory_capacity")]
    pub sensory_capacity: usize,
    /// The sensory entries promoted to the working set per turn.
    #[serde(default = "default_cognition_sensory_top_k")]
    pub sensory_top_k: usize,
    /// The working set's byte budget before spilling.
    #[serde(default = "default_cognition_working_budget_bytes")]
    pub working_budget_bytes: usize,
    /// Reflections grow when the top-K importance average crosses this threshold.
    #[serde(default = "default_cognition_reflection_threshold")]
    pub reflection_threshold: f64,
    /// Reflections need at least this many unevidenced episodes since the last one.
    #[serde(default = "default_cognition_reflection_min_episodes")]
    pub reflection_min_episodes: usize,
}

impl Default for CognitionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            knowledge_graph: true,
            ppr_retrieval: true,
            communities: true,
            zettel: true,
            stream_scoring: true,
            reflection: false,
            forgetting: true,
            bandit: true,
            affect: true,
            metamemory: true,
            prospective: true,
            blackboard: true,
            profiles: true,
            sensory: true,
            working: true,
            handoff: true,
            skills: true,
            hierarchy: true,
            tomind: true,
            causality: true,
            compress: true,
            memory_os: true,
            portable: true,
            dreaming: false,
            stream_w_recency: 0.2,
            stream_w_importance: 0.3,
            stream_w_relevance: 0.5,
            recency_half_life_days: 7.0,
            default_stability_days: 7.0,
            bandit_c: 1.2,
            affect_bias: 0.15,
            sensory_capacity: 256,
            sensory_top_k: 6,
            working_budget_bytes: 12_288,
            reflection_threshold: 0.65,
            reflection_min_episodes: 5,
            skill_promote_successes: 3,
            skill_retire_failures: 2,
            hierarchy_window_hours: 24,
        }
    }
}

impl MemoryConfig {
    /// The scope the runtime reads and writes agent memory in.
    ///
    /// The scope is the isolation axis: a record in one scope is not visible from
    /// another, and the runtime only ever reads the workspace scope.
    pub fn scope_name(&self) -> String {
        self.scope
            .clone()
            .unwrap_or_else(|| "workspace".to_string())
    }
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            embedding_provider: None,
            embedding_model: None,
            retention_days: default_retention_days(),
            vector_dim: None,
            retrieval_enabled: true,
            retrieval_limit: default_memory_retrieval_limit(),
            context_budget_bytes: default_memory_context_budget_bytes(),
            hybrid_search: true,
            local_embedder: true,
            parametric_budget_bytes: default_memory_parametric_budget_bytes(),
            preference_budget_bytes: default_memory_preference_budget_bytes(),
            conflict_detection: true,
            record_episodes: true,
            consolidation_enabled: false,
            consolidation_interval_hours: default_memory_consolidation_interval_hours(),
            max_items_per_type: 0,
            scope: None,
            embedding_base_url: None,
            embedding_timeout_ms: default_memory_embedding_timeout_ms(),
            decay_enabled: true,
            model_conflict_detection: false,
            model_summarization: false,
            cognition: CognitionConfig::default(),
        }
    }
}

/// The permission posture sessions run under.
///
/// A mode is the baseline a session runs under: it decides what happens to a call the
/// operator's rules did not already decide. The settings here say which mode a session
/// starts in; a mode that widens what the operator's rules allow is ignored here and
/// needs an explicit flag, because a settings file is a file somebody can drop into a
/// repository.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionsConfig {
    /// The mode a session starts in.
    ///
    /// One of `default`, `acceptEdits`, `plan`, `auto`, `dontAsk` or
    /// `bypassPermissions`. `auto` and `bypassPermissions` are refused here and need
    /// an explicit flag.
    #[serde(default)]
    pub default_mode: Option<String>,
    /// The risk ceiling the `auto` mode approves unattended.
    ///
    /// This is deliberately *not* `security.max_auto_risk`. That setting is the base
    /// policy's ceiling, and it applies in every mode. The `auto` mode's ceiling is
    /// the posture of one mode, so an operator can widen it there without widening
    /// every session.
    #[serde(default)]
    pub auto_max_risk: Option<String>,
}

/// The cross-session messaging settings.
///
/// Two sessions that both run Phoenix can talk to each other. These settings say what
/// happens to a message that arrives, and whether a message that leaves this machine
/// needs an explicit approval.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessagingConfig {
    /// What a session does with a message it did not ask for: `accept`, `ask` or
    /// `refuse`.
    #[serde(default = "default_cross_session_inbound")]
    pub cross_session_inbound: String,
    /// Whether a message that leaves this machine needs an explicit approval.
    #[serde(default)]
    pub isolate_peer_machines: bool,
    /// How many minutes a held message waits for a human decision.
    #[serde(default)]
    pub dialog_expiry_minutes: Option<u32>,
    /// This host's machine identifier. The isolation boundary for messaging.
    ///
    /// An empty identifier means "this machine", so a single-machine deployment never
    /// isolates anything by accident.
    #[serde(default)]
    pub machine_id: String,
}

fn default_cross_session_inbound() -> String {
    "accept".to_string()
}

/// The default search mode: the chain stops as soon as it has enough results.
fn default_web_search_mode() -> String {
    "standard".to_string()
}

/// The default crawl budget: ten pages.
fn default_web_crawl_max_pages() -> usize {
    10
}

impl Default for MessagingConfig {
    fn default() -> Self {
        Self {
            cross_session_inbound: default_cross_session_inbound(),
            isolate_peer_machines: false,
            dialog_expiry_minutes: None,
            machine_id: String::new(),
        }
    }
}

impl Config {
    /// The session mode the configuration asks for.
    ///
    /// The answer is `None` when the configuration names no mode, and `None` also when
    /// it names a mode that cannot be set from a settings file: the two widening modes
    /// are refused, and the refusal is reported by the caller rather than hidden here.
    pub fn permissions_default_mode(&self) -> Option<phoenix_trust::SessionMode> {
        let raw = self.permissions.default_mode.as_deref()?;
        let mode = phoenix_trust::SessionMode::parse(raw)?;
        if !mode.settable_from_settings() {
            return None;
        }
        Some(mode)
    }

    /// The mode the configuration asked for, and whether it may be honoured.
    ///
    /// The second half of the answer matters: a configuration that names
    /// `bypassPermissions` is not the same as a configuration that names nothing, and
    /// the operator should be told which one they wrote.
    pub fn permissions_default_mode_request(&self) -> Option<phoenix_trust::SessionMode> {
        let raw = self.permissions.default_mode.as_deref()?;
        phoenix_trust::SessionMode::parse(raw)
    }

    /// The risk ceiling the `auto` mode approves unattended.
    ///
    /// `None` means the `auto` mode widens nothing, which is the conservative answer:
    /// a mode with no ceiling of its own is no more permissive than the base policy.
    pub fn permissions_auto_max_risk(&self) -> Option<phoenix_core::RiskLevel> {
        let raw = self.permissions.auto_max_risk.as_deref()?;
        phoenix_core::RiskLevel::parse(raw)
    }

    /// The cross-session messaging policy.
    ///
    /// An unrecognised inbound policy is a configuration error, caught by
    /// [`Config::validate`] at load time, so the fallback here is only reached when the
    /// configuration was never validated. The expiry falls back to the trust layer's
    /// default.
    pub fn messaging_policy(&self) -> phoenix_trust::MessagingPolicy {
        let mut policy = phoenix_trust::MessagingPolicy::default();
        if let Some(inbound) =
            phoenix_trust::InboundPolicy::parse(&self.messaging.cross_session_inbound)
        {
            policy.inbound = inbound;
        }
        policy.isolate_peer_machines = self.messaging.isolate_peer_machines;
        if let Some(minutes) = self.messaging.dialog_expiry_minutes {
            policy.dialog_expiry_minutes = minutes;
        }
        policy
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecurityConfig {
    #[serde(default)]
    pub workspace_roots: Vec<PathBuf>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_shell: bool,
    /// `trusted_local` permits operator-selected commands without OS isolation.
    /// `os_enforced` requires a detected platform backend and is rejected otherwise.
    #[serde(default)]
    pub process_sandbox: ProcessSandboxMode,
    /// Containment scope used when `process_sandbox = "os_enforced"` (Codex's `sandbox_mode`).
    #[serde(default)]
    pub sandbox_mode: phoenix_sandbox::SandboxScope,
    /// Whether sandboxed children may reach the network directly. When an allowlist is
    /// configured the local proxy is started instead and children are pointed at it.
    #[serde(default = "default_sandbox_network_access")]
    pub sandbox_network_access: bool,
    /// Extra writable roots on top of `workspace_roots`, the working directory and the temp
    /// directory.
    #[serde(default)]
    pub sandbox_writable_roots: Vec<PathBuf>,
    /// Paths sandboxed children may not read (enforced on Linux and macOS; refused on Windows).
    #[serde(default)]
    pub sandbox_deny_read: Vec<PathBuf>,
    /// Hosts the sandboxed network proxy allows (default deny when set and non-empty).
    #[serde(default)]
    pub sandbox_allowed_hosts: Vec<String>,
    /// Whether sandboxed children may reach loopback/private destinations through the proxy.
    #[serde(default)]
    pub sandbox_allow_local_binding: bool,
    /// Whether a write is checked against the format its path names before it reaches the
    /// disk. On by default: a file that is written with broken syntax is a defect nobody
    /// sees. JSON and TOML are checked exactly; YAML and Python are reported as not
    /// checked rather than as a pass.
    #[serde(default = "default_syntax_guard")]
    pub syntax_guard: bool,
    /// What the specification lint does with a plan it refuses: `warn` reports the finding
    /// and registers the plan anyway, `refuse` refuses the registration. The default is
    /// `warn`, because a plan without acceptance criteria is common and the operator
    /// decides whether it is a problem.
    #[serde(default = "default_plan_lint")]
    pub plan_lint: String,
    /// Keep the system temp directory out of the writable roots.
    #[serde(default)]
    pub sandbox_exclude_tmpdir: bool,
    /// Apply the backend's syscall filter (Linux: `bwrap --seccomp`). On by default: it is
    /// the last line of defence when a namespace is escaped or a bind is misconfigured.
    #[serde(default = "default_true")]
    pub sandbox_seccomp: bool,
    #[serde(default)]
    pub allow_network: bool,
    #[serde(default)]
    pub egress_allow_private: bool,
    #[serde(default)]
    pub egress_allowed_hosts: Option<Vec<String>>,
    #[serde(default)]
    pub egress_denied_hosts: Vec<String>,
    #[serde(default)]
    pub max_auto_risk: String,
    #[serde(default)]
    pub denied_tools: Vec<String>,
    /// The per-origin gate matrix.
    ///
    /// A capability that is not listed is **forbidden at every origin**. That is the
    /// point: the cost of forgetting to classify a capability is a refusal, not a hole.
    /// The gate is off by default, because turning it on refuses every capability that
    /// has not yet been classified.
    #[serde(default)]
    pub gate: GateConfig,
}

/// The per-origin gate matrix, as configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GateConfig {
    /// Whether the gate is active.
    #[serde(default)]
    pub enabled: bool,
    /// The requirement for each capability, keyed by capability and then by origin.
    ///
    /// ```toml
    /// [security.gate.capabilities.memory_read]
    /// loop_run = "ungated"
    /// product = "ungated"
    /// automation = "ask"
    /// ```
    #[serde(default)]
    pub capabilities: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for SecurityConfig {
    /// Must match the serde defaults above; `sandbox_network_access` defaults to `true`
    /// (Codex keeps network restricted by default; Phoenix documents this divergence).
    fn default() -> Self {
        Self {
            workspace_roots: Vec::new(),
            read_only: false,
            allow_shell: false,
            process_sandbox: ProcessSandboxMode::default(),
            sandbox_mode: phoenix_sandbox::SandboxScope::default(),
            sandbox_network_access: true,
            sandbox_writable_roots: Vec::new(),
            sandbox_deny_read: Vec::new(),
            sandbox_allowed_hosts: Vec::new(),
            sandbox_allow_local_binding: false,
            sandbox_exclude_tmpdir: false,
            sandbox_seccomp: true,
            allow_network: false,
            egress_allow_private: false,
            egress_allowed_hosts: None,
            egress_denied_hosts: Vec::new(),
            max_auto_risk: String::new(),
            denied_tools: Vec::new(),
            syntax_guard: default_syntax_guard(),
            plan_lint: default_plan_lint(),
            gate: GateConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObservabilityConfig {
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_metrics_interval_sec")]
    pub metrics_interval_sec: u64,
    /// OTLP/HTTP JSON endpoint for run and tool metrics. Empty disables the export.
    #[serde(default)]
    pub otlp_endpoint: String,
    /// Record the provider traffic in a redacted debug capture.
    ///
    /// Off by default: a capture writes provider payloads to disk. Everything it writes is
    /// redacted, so it never holds a credential.
    #[serde(default)]
    pub capture_provider_traffic: bool,
    /// Where the captures are written.
    #[serde(default = "default_capture_dir")]
    pub capture_dir: String,
}

fn default_capture_dir() -> String {
    ".phoenix/captures".into()
}

impl Default for ObservabilityConfig {
    fn default() -> Self {
        Self {
            log_level: default_log_level(),
            log_format: default_log_format(),
            metrics_interval_sec: default_metrics_interval_sec(),
            otlp_endpoint: String::new(),
            capture_provider_traffic: false,
            capture_dir: default_capture_dir(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PythonConfig {
    #[serde(default = "default_python_enabled")]
    pub enabled: bool,
    #[serde(default = "default_python_port")]
    pub port: u16,
    #[serde(default = "default_python_startup_timeout_ms")]
    pub startup_timeout_ms: u64,
    #[serde(default = "default_python_max_output_bytes")]
    pub max_output_bytes: usize,
    #[serde(default)]
    pub python_path: Option<PathBuf>,
}

impl Default for PythonConfig {
    fn default() -> Self {
        Self {
            enabled: default_python_enabled(),
            port: default_python_port(),
            startup_timeout_ms: default_python_startup_timeout_ms(),
            max_output_bytes: default_python_max_output_bytes(),
            python_path: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestratorConfig {
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    #[serde(default)]
    pub enable_subagents: bool,
    /// Maximum nested model-invoked delegation edges. Zero disables delegation tools.
    #[serde(default = "default_delegation_depth")]
    pub max_delegation_depth: u8,
    /// The model a delegated child uses when its bot has no model of its own. This names a
    /// `[[models]]` entry, so the provider comes with it.
    #[serde(default)]
    pub subagent_model: Option<String>,
    /// The provider a delegated child uses when its bot has no model of its own. When
    /// `subagent_model` is unset, the first configured model served by this provider is used.
    #[serde(default)]
    pub subagent_provider: Option<String>,
    /// How often a delegated child writes an `agent.heartbeat` event while it works. Zero
    /// disables heartbeats. A heartbeat is separate from progress notes, so a long task can
    /// keep signalling that it is alive after the progress budget is spent.
    #[serde(default = "default_heartbeat_seconds")]
    pub heartbeat_seconds: u64,
    /// Run each delegated child in its own detached git worktree. The child's filesystem tools
    /// are re-rooted there, so its edits cannot race the parent. The worktree is kept for the
    /// parent to inspect or merge. Off by default; the workspace must be a git repository.
    #[serde(default)]
    pub delegation_worktree: bool,
    /// Collaboration mode: `single`, `pair` (worker + reviewer) or `swarm` (keyed plan DAG).
    #[serde(default = "default_collaboration_mode")]
    pub collaboration: String,
    /// Run a guardian review before a task is marked complete.
    #[serde(default)]
    pub guardian: bool,
    /// Terminal interface settings (theme and key bindings).
    #[serde(default)]
    pub tui: TuiConfig,
}

/// Delegation v3: the backend registry's configuration surface.
///
/// The shape follows Hermes Agent's `delegation` config section. `backend` names the
/// delegation provider every `delegate_task` call routes through (`default` when
/// blank); `backends` holds one free-form settings block per named backend, owned
/// entirely by that backend's provider — Phoenix stores it and hands it over, and
/// never interprets its contents. The remaining keys are the per-child execution
/// knobs the resolved route may override per task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegationConfig {
    /// The named backend `delegate_task` routes through. Blank means `default`.
    #[serde(default)]
    pub backend: String,
    /// Per-backend settings blocks: `delegation.backends.<name>`. The shape is owned
    /// by that backend's provider, not by Phoenix.
    #[serde(default)]
    pub backends: std::collections::BTreeMap<String, toml::Value>,
    /// The model a routed child runs on when neither the bot nor the route names one.
    #[serde(default)]
    pub model: Option<String>,
    /// The provider a routed child runs on when neither the bot nor the route names one.
    #[serde(default)]
    pub provider: Option<String>,
    /// Providers a routed child falls back to, in order. `None` inherits nothing; an
    /// explicit empty list disables fallback for routes that do not name their own.
    #[serde(default)]
    pub fallback_providers: Option<Vec<String>>,
    /// A direct endpoint override. Phoenix refuses routes that set it: children are
    /// routed through configured `[[models]]` entries, not ad-hoc endpoints.
    #[serde(default)]
    pub base_url: Option<String>,
    /// A credential for the direct endpoint override. Refused like `base_url`.
    #[serde(default)]
    pub api_key: Option<String>,
    /// Per-request body overrides merged over the request a child sends.
    #[serde(default)]
    pub request_overrides: std::collections::BTreeMap<String, serde_json::Value>,
    /// The reasoning effort routed children use: `minimal`, `low`, `medium`, `high`,
    /// `xhigh`, `max`, `ultra`, or `none` to disable. Blank inherits the parent.
    #[serde(default)]
    pub reasoning_effort: String,
    /// The iteration budget per delegated child (Hermes default 250).
    #[serde(default = "default_delegation_max_iterations")]
    pub max_iterations: u32,
    /// The summary budget per delegated child, in characters (Hermes default 24,000).
    #[serde(default = "default_delegation_max_summary_chars")]
    pub max_summary_chars: usize,
    /// The wall-clock budget per delegated child in seconds. Zero disables it; a set
    /// value is floored at 30 seconds.
    #[serde(default)]
    pub child_timeout_seconds: u64,
    /// How many delegated children may run at once (Hermes default 10).
    #[serde(default = "default_delegation_max_children")]
    pub max_concurrent_children: usize,
    /// How deep a delegation chain a child may start (Hermes default 1).
    #[serde(default = "default_delegation_max_spawn_depth")]
    pub max_spawn_depth: u8,
    /// Children a single `delegate_task` call may start; zero is unlimited (Hermes
    /// default 2).
    #[serde(default = "default_delegation_oneshot_children")]
    pub oneshot_max_children: usize,
}

impl Default for DelegationConfig {
    fn default() -> Self {
        Self {
            backend: String::new(),
            backends: std::collections::BTreeMap::new(),
            model: None,
            provider: None,
            fallback_providers: None,
            base_url: None,
            api_key: None,
            request_overrides: std::collections::BTreeMap::new(),
            reasoning_effort: String::new(),
            max_iterations: default_delegation_max_iterations(),
            max_summary_chars: default_delegation_max_summary_chars(),
            child_timeout_seconds: 0,
            max_concurrent_children: default_delegation_max_children(),
            max_spawn_depth: default_delegation_max_spawn_depth(),
            oneshot_max_children: default_delegation_oneshot_children(),
        }
    }
}

impl DelegationConfig {
    /// The configured backend name, normalized: blank becomes `default`.
    pub fn configured_backend(&self) -> &str {
        let name = self.backend.trim();
        if name.is_empty() {
            DEFAULT_DELEGATION_BACKEND
        } else {
            name
        }
    }
}

/// The name of the bundled default delegation backend.
pub const DEFAULT_DELEGATION_BACKEND: &str = "default";

/// A backend name must be a short lowercase slug, so it can be a config key.
pub const DELEGATION_BACKEND_NAME_PATTERN: &str = "^[a-z0-9][a-z0-9_-]{0,63}$";

/// Whether a backend name matches the slug pattern every registered backend uses.
pub fn is_valid_delegation_backend_name(name: &str) -> bool {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    let rest = characters.as_str();
    !rest.is_empty() && rest.len() <= 63 && {
        rest.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
    }
}

fn default_delegation_max_iterations() -> u32 {
    250
}
fn default_delegation_max_summary_chars() -> usize {
    24_000
}
fn default_delegation_max_children() -> usize {
    10
}
fn default_delegation_max_spawn_depth() -> u8 {
    1
}
fn default_delegation_oneshot_children() -> usize {
    2
}

/// The terminal interface settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TuiConfig {
    /// The colour theme: `default`, `mono` or `night`.
    #[serde(default = "default_tui_theme")]
    pub theme: String,
    /// Key bindings as `action = "binding"` pairs.
    #[serde(default)]
    pub keymap: std::collections::BTreeMap<String, String>,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: default_tui_theme(),
            keymap: std::collections::BTreeMap::new(),
        }
    }
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            max_concurrency: default_concurrency(),
            enable_subagents: false,
            max_delegation_depth: default_delegation_depth(),
            subagent_model: None,
            subagent_provider: None,
            heartbeat_seconds: default_heartbeat_seconds(),
            delegation_worktree: false,
            collaboration: default_collaboration_mode(),
            guardian: false,
            tui: TuiConfig::default(),
        }
    }
}

// Defaults
fn default_timeout_ms() -> u64 {
    120_000
}
fn default_max_retries() -> u32 {
    2
}
fn default_tool_timeout_ms() -> u64 {
    60_000
}
fn default_max_output_bytes() -> usize {
    256 * 1024
}
fn default_tool_search_mode() -> String {
    "off".to_string()
}
fn default_commands_path() -> PathBuf {
    PathBuf::from("commands.toml")
}
fn default_brain_root() -> PathBuf {
    PathBuf::from("brain")
}
fn default_brain_core_files() -> Vec<String> {
    ["SOUL.md", "USER.md", "AGENTS.md"]
        .into_iter()
        .map(str::to_string)
        .collect()
}
fn default_brain_contextual_files() -> Vec<String> {
    [
        "CODE.md",
        "TOOLS.md",
        "SECURITY.md",
        "MEMORY.md",
        "BOOT.md",
        "HEARTBEAT.md",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}
fn default_brain_preamble() -> String {
    "default".into()
}
fn default_brain_max_bytes() -> usize {
    256 * 1024
}
fn default_tool_search_threshold() -> usize {
    24
}
fn default_context_file_max_chars() -> usize {
    16 * 1024
}
fn default_context_files_total_max_chars() -> usize {
    48 * 1024
}
fn default_context_file_read_timeout_ms() -> u64 {
    5_000
}
fn default_max_steps() -> u64 {
    60
}
fn default_agent_request_timeout_seconds() -> u64 {
    120
}
fn default_max_consecutive_tool_errors() -> u64 {
    3
}
fn default_retry_base_delay_ms() -> u64 {
    250
}
fn default_retry_max_delay_ms() -> u64 {
    30_000
}
fn default_cache_ttl_secs() -> u32 {
    300
}
fn default_interrupt_message() -> bool {
    true
}
fn default_retention_days() -> u64 {
    90
}
fn default_memory_retrieval_enabled() -> bool {
    true
}
fn default_memory_retrieval_limit() -> usize {
    4
}
fn default_memory_context_budget_bytes() -> usize {
    4096
}
fn default_memory_parametric_budget_bytes() -> usize {
    1024
}
fn default_memory_preference_budget_bytes() -> usize {
    512
}
fn default_memory_consolidation_interval_hours() -> u64 {
    24
}
fn default_memory_embedding_timeout_ms() -> u64 {
    30_000
}
fn default_cognition_w_recency() -> f64 {
    0.2
}
fn default_cognition_w_importance() -> f64 {
    0.3
}
fn default_cognition_w_relevance() -> f64 {
    0.5
}
fn default_cognition_half_life_days() -> f64 {
    7.0
}
fn default_cognition_stability_days() -> f64 {
    7.0
}
fn default_cognition_bandit_c() -> f64 {
    1.2
}
fn default_cognition_affect_bias() -> f64 {
    0.15
}
fn default_cognition_sensory_capacity() -> usize {
    256
}
fn default_cognition_sensory_top_k() -> usize {
    6
}
fn default_cognition_working_budget_bytes() -> usize {
    12_288
}
fn default_cognition_reflection_threshold() -> f64 {
    0.65
}
fn default_cognition_reflection_min_episodes() -> usize {
    5
}
fn default_cognition_skill_promote() -> usize {
    3
}
fn default_cognition_skill_retire() -> usize {
    2
}
fn default_cognition_hierarchy_window() -> u64 {
    24
}
fn default_log_level() -> String {
    "info".into()
}
fn default_log_format() -> String {
    "text".into()
}
fn default_metrics_interval_sec() -> u64 {
    60
}
fn default_python_enabled() -> bool {
    true
}
fn default_python_port() -> u16 {
    0
}
fn default_python_startup_timeout_ms() -> u64 {
    30_000
}
fn default_python_max_output_bytes() -> usize {
    512 * 1024
}
fn default_concurrency() -> usize {
    4
}
fn default_heartbeat_seconds() -> u64 {
    30
}
fn default_delegation_depth() -> u8 {
    2
}

fn default_collaboration_mode() -> String {
    "single".into()
}

fn default_compaction_threshold() -> usize {
    120
}

fn default_compaction_keep_recent() -> usize {
    40
}

fn default_micro_compaction_threshold() -> usize {
    20
}

fn default_micro_compaction_keep_recent() -> usize {
    4
}

fn default_micro_compaction_min_bytes() -> usize {
    1_024
}

fn default_context_archive_window_span() -> usize {
    40
}

fn default_context_archive_max_windows() -> usize {
    64
}

fn default_context_archive_lineage_windows() -> usize {
    20
}

fn default_context_archive_max_window_bytes() -> usize {
    4 * 1024 * 1024
}

fn default_code_timeout_ms() -> u64 {
    30_000
}

fn default_browser_headless() -> bool {
    true
}

fn default_browser_timeout_ms() -> u64 {
    30_000
}

fn default_tts_model() -> String {
    "tts-1".into()
}

fn default_tts_voice() -> String {
    "alloy".into()
}

fn default_stt_model() -> String {
    "whisper-1".into()
}

fn default_web_search_backend() -> String {
    "duckduckgo".into()
}

fn default_tui_theme() -> String {
    "default".into()
}

/// Errors raised during configuration loading.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no configuration file found; searched {0:?}")]
    NotFound(Vec<PathBuf>),
    #[error("cannot read `{path}`: {message}")]
    Io { path: String, message: String },
    #[error("cannot parse `{path}`: {message}")]
    Parse { path: String, message: String },
    #[error("validation failed: {0:?}")]
    Validation(Vec<ValidationError>),
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrecognised_permission_mode_is_a_configuration_error() {
        let mut config = Config::default();
        config.permissions.default_mode = Some("something_new".into());
        // A name the trust layer does not know is refused rather than silently
        // falling back to the conservative mode.
        let errors = config.validate();
        assert!(
            errors
                .iter()
                .any(|error| error.path == "permissions.default_mode"),
            "the mode was not refused: {errors:?}"
        );
    }

    #[test]
    fn a_widening_mode_is_read_but_not_honoured() {
        let mut config = Config::default();
        config.permissions.default_mode = Some("bypassPermissions".into());
        // The name is valid, so the posture is not a configuration error; it is simply
        // not honoured, because a settings file may not widen what the rules allow.
        assert!(
            !config
                .validate()
                .iter()
                .any(|error| error.path == "permissions.default_mode"),
            "a widening mode must not be a configuration error"
        );
        assert_eq!(
            config.permissions_default_mode_request(),
            Some(phoenix_trust::SessionMode::BypassPermissions)
        );
        assert_eq!(config.permissions_default_mode(), None);
    }

    #[test]
    fn an_unrecognised_inbound_policy_is_a_configuration_error() {
        let mut config = Config::default();
        config.messaging.cross_session_inbound = "maybe".into();
        let errors = config.validate();
        assert!(
            errors
                .iter()
                .any(|error| error.path == "messaging.cross_session_inbound"),
            "the policy was not refused: {errors:?}"
        );
    }

    #[test]
    fn the_messaging_policy_reads_the_configuration() {
        let mut config = Config::default();
        config.messaging.cross_session_inbound = "ask".into();
        config.messaging.isolate_peer_machines = true;
        config.messaging.dialog_expiry_minutes = Some(9);
        let policy = config.messaging_policy();
        assert_eq!(policy.inbound, phoenix_trust::InboundPolicy::Ask);
        assert!(policy.isolate_peer_machines);
        assert_eq!(policy.expiry_seconds(), 540);
    }

    #[test]
    fn the_context_archive_section_parses_and_defaults_to_the_same_values() {
        let raw = r#"
            [agent.context_archive]
            window_span = 10
            max_windows = 5
            lineage_windows = 3
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let archive = &config.agent.context_archive;
        assert_eq!(archive.window_span, 10);
        assert_eq!(archive.max_windows, 5);
        assert_eq!(archive.lineage_windows, 3);
        // The settings the file did not name keep their defaults.
        assert!(archive.enabled);
        assert!(archive.retrieve_enabled);
    }

    #[test]
    fn the_context_archive_defaults_are_bounded() {
        let archive = Config::default().agent.context_archive;
        assert!(archive.enabled);
        assert!(archive.retrieve_enabled);
        assert!(archive.window_span > 0);
        assert!(archive.max_windows > 0);
        // The lineage cannot name more windows than the archive keeps.
        assert!(archive.lineage_windows <= archive.max_windows);
    }

    #[test]
    fn the_evolution_section_uses_the_same_defaults_as_a_missing_section() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let defaults = Config::default();
        assert_eq!(config.evolution.iterations, defaults.evolution.iterations);
        assert_eq!(
            config.evolution.population_size,
            defaults.evolution.population_size
        );
        assert_eq!(config.evolution.max_skill_size, 15_000);
        assert_eq!(config.evolution.max_tool_desc_size, 500);
        assert_eq!(config.evolution.max_growth, 0.2);
        assert_eq!(config.evolution.eval_dataset_size, 20);
        assert!(config.evolution.require_approval);
        assert!(!config.evolution.allow_session_history);
        // The default configuration is valid.
        assert!(config.validate().is_empty());
    }

    #[test]
    fn the_evolution_section_is_read_from_the_configuration_file() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [evolution]
            iterations = 3
            population_size = 2
            eval_model = "default-chat"
            max_growth = 0.5
            require_approval = false
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.evolution.iterations, 3);
        assert_eq!(config.evolution.population_size, 2);
        assert_eq!(config.evolution.eval_model, "default-chat");
        assert_eq!(config.evolution.max_growth, 0.5);
        assert!(!config.evolution.require_approval);
        assert!(config.validate().is_empty());
    }

    #[test]
    fn an_unusable_evolution_configuration_is_refused() {
        let cases: &[(&str, &str)] = &[
            ("iterations = 0\n", "evolution.iterations"),
            ("population_size = 0\n", "evolution.population_size"),
            ("max_growth = 2.0\n", "evolution.max_growth"),
            ("max_skill_size = 0\n", "evolution.max_skill_size"),
            ("eval_dataset_size = 0\n", "evolution.eval_dataset_size"),
            ("max_concurrent_jobs = 0\n", "evolution.max_concurrent_jobs"),
            ("max_regression = -1.0\n", "evolution.max_regression"),
            (
                "train_ratio = 0.5\nval_ratio = 0.5\nholdout_ratio = 0.5\n",
                "evolution.holdout_ratio",
            ),
        ];
        for (section, expected_path) in cases {
            let raw = format!(
                "[[providers]]\nid = \"openai\"\nkind = \"open_ai_compatible\"\n\
                 base_url = \"https://api.openai.com/v1\"\napi_key = \"test\"\n\
                 \n[evolution]\n{section}"
            );
            let config: Config = toml::from_str(&raw).unwrap();
            let errors = config.validate();
            assert!(
                errors.iter().any(|error| error.path == *expected_path),
                "expected an error on {expected_path}, got {errors:?}"
            );
        }
    }

    #[test]
    fn an_unknown_evolution_setting_is_refused() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [evolution]
            iterations = 3
            iteration = 3
        "#;
        // The section denies unknown fields, so a typo is a load error rather than a
        // silently ignored setting.
        assert!(toml::from_str::<Config>(raw).is_err());
    }

    #[test]
    fn missing_sections_use_the_same_defaults_as_empty_sections() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let defaults = Config::default();
        assert_eq!(config.server.bind, defaults.server.bind);
        assert_eq!(config.server.bind, "127.0.0.1");
        assert_eq!(config.server.port, defaults.server.port);
        assert_eq!(config.server.port, 8181);
        assert_eq!(config.database.url, defaults.database.url);
        assert_eq!(config.database.url, "phoenix.db");
        assert_eq!(
            config.tools.default_timeout_ms,
            defaults.tools.default_timeout_ms
        );
        assert_eq!(
            config.tools.default_max_output_bytes,
            defaults.tools.default_max_output_bytes
        );
        assert_eq!(config.agent.max_steps, defaults.agent.max_steps);
        assert!(config.agent.interrupt_message);
        assert_eq!(
            config.observability.log_level,
            defaults.observability.log_level
        );
        assert_eq!(
            config.observability.log_format,
            defaults.observability.log_format
        );
        assert_eq!(config.python.enabled, defaults.python.enabled);
        assert_eq!(
            config.python.startup_timeout_ms,
            defaults.python.startup_timeout_ms
        );

        // A present-but-empty section must produce the same values as a missing one.
        let empty_sections: Config = toml::from_str(&format!(
            "{raw}\n[server]\n[tools]\n[agent]\n[observability]\n[python]\n"
        ))
        .unwrap();
        assert_eq!(config.server.port, empty_sections.server.port);
        assert_eq!(
            config.tools.default_timeout_ms,
            empty_sections.tools.default_timeout_ms
        );
        assert_eq!(config.agent.max_steps, empty_sections.agent.max_steps);
        assert_eq!(
            config.agent.interrupt_message,
            empty_sections.agent.interrupt_message
        );
        assert_eq!(
            config.observability.log_level,
            empty_sections.observability.log_level
        );
        assert_eq!(
            config.python.startup_timeout_ms,
            empty_sections.python.startup_timeout_ms
        );
    }

    #[test]
    fn minimal_config_deserializes() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [[models]]
            id = "gpt-4o"
            provider = "openai"
            model = "gpt-4o"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.providers.len(), 1);
        assert_eq!(config.models.len(), 1);
        assert_eq!(config.default_model, None);
    }

    #[test]
    fn plugin_settings_are_keyed_and_permission_grants_are_explicit() {
        let raw = r#"
            [plugins."phoenix.tools.filesystem"]
            enabled = true
            order = 10
            grants = ["tools.register"]
            accessible_services = []

            [plugins."phoenix.tools.filesystem".settings]
            audit_reads = true
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let filesystem = &config.plugins["phoenix.tools.filesystem"];
        assert!(filesystem.enabled);
        assert_eq!(filesystem.order, 10);
        assert!(filesystem.grants.contains("tools.register"));
        assert_eq!(filesystem.settings["audit_reads"], true);
    }

    #[test]
    fn secret_env_resolution_works() {
        #[derive(Deserialize)]
        struct SecretConfig {
            #[serde(with = "serde_secret")]
            api_key: Secret,
        }
        std::env::set_var("PHOENIX_TEST_CFG_SECRET", "resolved_value");
        let raw = r#"api_key = "env:PHOENIX_TEST_CFG_SECRET""#;
        let val: SecretConfig = toml::from_str(raw).unwrap();
        assert_eq!(val.api_key.expose(), "resolved_value");
    }

    #[test]
    fn optional_server_token_resolves_and_serializes_redacted() {
        let raw = r#"[server]
api_token = "a-long-test-token-value"
"#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(
            config.server.api_token.as_ref().unwrap().expose(),
            "a-long-test-token-value"
        );
        let saved = toml::to_string(&config).unwrap();
        assert!(saved.contains("api_token = \"***\""));
        assert!(!saved.contains("a-long-test-token-value"));
        let empty: Config = toml::from_str("[server]\napi_token = ''\n").unwrap();
        assert!(empty.server.api_token.as_ref().unwrap().is_empty());
        assert!(empty
            .validate()
            .iter()
            .any(|error| error.path == "server.api_token"));
    }

    #[test]
    fn orchestrator_defaults_and_validates_a_bounded_worker_ceiling() {
        let defaults = Config::default();
        assert_eq!(defaults.orchestrator.max_concurrency, 4);
        assert!(!defaults.orchestrator.enable_subagents);
        assert_eq!(defaults.orchestrator.max_delegation_depth, 2);
        assert!(!defaults.orchestrator.delegation_worktree);
        let mut invalid = defaults;
        invalid.orchestrator.max_concurrency = 129;
        assert!(invalid
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_concurrency"));
        let mut invalid_depth = Config::default();
        invalid_depth.orchestrator.max_delegation_depth = 5;
        assert!(invalid_depth
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_delegation_depth"));
        let mut disabled_depth = Config::default();
        disabled_depth.orchestrator.max_delegation_depth = 0;
        assert!(!disabled_depth
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.max_delegation_depth"));
    }
    #[test]
    fn agent_execution_limits_are_validated() {
        let mut invalid_steps = Config::default();
        invalid_steps.agent.max_steps = 0;
        assert!(invalid_steps
            .validate()
            .iter()
            .any(|error| error.path == "agent.max_steps"));
        invalid_steps.agent.max_steps = 101;
        assert!(invalid_steps
            .validate()
            .iter()
            .any(|error| error.path == "agent.max_steps"));

        let mut invalid_timeout = Config::default();
        invalid_timeout.agent.request_timeout_seconds = 0;
        assert!(invalid_timeout
            .validate()
            .iter()
            .any(|error| error.path == "agent.request_timeout_seconds"));

        let mut invalid_tool_errors = Config::default();
        invalid_tool_errors.agent.max_consecutive_tool_errors = 21;
        assert!(invalid_tool_errors
            .validate()
            .iter()
            .any(|error| error.path == "agent.max_consecutive_tool_errors"));
    }

    #[test]
    fn a_configured_fallback_mode_requires_a_known_non_self_fallback() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "p".into(),
            ..Default::default()
        });
        config.models.push(ModelConfig {
            id: "primary".into(),
            provider: "p".into(),
            model: "primary".into(),
            fallbacks: vec!["missing".into()],
            ..Default::default()
        });
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| error.path == "models.primary.fallbacks"
                && error.message.contains("unknown fallback")));

        config.models[0].fallbacks = vec!["primary".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.message.contains("fall back to itself")));

        // A non-empty list without an explicit mode keeps the historical configured
        // behaviour; an empty list is disabled.
        let mut secondary = config.models[0].clone();
        secondary.id = "secondary".into();
        config.models.push(secondary);
        config.models[0].fallbacks = vec!["secondary".into()];
        assert!(config
            .validate()
            .iter()
            .all(|error| error.path != "models.primary.fallbacks"));
    }

    #[test]
    fn invalid_provider_reference_is_caught_in_validation() {
        let raw = r#"
            [[providers]]
            id = "a"
            kind = "open_ai_compatible"
            [[models]]
            id = "m"
            provider = "b"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let errs = config.validate();
        assert!(!errs.is_empty());
        assert!(errs[0].message.contains("unknown provider"));
    }

    #[test]
    fn shipped_example_config_parses_and_validates() {
        // The example references env:OPENAI_API_KEY; supply a placeholder so deserialization
        // exercises the same secret path as a configured deployment.
        std::env::set_var("OPENAI_API_KEY", "phoenix-test-api-key");
        let raw = include_str!("../../../phoenix.toml.example");
        let config: Config = toml::from_str(raw).unwrap();
        let errors = config.validate();
        assert!(errors.is_empty(), "example config errors: {errors:?}");
    }

    #[test]
    fn shell_access_requires_an_explicit_bounded_allowlist() {
        let mut config = Config::default();
        config.security.allow_shell = true;
        config.security.process_sandbox = ProcessSandboxMode::TrustedLocal;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "tools.shell_allowlist"));

        config.tools.shell_allowlist = vec!["cargo".into(), "cargo".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.message.contains("duplicate")));

        config.tools.shell_allowlist = vec!["C:\\Windows\\System32\\cmd.exe".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.message.contains("bare executable names")));

        config.tools.shell_allowlist = vec!["cargo".into(), "git".into()];
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "tools.shell_allowlist"));
        config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        let rejected = config
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox");
        assert_eq!(rejected, !phoenix_sandbox::backend_available());
        config.security.process_sandbox = ProcessSandboxMode::TrustedLocal;
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox"));
    }

    #[test]
    fn security_config_rejects_unknown_fields_and_legacy_shell_without_explicit_mode() {
        assert!(toml::from_str::<Config>("[security]\nallow_shell = true\n").is_ok());
        let legacy: Config =
            toml::from_str("[security]\nallow_shell = true\n[tools]\nshell_allowlist = ['echo']\n")
                .unwrap();
        assert!(legacy
            .validate()
            .iter()
            .any(|error| error.path == "security.process_sandbox"));
        assert!(
            toml::from_str::<Config>("[security]\nprocess_sandox = 'trusted_local'\n").is_err()
        );
        assert!(toml::from_str::<Config>("[tools]\nshell_allowlilst = ['echo']\n").is_err());
    }

    #[test]
    fn sandbox_host_patterns_and_scope_are_validated() {
        let mut config = Config::default();
        config.security.sandbox_allowed_hosts = vec!["   ".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "security.sandbox_allowed_hosts"));

        config.security.sandbox_allowed_hosts =
            vec!["**.example.com".into(), "*.api.example.com".into()];
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.sandbox_allowed_hosts"));

        let scope: Config = toml::from_str("[security]\nsandbox_mode = 'read-only'\n").unwrap();
        assert_eq!(
            scope.security.sandbox_mode,
            phoenix_sandbox::SandboxScope::ReadOnly
        );
        assert!(toml::from_str::<Config>("[security]\nsandbox_mode = 'nonsense'\n").is_err());
        assert!(Config::default().security.sandbox_network_access);
        assert!(toml::from_str::<Config>("[security]\nsandbox_exclude_unknown = true\n").is_err());
    }

    #[test]
    fn profiles_and_overrides_layer_over_the_base_document() {
        let base = r#"
default_model = "base-model"

[[providers]]
id = "p"
kind = "open_ai_compatible"
base_url = "http://localhost:8080/v1"

[profiles.fast]
default_model = "fast-model"

[security]
read_only = true
"#;
        let path = std::path::Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            profile: Some("fast".into()),
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("fast-model"));
        // The override wins over the profile layer, which wins over the base document.
        assert!(!config.security.read_only);
        assert_eq!(config.providers.len(), 1);

        // An unknown profile is an error, not a silent no-op.
        let options = ConfigLoadOptions {
            profile: Some("missing".into()),
            ..ConfigLoadOptions::default()
        };
        let error = Config::from_toml_layers(path, base, &options).unwrap_err();
        assert!(error.to_string().contains("missing"));
    }

    #[test]
    fn config_overrides_reject_unknown_keys_and_parse_toml_values() {
        let base = "[security]\nread_only = true\n";
        let path = std::path::Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert!(!config.security.read_only);

        // A bare word is a literal string; a quoted one is a string too.
        let options = ConfigLoadOptions {
            overrides: vec!["default_model=my-model".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("my-model"));

        // An unknown top-level key is rejected with the recognized key list.
        let options = ConfigLoadOptions {
            overrides: vec!["nonsense=1".into()],
            ..ConfigLoadOptions::default()
        };
        let error = Config::from_toml_layers(path, base, &options).unwrap_err();
        assert!(error.to_string().contains("nonsense"));

        // A missing `=` is a clear error.
        let options = ConfigLoadOptions {
            overrides: vec!["security.read_only".into()],
            ..ConfigLoadOptions::default()
        };
        assert!(Config::from_toml_layers(path, base, &options).is_err());
    }

    #[test]
    fn local_providers_are_keyless_and_model_aliases_resolve() {
        let mut config = Config::default();
        let model_id = config.apply_local_provider(OLLAMA_ID).unwrap();
        assert_eq!(model_id, format!("{OLLAMA_ID}/{OLLAMA_DEFAULT_MODEL}"));
        let provider = config
            .providers
            .iter()
            .find(|p| p.id == OLLAMA_ID)
            .expect("ollama provider");
        assert!(provider.api_key.is_empty());
        assert_eq!(config.default_model.as_deref(), Some(model_id.as_str()));

        config.models[0].aliases = vec!["fast".into()];
        assert_eq!(
            config.resolve_model_id("fast").as_deref(),
            Some(model_id.as_str())
        );
        assert!(config.apply_local_provider("nonsense").is_err());
    }

    #[test]
    fn max_auto_risk_must_name_a_known_risk_level() {
        let mut config = Config::default();
        config.security.max_auto_risk = "everything".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "security.max_auto_risk"));

        config.security.max_auto_risk = "destructive".into();
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path == "security.max_auto_risk"));
    }

    #[test]
    fn an_unrecognised_tool_search_mode_is_refused() {
        let mut config = Config::default();
        config.tools.tool_search = "sometimes".into();
        let errors = config.validate();
        assert!(errors.iter().any(|error| error.path == "tools.tool_search"));
    }

    #[test]
    fn a_known_tool_search_mode_is_accepted() {
        let mut config = Config::default();
        for mode in ["off", "on", "auto"] {
            config.tools.tool_search = mode.into();
            assert!(!config
                .validate()
                .iter()
                .any(|error| error.path == "tools.tool_search"));
        }
    }

    #[test]
    fn an_unrecognised_code_mode_mode_is_refused() {
        let mut config = Config::default();
        config.code_mode.mode = "sometimes".into();
        let errors = config.validate();
        assert!(errors.iter().any(|error| error.path == "code_mode.mode"));
    }

    #[test]
    fn a_known_code_mode_mode_is_accepted() {
        let mut config = Config::default();
        for mode in ["off", "bridge", "full"] {
            config.code_mode.mode = mode.into();
            assert!(!config
                .validate()
                .iter()
                .any(|error| error.path == "code_mode.mode"));
        }
    }

    #[test]
    fn a_code_mode_bound_of_zero_is_refused() {
        let mut config = Config::default();
        config.code_mode.timeout_ms = 0;
        config.code_mode.max_output_bytes = 0;
        config.code_mode.max_code_bytes = 0;
        config.code_mode.worker_slots = 0;
        let errors = config.validate();
        for path in [
            "code_mode.timeout_ms",
            "code_mode.max_output_bytes",
            "code_mode.max_code_bytes",
            "code_mode.worker_slots",
        ] {
            assert!(
                errors.iter().any(|error| error.path == path),
                "{path} was not refused"
            );
        }
    }

    #[test]
    fn an_unknown_toolset_in_the_selection_is_refused() {
        let mut config = Config::default();
        config.tools.enabled_toolsets = Some(vec!["core".into(), "nope".into()]);
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| error.path == "tools.enabled_toolsets" && error.message.contains("nope")));
    }

    #[test]
    fn a_known_toolset_in_the_selection_is_accepted() {
        let mut config = Config::default();
        config.tools.enabled_toolsets = Some(vec!["core".into(), "web".into()]);
        config.tools.disabled_toolsets = vec!["web".into()];
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path.starts_with("tools.enabled_toolsets")
                || error.path.starts_with("tools.disabled_toolsets")));
    }

    #[test]
    fn an_operator_defined_toolset_may_include_a_builtin_one() {
        let mut config = Config::default();
        config.toolsets.insert(
            "mine".to_string(),
            ToolsetConfig {
                description: "a custom group".into(),
                tools: vec!["todo_list".into()],
                includes: vec!["read".into()],
                enabled: true,
            },
        );
        config.tools.enabled_toolsets = Some(vec!["mine".into()]);
        assert!(!config
            .validate()
            .iter()
            .any(|error| error.path.starts_with("toolsets.")));
    }

    #[test]
    fn an_empty_operator_defined_toolset_is_refused() {
        let mut config = Config::default();
        config.toolsets.insert(
            "mine".to_string(),
            ToolsetConfig {
                description: String::new(),
                tools: Vec::new(),
                includes: Vec::new(),
                enabled: true,
            },
        );
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "toolsets.mine"));
    }

    #[test]
    fn a_provider_takes_its_base_url_from_its_profile() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "my-openai".into(),
            profile: Some("openai".into()),
            ..Default::default()
        });
        let resolved = config.resolve_providers().unwrap();
        assert_eq!(
            resolved[0].base_url, "https://api.openai.com/v1",
            "the profile's base URL should have been applied"
        );
    }

    #[test]
    fn an_explicit_base_url_beats_the_profile() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "my-openai".into(),
            profile: Some("openai".into()),
            base_url: "http://127.0.0.1:8080/v1".into(),
            ..Default::default()
        });
        let resolved = config.resolve_providers().unwrap();
        assert_eq!(resolved[0].base_url, "http://127.0.0.1:8080/v1");
    }

    #[test]
    fn a_profile_sets_the_provider_kind_for_a_non_openai_wire() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "my-anthropic".into(),
            profile: Some("anthropic".into()),
            ..Default::default()
        });
        let resolved = config.resolve_providers().unwrap();
        assert_eq!(resolved[0].kind, ProviderKind::Anthropic);
    }

    #[test]
    fn an_unknown_profile_is_refused() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "mystery".into(),
            profile: Some("nope".into()),
            ..Default::default()
        });
        assert!(config.resolve_providers().is_err());
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "providers.mystery.profile"));
    }

    #[test]
    fn an_operator_profile_replaces_a_builtin_one() {
        let mut config = Config::default();
        config.provider_profiles.insert(
            "openai".to_string(),
            profile::ProviderProfile {
                name: "openai".into(),
                display_name: "My gateway".into(),
                description: String::new(),
                aliases: Vec::new(),
                base_url: Some("http://127.0.0.1:9/v1".into()),
                models_url: None,
                auth_type: profile::AuthType::None,
                env_vars: Vec::new(),
                wire_api: profile::ProfileWireApi::ChatCompletions,
                signup_url: None,
                hidden: false,
                supports_health_check: false,
                supports_model_listing: false,
                supports_vision: false,
                default_model: None,
            },
        );
        config.providers.push(ProviderConfig {
            id: "gateway".into(),
            profile: Some("openai".into()),
            ..Default::default()
        });
        let resolved = config.resolve_providers().unwrap();
        assert_eq!(resolved[0].base_url, "http://127.0.0.1:9/v1");
    }

    #[test]
    fn a_provider_without_a_profile_is_untouched() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "custom".into(),
            base_url: "http://127.0.0.1:7/v1".into(),
            ..Default::default()
        });
        let resolved = config.resolve_providers().unwrap();
        assert_eq!(resolved[0].base_url, "http://127.0.0.1:7/v1");
    }

    #[test]
    fn strict_mode_rejects_unknown_top_level_keys_but_accepts_known_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phoenix.toml");
        std::fs::write(
            &path,
            "default_model = \"m\"\nmystery_section = { enabled = true }\n",
        )
        .unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        let error = Config::reject_unknown_top_level_keys(&path, &raw).unwrap_err();
        let ConfigError::Validation(errors) = error else {
            panic!("expected validation error");
        };
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].path, "mystery_section");
        assert!(errors[0].message.contains("strict mode"));

        // `default_model` must not be misreported even though a default Config omits it when
        // serializing (skip_serializing_if).
        let raw = "default_model = \"m\"\n[security]\nread_only = true\n";
        Config::reject_unknown_top_level_keys(&path, raw).expect("known keys are accepted");
    }

    #[test]
    fn ignore_user_config_returns_defaults_without_touching_disk() {
        let options = ConfigLoadOptions {
            ignore_user_config: true,
            strict: true,
            ..ConfigLoadOptions::default()
        };
        let config = Config::load_with_options(options).unwrap();
        assert!(config.providers.is_empty());
        assert!(config.default_model.is_none());
    }
}
