#![forbid(unsafe_code)]
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value as JsonValue;

use phoenix_core::{Budget, Capabilities, FallbackMode, Pricing, ProcessSandboxMode, ProviderKind};
use phoenix_hooks::HookConfig;
use phoenix_mcp::McpServerConfig;
use phoenix_plugin_sdk::{PluginActivation, PluginComposition};
use phoenix_security::Secret;

pub mod catalog_loader;
pub mod config_schema;
pub mod defaults;
pub mod discovery;
pub(crate) mod model_authority;
pub mod model_config;
pub mod owner;
pub mod ports;
pub mod profile;
pub mod runtime_config;
pub mod validate;
pub mod versions;

pub use catalog_loader::{model_catalog_text, provider_profiles_text};
pub use owner::{legacy_owner, local_owner_scope, migration_owner_values, owner_config};
pub use profile::{
    apply_profile, builtin_profiles, AuthType, ProfileWireApi, ProviderProfile,
    ProviderProfileRegistry, BUILTIN_PROFILES,
};
pub use validate::{validate_endpoints_json, validate_owner_json};
pub use versions::{bun_version, node_version, rust_version, surrealdb_version};

pub mod serde_secret {
    use super::{Deserialize, Deserializer, Secret, Serializer};

    /// Deserialize a [`Secret`], resolving `env:`/`file:` references.
    ///
    /// The literal `***` mask deserializes to the default secret so that a
    /// serialized config round-trips without corrupting the key.
    ///
    /// # Errors
    ///
    /// Returns an error when the underlying deserializer fails or when the
    /// secret reference cannot be resolved.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Secret, D::Error> {
        let raw = String::deserialize(deserializer)?;
        // `serialize` writes "***"; accepting it back as the literal key would
        // corrupt a config on round-trip and send "Bearer ***" upstream.
        if raw == "***" {
            return Ok(Secret::default());
        }
        Secret::resolve(&raw).map_err(serde::de::Error::custom)
    }

    /// Serialize a [`Secret`] as the `***` mask, never the key itself.
    ///
    /// # Errors
    ///
    /// Returns an error when the underlying serializer fails.
    pub fn serialize<S: Serializer>(_value: &Secret, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("***")
    }
}

pub mod serde_optional_secret {
    use super::{Deserialize, Deserializer, Secret, Serializer};

    /// Deserialize an optional [`Secret`], resolving `env:`/`file:` references.
    ///
    /// The literal `***` mask deserializes to the default secret so that a
    /// serialized config round-trips without corrupting the key.
    ///
    /// # Errors
    ///
    /// Returns an error when the underlying deserializer fails or when a
    /// secret reference cannot be resolved.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Secret>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|raw| {
                if raw == "***" {
                    Ok(Secret::default())
                } else {
                    Secret::resolve(&raw).map_err(serde::de::Error::custom)
                }
            })
            .transpose()
    }

    /// Serialize an optional [`Secret`] as the `***` mask, never the key itself.
    ///
    /// # Errors
    ///
    /// Returns an error when the underlying serializer fails.
    #[expect(
        clippy::ref_option,
        reason = "serde serialize_with requires the &Option<T> signature; changing it would break the wire contract"
    )]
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

/// Legacy embedded catalog removed in Wave 3. Model facts now come from
/// `config/models.toml` / `config/generated/model-catalog.json` at runtime.
const BUILTIN_MODEL_CATALOG: &str = "";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub database: DatabaseConfig,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
    #[serde(default)]
    pub model_catalog: Vec<ModelCatalogProvider>,
    #[serde(default)]
    pub models: Vec<ModelConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    #[serde(default)]
    pub llm: LlmSettings,
    #[serde(default)]
    pub tools: ToolsConfig,
    #[serde(default)]
    pub commands: CommandsConfig,
    #[serde(default)]
    pub brain: BrainConfig,
    #[serde(default)]
    pub code_mode: CodeModeSettings,
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default)]
    pub memory: MemoryConfig,
    #[serde(default)]
    pub letta: LettaConfig,
    #[serde(default)]
    pub graph: GraphConfig,
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub permissions: PermissionsConfig,
    #[serde(default)]
    pub messaging: MessagingConfig,
    #[serde(default)]
    pub observability: ObservabilityConfig,
    #[serde(default)]
    pub python: PythonConfig,
    #[serde(default)]
    pub orchestrator: OrchestratorConfig,
    #[serde(default)]
    pub autonomy: AutonomyConfig,
    #[serde(default)]
    pub delegation: DelegationConfig,
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub skills: SkillsConfig,
    #[serde(default)]
    pub learning: LearningConfig,
    #[serde(default)]
    pub evolution: EvolutionSettings,
    #[serde(default)]
    pub harness: HarnessSettings,
    #[serde(default)]
    pub automations: AutomationsSettings,
    #[serde(default)]
    pub service: ServiceConfig,
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginActivation>,
    #[serde(default)]
    pub plugin_composition: PluginComposition,
    #[serde(default)]
    pub toolsets: BTreeMap<String, ToolsetConfig>,
    #[serde(default)]
    pub provider_profiles: BTreeMap<String, profile::ProviderProfileConfig>,
    #[serde(default)]
    pub scheduler: SchedulerConfig,
    #[serde(default)]
    pub auxiliary: AuxiliarySettings,
    #[serde(default)]
    pub environments: phoenix_environments::EnvironmentRegistry,
    #[serde(default)]
    pub webhooks: WebhooksConfig,
    #[serde(default)]
    pub peer_network: PeerNetworkConfig,
    #[serde(default)]
    pub phoenix_link: PhoenixLinkConfig,
}

/// Phoenix Link — worldwide E2E-encrypted agent-to-agent messaging over public
/// relays. Disabled by default; the private key must be supplied via env/file ref.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoenixLinkConfig {
    pub enabled: bool,
    pub relays: Vec<String>,
    /// secret: use "`env:PHOENIX_LINK_KEY`" or "<file:/path/to/key>" — never inline.
    #[serde(with = "serde_optional_secret")]
    pub private_key: Option<Secret>,
    pub name: String,
    pub board_topic: String,
}

impl Default for PhoenixLinkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            relays: vec![
                "wss://relay.damus.io".into(),
                "wss://nos.lol".into(),
                "wss://relay.primal.net".into(),
                "wss://nostr.mom".into(),
            ],
            private_key: None,
            name: "phoenix-agent".into(),
            board_topic: "general".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerNetworkConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub mdns_enabled: bool,
    #[serde(default)]
    pub github: PeerGitHubConfig,
    #[serde(default)]
    pub pairing_throttle: PeerPairingThrottleConfig,
    #[serde(default = "default_peer_agent_turn_limit")]
    pub max_agent_turns_in_flight: usize,
}

impl Default for PeerNetworkConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mdns_enabled: false,
            github: PeerGitHubConfig::default(),
            pairing_throttle: PeerPairingThrottleConfig::default(),
            max_agent_turns_in_flight: default_peer_agent_turn_limit(),
        }
    }
}

fn default_peer_agent_turn_limit() -> usize {
    defaults::configured("defaults.peer_agent_turn_limit", 4)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerPairingThrottleConfig {
    #[serde(default = "default_peer_pair_attempts")]
    pub max_attempts_per_identity: u32,
    #[serde(default = "default_peer_pair_window")]
    pub window_seconds: u64,
    #[serde(default = "default_peer_pair_failures")]
    pub max_failures: u32,
    #[serde(default = "default_peer_pair_lockout")]
    pub base_lockout_seconds: u64,
    #[serde(default = "default_peer_pair_max_lockout")]
    pub max_lockout_seconds: u64,
    #[serde(default = "default_peer_pair_global_attempts")]
    pub global_max_attempts: u32,
    #[serde(default = "default_peer_pair_global_window")]
    pub global_window_seconds: u64,
    #[serde(default = "default_peer_pair_breaker_failures")]
    pub breaker_failures: u32,
    #[serde(default = "default_peer_pair_breaker_cooldown")]
    pub breaker_cooldown_seconds: u64,
    #[serde(default = "default_peer_pair_tracked_keys")]
    pub max_tracked_keys: usize,
}

impl Default for PeerPairingThrottleConfig {
    fn default() -> Self {
        Self {
            max_attempts_per_identity: default_peer_pair_attempts(),
            window_seconds: default_peer_pair_window(),
            max_failures: default_peer_pair_failures(),
            base_lockout_seconds: default_peer_pair_lockout(),
            max_lockout_seconds: default_peer_pair_max_lockout(),
            global_max_attempts: default_peer_pair_global_attempts(),
            global_window_seconds: default_peer_pair_global_window(),
            breaker_failures: default_peer_pair_breaker_failures(),
            breaker_cooldown_seconds: default_peer_pair_breaker_cooldown(),
            max_tracked_keys: default_peer_pair_tracked_keys(),
        }
    }
}

impl PeerPairingThrottleConfig {
    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        let limits = [
            (
                "max_attempts_per_identity",
                self.max_attempts_per_identity,
                1,
                100,
            ),
            ("max_failures", self.max_failures, 1, 100),
            ("global_max_attempts", self.global_max_attempts, 1, 1000),
            ("breaker_failures", self.breaker_failures, 1, 100),
        ];
        for (field, value, min, max) in limits {
            if value < min || value > max {
                errors.push(ValidationError {
                    path: format!("peer_network.pairing_throttle.{field}"),
                    message: format!("must be between {min} and {max}"),
                });
            }
        }
        let seconds = [
            ("window_seconds", self.window_seconds, 1, 3600),
            ("base_lockout_seconds", self.base_lockout_seconds, 1, 3600),
            ("max_lockout_seconds", self.max_lockout_seconds, 1, 3600),
            ("global_window_seconds", self.global_window_seconds, 1, 3600),
            (
                "breaker_cooldown_seconds",
                self.breaker_cooldown_seconds,
                1,
                3600,
            ),
        ];
        for (field, value, min, max) in seconds {
            if value < min || value > max {
                errors.push(ValidationError {
                    path: format!("peer_network.pairing_throttle.{field}"),
                    message: format!("must be between {min} and {max}"),
                });
            }
        }
        if self.base_lockout_seconds > self.max_lockout_seconds {
            errors.push(ValidationError {
                path: "peer_network.pairing_throttle.max_lockout_seconds".into(),
                message: "must be greater than or equal to base_lockout_seconds".into(),
            });
        }
        if !(1..=499).contains(&self.max_tracked_keys) {
            errors.push(ValidationError {
                path: "peer_network.pairing_throttle.max_tracked_keys".into(),
                message:
                    "must be between 1 and 499 so every bounded SurrealDB slot fits in one scan"
                        .into(),
            });
        }
        errors
    }
}

fn default_peer_pair_attempts() -> u32 {
    defaults::configured("defaults.peer_pair_attempts", 5)
}
fn default_peer_pair_window() -> u64 {
    defaults::configured("defaults.peer_pair_window", 300)
}
fn default_peer_pair_failures() -> u32 {
    defaults::configured("defaults.peer_pair_failures", 3)
}
fn default_peer_pair_lockout() -> u64 {
    defaults::configured("defaults.peer_pair_lockout", 5)
}
fn default_peer_pair_max_lockout() -> u64 {
    defaults::configured("defaults.peer_pair_max_lockout", 900)
}
fn default_peer_pair_global_attempts() -> u32 {
    defaults::configured("defaults.peer_pair_global_attempts", 30)
}
fn default_peer_pair_global_window() -> u64 {
    defaults::configured("defaults.peer_pair_global_window", 60)
}
fn default_peer_pair_breaker_failures() -> u32 {
    defaults::configured("defaults.peer_pair_breaker_failures", 10)
}
fn default_peer_pair_breaker_cooldown() -> u64 {
    defaults::configured("defaults.peer_pair_breaker_cooldown", 60)
}
fn default_peer_pair_tracked_keys() -> usize {
    defaults::configured("defaults.peer_pair_tracked_keys", 256)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerGitHubConfig {
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default = "default_peer_github_branch")]
    pub branch: String,
    #[serde(default = "default_peer_github_directory")]
    pub directory: String,
    #[serde(default, with = "serde_optional_secret")]
    pub token: Option<Secret>,
    #[serde(default = "default_peer_github_timeout")]
    pub request_timeout_seconds: u64,
}

impl Default for PeerGitHubConfig {
    fn default() -> Self {
        Self {
            repo: None,
            branch: default_peer_github_branch(),
            directory: default_peer_github_directory(),
            token: None,
            request_timeout_seconds: default_peer_github_timeout(),
        }
    }
}

impl PeerGitHubConfig {
    fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if let Some(repo) = self.repo.as_deref() {
            let mut parts = repo.split('/');
            let valid_component = |part: &str| {
                !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            };
            if !parts.next().is_some_and(&valid_component)
                || !parts.next().is_some_and(valid_component)
                || parts.next().is_some()
            {
                errors.push(ValidationError {
                    path: "peer_network.github.repo".into(),
                    message: "must be a GitHub repository in owner/name form".into(),
                });
            }
        }
        if !valid_peer_github_branch(&self.branch) {
            errors.push(ValidationError {
                path: "peer_network.github.branch".into(),
                message: "must be a non-empty branch name no longer than 255 bytes".into(),
            });
        }
        let path = self.directory.replace('\\', "/");
        let safe_path = !path.trim().is_empty()
            && !path.starts_with('/')
            && !path
                .split('/')
                .any(|part| part == ".." || part.contains(':'))
            && !path.chars().any(char::is_control);
        if !safe_path {
            errors.push(ValidationError {
                path: "peer_network.github.directory".into(),
                message: "must be a non-empty relative path without traversal segments".into(),
            });
        }
        if !(1..=30).contains(&self.request_timeout_seconds) {
            errors.push(ValidationError {
                path: "peer_network.github.request_timeout_seconds".into(),
                message: "must be between 1 and 30 seconds".into(),
            });
        }
        errors
    }
}

fn default_peer_github_branch() -> String {
    defaults::configured("defaults.peer_github_branch", "main".into())
}

fn default_peer_github_directory() -> String {
    defaults::configured(
        "defaults.peer_github_directory",
        ".alpha-network/peers".into(),
    )
}

fn default_peer_github_timeout() -> u64 {
    defaults::configured("defaults.peer_github_timeout", 8)
}

#[must_use]
pub fn valid_peer_github_branch(branch: &str) -> bool {
    !branch.trim().is_empty()
        && branch.len() <= 255
        && !branch.starts_with('-')
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && !branch.ends_with('.')
        && !branch.contains("..")
        && !branch.contains("@{")
        && !branch.contains("//")
        && branch
            .rsplit_once('.')
            .is_none_or(|(_, extension)| !extension.eq_ignore_ascii_case("lock"))
        && !branch.chars().any(|c| {
            c.is_ascii_control() || matches!(c, ' ' | '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlmSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_llm_file")]
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default = "default_true")]
    pub require_env_keys: bool,
}

impl Default for LlmSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            file: default_llm_file(),
            profile: None,
            require_env_keys: true,
        }
    }
}

fn default_llm_file() -> String {
    defaults::configured("defaults.llm_file", "llm.yaml".into())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_commands_path")]
    pub path: PathBuf,
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolsetConfig {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub includes: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub struct AuxiliarySettings {
    #[serde(default)]
    pub routes: Vec<AuxiliaryRouteConfig>,
    #[serde(default)]
    pub free_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    #[serde(default)]
    pub credentials: CredentialSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuxiliaryRouteConfig {
    pub provider: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialSettings {
    #[serde(default = "default_credential_cooldown_seconds")]
    pub cooldown_seconds: u64,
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
    defaults::configured(
        "defaults.credential_cooldown_seconds",
        phoenix_security::credential_pool::UNAUTHORIZED_COOLDOWN.as_secs(),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillsConfig {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct LearningConfig {
    #[serde(default)]
    pub background_review_enabled: bool,
    #[serde(default = "default_true")]
    pub memory_write_approval: bool,
    #[serde(default)]
    pub scorecards_enabled: bool,
    #[serde(default)]
    pub curator_enabled: bool,
    #[serde(default = "default_curator_interval_hours")]
    pub curator_interval_hours: u64,
    #[serde(default = "default_curator_stale_days")]
    pub curator_stale_after_days: u64,
    #[serde(default = "default_curator_archive_days")]
    pub curator_archive_after_days: u64,
    #[serde(default = "default_curator_backup_keep")]
    pub curator_backup_keep: usize,
    #[serde(default = "default_nudge_interval")]
    pub memory_nudge_interval: u64,
    #[serde(default = "default_nudge_interval")]
    pub skill_nudge_interval: u64,
    #[serde(default)]
    pub review_model: Option<String>,
    #[serde(default = "default_review_max_turns")]
    pub review_max_turns: u64,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationsSettings {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_automations_tick_seconds")]
    pub tick_seconds: u64,
}

fn default_automations_tick_seconds() -> u64 {
    defaults::configured("defaults.automations_tick_seconds", 5)
}

impl Default for AutomationsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            tick_seconds: default_automations_tick_seconds(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum RestartPolicy {
    Never,
    OnFailure,
    #[default]
    Always,
}

impl RestartPolicy {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RestartPolicy::Never => "never",
            RestartPolicy::OnFailure => "on-failure",
            RestartPolicy::Always => "always",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "never" | "no" | "off" => Some(RestartPolicy::Never),
            "on-failure" | "on_failure" | "onfailure" | "failure" => Some(RestartPolicy::OnFailure),
            "always" | "yes" | "on" => Some(RestartPolicy::Always),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ServiceScope {
    User,
    #[default]
    System,
}

impl ServiceScope {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ServiceScope::User => "user",
            ServiceScope::System => "system",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "user" | "per-user" | "login" => Some(ServiceScope::User),
            "system" | "machine" | "system-wide" => Some(ServiceScope::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServiceConfig {
    /// Master switch for automatic service activation. `false` stands the
    /// watchdog down and makes `service install/start/ensure` refuse to act
    /// unless `PHOENIX_SERVICE_FORCE=1` is set explicitly. `service run`,
    /// `stop`, `status`, `logs` and `health` always remain available.
    #[serde(default = "default_service_enabled")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub autostart: bool,
    /// `system` (the default) registers a boot-time, session-0 service;
    /// `user` registers a per-user logon task and is what tray installs use.
    #[serde(default = "default_service_scope")]
    pub scope: ServiceScope,
    #[serde(default)]
    pub restart_policy: RestartPolicy,
    #[serde(default = "default_service_max_restarts")]
    pub max_restarts: u32,
    #[serde(default = "default_service_restart_window_seconds")]
    pub restart_window_seconds: u64,
    #[serde(default = "default_service_backoff_base_ms")]
    pub backoff_base_ms: u64,
    #[serde(default = "default_service_backoff_max_ms")]
    pub backoff_max_ms: u64,
    #[serde(default = "default_service_backoff_multiplier")]
    pub backoff_multiplier: f64,
    #[serde(default = "default_service_backoff_jitter")]
    pub backoff_jitter: f64,
    #[serde(default = "default_service_health_interval_seconds")]
    pub health_check_interval_seconds: u64,
    #[serde(default = "default_service_health_timeout_seconds")]
    pub health_check_timeout_seconds: u64,
    #[serde(default = "default_service_health_failure_threshold")]
    pub health_check_failure_threshold: u32,
    #[serde(default = "default_service_startup_grace_seconds")]
    pub startup_grace_seconds: u64,
    #[serde(default = "default_service_shutdown_grace_seconds")]
    pub shutdown_grace_seconds: u64,
    #[serde(default = "default_service_min_free_disk_mb")]
    pub min_free_disk_mb: u64,
    #[serde(default)]
    pub log_dir: String,
    #[serde(default = "default_service_log_max_bytes")]
    pub log_max_bytes: u64,
    #[serde(default = "default_service_log_max_files")]
    pub log_max_files: u32,
    #[serde(default = "default_service_recovery_interval_seconds")]
    pub recovery_interval_seconds: u64,
    #[serde(default = "default_service_vacuum_interval_seconds")]
    pub vacuum_interval_seconds: u64,
    #[serde(default)]
    pub store: StoreServiceConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreServiceConfig {
    /// `None` = the `[service.store]` section did not set `enabled` at all:
    /// the managed-store default applies (supervise a loopback endpoint).
    /// `Some(false)` is an explicit opt-out; `Some(true)` requires the
    /// explicit program/path/bind fields below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub program: String,
    #[serde(default)]
    pub path: String,
    #[serde(default = "default_service_store_bind")]
    pub bind: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_service_store_startup_seconds")]
    pub startup_seconds: u64,
    #[serde(default = "default_service_store_check_interval_seconds")]
    pub check_interval_seconds: u64,
}

/// The hand-written `Default` matches the serde field defaults above, so an
/// absent `[service.store]` section gets the same bind and probe intervals
/// as a partial one; the derived `Default` used to leave them empty/zero,
/// which made a defaulted store unusable (empty bind, zero timeouts).
impl Default for StoreServiceConfig {
    fn default() -> Self {
        Self {
            enabled: None,
            program: String::new(),
            path: String::new(),
            bind: default_service_store_bind(),
            username: String::new(),
            password: String::new(),
            startup_seconds: default_service_store_startup_seconds(),
            check_interval_seconds: default_service_store_check_interval_seconds(),
        }
    }
}

fn default_service_enabled() -> bool {
    defaults::configured("defaults.service_enabled", true)
}

fn default_service_scope() -> ServiceScope {
    defaults::configured("defaults.service_scope", ServiceScope::System)
}

fn default_service_store_bind() -> String {
    ports::service_store_bind()
}

fn default_service_store_startup_seconds() -> u64 {
    defaults::configured("defaults.service_store_startup_seconds", 120)
}

fn default_service_store_check_interval_seconds() -> u64 {
    defaults::configured("defaults.service_store_check_interval_seconds", 15)
}

fn default_service_max_restarts() -> u32 {
    defaults::configured("defaults.service_max_restarts", 10)
}

fn default_service_restart_window_seconds() -> u64 {
    defaults::configured("defaults.service_restart_window_seconds", 300)
}

fn default_service_backoff_base_ms() -> u64 {
    defaults::configured("defaults.service_backoff_base_ms", 1_000)
}

fn default_service_backoff_max_ms() -> u64 {
    defaults::configured("defaults.service_backoff_max_ms", 60_000)
}

fn default_service_backoff_multiplier() -> f64 {
    defaults::configured("defaults.service_backoff_multiplier", 2.0)
}

fn default_service_backoff_jitter() -> f64 {
    defaults::configured("defaults.service_backoff_jitter", 0.5)
}

fn default_service_health_interval_seconds() -> u64 {
    defaults::configured("defaults.service_health_interval_seconds", 15)
}

fn default_service_health_timeout_seconds() -> u64 {
    defaults::configured("defaults.service_health_timeout_seconds", 5)
}

fn default_service_health_failure_threshold() -> u32 {
    defaults::configured("defaults.service_health_failure_threshold", 3)
}

fn default_service_startup_grace_seconds() -> u64 {
    defaults::configured("defaults.service_startup_grace_seconds", 120)
}

fn parse_service_startup_grace(value: &str) -> Result<u64, ConfigError> {
    let parsed = value.parse::<u64>().map_err(|_| {
        ConfigError::Validation(vec![ValidationError {
            path: "service.startup_grace_seconds".into(),
            message: "PHOENIX_SERVICE_STARTUP_GRACE_SECONDS must be an integer between 0 and 3600"
                .into(),
        }])
    })?;
    if parsed > 3_600 {
        return Err(ConfigError::Validation(vec![ValidationError {
            path: "service.startup_grace_seconds".into(),
            message: "PHOENIX_SERVICE_STARTUP_GRACE_SECONDS must be between 0 and 3600".into(),
        }]));
    }
    Ok(parsed)
}

fn default_service_shutdown_grace_seconds() -> u64 {
    defaults::configured("defaults.service_shutdown_grace_seconds", 30)
}

fn default_service_min_free_disk_mb() -> u64 {
    defaults::configured("defaults.service_min_free_disk_mb", 512)
}

fn default_service_log_max_bytes() -> u64 {
    defaults::configured("defaults.service_log_max_bytes", 64 * 1024 * 1024)
}

fn default_service_log_max_files() -> u32 {
    defaults::configured("defaults.service_log_max_files", 10)
}

fn default_service_recovery_interval_seconds() -> u64 {
    defaults::configured("defaults.service_recovery_interval_seconds", 300)
}

fn default_service_vacuum_interval_seconds() -> u64 {
    defaults::configured("defaults.service_vacuum_interval_seconds", 3_600)
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            enabled: default_service_enabled(),
            autostart: true,
            scope: default_service_scope(),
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
            store: StoreServiceConfig::default(),
        }
    }
}

impl ServiceConfig {
    /// SL-11: explain the lifecycle gate at validation time. This is an
    /// advisory note, not a hard error: existing installs commonly have
    /// `enabled=false` with `autostart=true`, and refusing to load their
    /// configuration would be a worse surprise than the gate itself.
    #[must_use]
    pub fn lifecycle_explanation(&self) -> Option<&'static str> {
        if self.enabled {
            None
        } else {
            Some("service.enabled=false: the watchdog stands down and `service install/start/ensure` are disabled; `service.autostart` only affects status reporting. Set service.autostart=false for a per-user interactive install, or service.enabled=true for the always-on service. Override one command with PHOENIX_SERVICE_FORCE=1.")
        }
    }

    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        // SL-11: validation explains the knob rather than silently ignoring
        // it. The note is advisory so existing configs keep loading.
        if let Some(explanation) = self.lifecycle_explanation() {
            tracing::info!(explanation = explanation);
        }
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
        self.validate_limits(&mut errors);
        self.validate_store(&mut errors);
        errors
    }

    /// Disk, log, recovery and vacuum limits.
    fn validate_limits(&self, errors: &mut Vec<ValidationError>) {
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
    }

    /// The datastore server block, validated only when it is enabled.
    fn validate_store(&self, errors: &mut Vec<ValidationError>) {
        if self.store.enabled == Some(true) {
            if self.store.program.trim().is_empty() {
                // Program may be omitted when the pinned SurrealDB component is discoverable at runtime.
                // Validation defers to runtime resolution so version stays centralized in config/versions.json.
            }
            // path may be omitted when an existing managed data directory can be resolved at runtime.
            // bind may be omitted when it can be derived at runtime from database.surreal.endpoint.
            // Runtime fails fast with a clear error if no loopback endpoint is available.
            if !(1..=600).contains(&self.store.startup_seconds) {
                errors.push(ValidationError {
                    path: "service.store.startup_seconds".into(),
                    message: "must be between 1 and 600 seconds".into(),
                });
            }
            if !(1..=3_600).contains(&self.store.check_interval_seconds) {
                errors.push(ValidationError {
                    path: "service.store.check_interval_seconds".into(),
                    message: "must be between 1 and 3600 seconds".into(),
                });
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionSettings {
    #[serde(default = "default_evolution_iterations")]
    pub iterations: usize,
    #[serde(default = "default_evolution_population")]
    pub population_size: usize,
    #[serde(default)]
    pub optimizer_model: String,
    #[serde(default)]
    pub eval_model: String,
    #[serde(default)]
    pub judge_model: String,

    #[serde(default = "default_evolution_max_skill_size")]
    pub max_skill_size: usize,
    #[serde(default = "default_evolution_max_tool_desc_size")]
    pub max_tool_desc_size: usize,
    #[serde(default = "default_evolution_max_growth")]
    pub max_growth: f64,

    #[serde(default = "default_evolution_dataset_size")]
    pub eval_dataset_size: usize,
    #[serde(default = "default_evolution_train_ratio")]
    pub train_ratio: f64,
    #[serde(default = "default_evolution_val_ratio")]
    pub val_ratio: f64,
    #[serde(default = "default_evolution_holdout_ratio")]
    pub holdout_ratio: f64,

    #[serde(default)]
    pub min_improvement: f64,
    #[serde(default = "default_evolution_max_regression")]
    pub max_regression: f64,
    #[serde(default)]
    pub confidence_threshold: f64,

    #[serde(default = "default_evolution_iteration_timeout")]
    pub iteration_timeout_secs: u64,
    #[serde(default = "default_evolution_run_timeout")]
    pub run_timeout_secs: u64,
    #[serde(default = "default_evolution_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_evolution_max_concurrent")]
    pub max_concurrent_jobs: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_micros: Option<i64>,

    #[serde(default = "default_true")]
    pub require_approval: bool,
    #[serde(default)]
    pub allow_session_history: bool,
}

fn default_evolution_iterations() -> usize {
    defaults::configured("defaults.evolution_iterations", 10)
}
fn default_evolution_population() -> usize {
    defaults::configured("defaults.evolution_population", 5)
}
fn default_evolution_max_skill_size() -> usize {
    defaults::configured("defaults.evolution_max_skill_size", 15_000)
}
fn default_evolution_max_tool_desc_size() -> usize {
    defaults::configured("defaults.evolution_max_tool_desc_size", 500)
}
fn default_evolution_max_growth() -> f64 {
    defaults::configured("defaults.evolution_max_growth", 0.2)
}
fn default_evolution_dataset_size() -> usize {
    defaults::configured("defaults.evolution_dataset_size", 20)
}
fn default_evolution_train_ratio() -> f64 {
    defaults::configured("defaults.evolution_train_ratio", 0.5)
}
fn default_evolution_val_ratio() -> f64 {
    defaults::configured("defaults.evolution_val_ratio", 0.25)
}
fn default_evolution_holdout_ratio() -> f64 {
    defaults::configured("defaults.evolution_holdout_ratio", 0.25)
}
fn default_evolution_max_regression() -> f64 {
    defaults::configured("defaults.evolution_max_regression", 0.02)
}
fn default_evolution_iteration_timeout() -> u64 {
    defaults::configured("defaults.evolution_iteration_timeout", 300)
}
fn default_evolution_run_timeout() -> u64 {
    defaults::configured("defaults.evolution_run_timeout", 3_600)
}
fn default_evolution_max_retries() -> u32 {
    defaults::configured("defaults.evolution_max_retries", 2)
}
fn default_evolution_max_concurrent() -> usize {
    defaults::configured("defaults.evolution_max_concurrent", 1)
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HarnessSettings {
    pub k: usize,
    pub modes: Vec<String>,
    pub proposer_model: String,
    pub selector_model: String,
    pub seed: Option<i64>,
    pub tag: String,
    pub split: String,
    pub only_domains: Vec<String>,
    pub only_tasks: Vec<String>,
    pub max_tasks: Option<usize>,
    pub runs_dir: String,
    pub library_dir: String,
    pub base_harness_dir: String,
    pub tasks_file: String,
    pub substrate: String,
    pub channel: String,
    pub opencode_dir: String,
    pub bun_path: String,
    pub claude_path: String,
    pub codex_path: String,
    pub codex_home: String,
    pub max_steps: usize,
    pub session_timeout_secs: u64,
    pub rollout_timeout_secs: u64,
    pub judge_model: String,
    pub always_on_max: usize,
}

fn default_harness_k() -> usize {
    defaults::configured("defaults.harness_k", 1)
}
fn default_harness_modes() -> Vec<String> {
    defaults::configured("defaults.harness_modes", vec!["agg".to_string()])
}
fn default_harness_split() -> String {
    defaults::configured("defaults.harness_split", "all".to_string())
}
fn default_harness_runs_dir() -> String {
    defaults::configured("defaults.harness_runs_dir", "runs/harness".to_string())
}
fn default_harness_library_dir() -> String {
    defaults::configured(
        "defaults.harness_library_dir",
        "runs/harness/library".to_string(),
    )
}
fn default_harness_base_harness_dir() -> String {
    defaults::configured(
        "defaults.harness_base_harness_dir",
        "harness/base".to_string(),
    )
}
fn default_harness_tasks_file() -> String {
    defaults::configured(
        "defaults.harness_tasks_file",
        "harness/tasks.json".to_string(),
    )
}
fn default_harness_substrate() -> String {
    defaults::configured("defaults.harness_substrate", "phoenix".to_string())
}
fn default_harness_channel() -> String {
    defaults::configured("defaults.harness_channel", "phoenix".to_string())
}
fn default_harness_opencode_dir() -> String {
    defaults::configured(
        "defaults.harness_opencode_dir",
        "vendor/opencode".to_string(),
    )
}
fn default_harness_bun_path() -> String {
    defaults::configured("defaults.harness_bun_path", "bun".to_string())
}
fn default_harness_claude_path() -> String {
    defaults::configured("defaults.harness_claude_path", "claude".to_string())
}
fn default_harness_codex_path() -> String {
    defaults::configured("defaults.harness_codex_path", "codex".to_string())
}
fn default_harness_codex_home() -> String {
    defaults::configured("defaults.harness_codex_home", ".codex".to_string())
}
fn default_harness_max_steps() -> usize {
    defaults::configured("defaults.harness_max_steps", 24)
}
fn default_harness_session_timeout() -> u64 {
    defaults::configured("defaults.harness_session_timeout", 3_600)
}
fn default_harness_rollout_timeout() -> u64 {
    defaults::configured("defaults.harness_rollout_timeout", 3_600)
}
fn default_harness_always_on_max() -> usize {
    defaults::configured("defaults.harness_always_on_max", 24_000)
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
            rollout_timeout_secs: default_harness_rollout_timeout(),
            judge_model: String::new(),
            always_on_max: default_harness_always_on_max(),
        }
    }
}

impl HarnessSettings {
    #[must_use]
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
        if self.rollout_timeout_secs < 1 {
            errors.push(ValidationError {
                path: "harness.rollout_timeout_secs".to_string(),
                message: "rollout_timeout_secs must be at least 1".to_string(),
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allow_registration: bool,
    #[serde(default = "default_session_ttl_hours")]
    pub session_ttl_hours: i64,
    #[serde(default = "default_session_cookie")]
    pub session_cookie: String,
    #[serde(default = "default_true")]
    pub secure_cookies: bool,
    #[serde(default = "default_owner_role")]
    pub owner_role: String,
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
    defaults::configured("defaults.syntax_guard", true)
}

fn default_plan_lint() -> String {
    defaults::configured("defaults.plan_lint", "warn".to_string())
}

fn default_curator_interval_hours() -> u64 {
    defaults::configured("defaults.curator_interval_hours", 24)
}

fn default_curator_stale_days() -> u64 {
    defaults::configured("defaults.curator_stale_days", 90)
}

fn default_curator_archive_days() -> u64 {
    defaults::configured("defaults.curator_archive_days", 180)
}

fn default_curator_backup_keep() -> usize {
    defaults::configured("defaults.curator_backup_keep", 2)
}

fn default_nudge_interval() -> u64 {
    defaults::configured("defaults.nudge_interval", 10)
}

fn default_review_max_turns() -> u64 {
    defaults::configured("defaults.review_max_turns", 8)
}
fn default_scheduler_max_parallel_jobs() -> usize {
    defaults::configured("defaults.scheduler_max_parallel_jobs", 2)
}
fn default_scheduler_catch_up_grace_seconds() -> i64 {
    defaults::configured("defaults.scheduler_catch_up_grace_seconds", 120)
}
fn default_scheduler_inactivity_timeout_seconds() -> i64 {
    defaults::configured("defaults.scheduler_inactivity_timeout_seconds", 600)
}
fn default_scheduler_tick_seconds() -> u64 {
    defaults::configured("defaults.scheduler_tick_seconds", 30)
}

fn default_session_ttl_hours() -> i64 {
    defaults::configured("defaults.session_ttl_hours", 24)
}

fn default_session_cookie() -> String {
    // Identity values have one source of truth (config/owner.json + the
    // PHOENIX_* overrides); reading them from defaults/*.toml made the cookie
    // name disagree with `owner::session_cookie()` on custom installs.
    owner::session_cookie().to_string()
}

fn default_owner_role() -> String {
    owner::owner_role().to_string()
}

fn default_sandbox_network_access() -> bool {
    defaults::configured("defaults.sandbox_network_access", true)
}

fn default_true() -> bool {
    defaults::configured("defaults.true", true)
}

#[derive(Debug, Clone, Default)]
pub struct ConfigLoadOptions {
    pub ignore_user_config: bool,
    pub strict: bool,
    pub profile: Option<String>,
    pub overrides: Vec<String>,
}

/// Stable memory type names accepted by the retention and capture policies.
const MEMORY_TYPE_KEYS: &[&str] = &[
    "working",
    "episodic",
    "semantic",
    "procedural",
    "prospective",
    "short_term",
    "long_term",
    "conversational",
    "summary",
    "goal",
    "task",
    "preference",
    "project",
    "workspace",
    "agent",
    "shared",
    "knowledge",
    "temporal",
    "event",
    "sensory",
    "parametric",
    "reflective",
    "note",
    "declarative",
];

impl Config {
    /// Load the effective configuration from the standard discovery chain.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when config discovery, reading, parsing or
    /// validation fails.
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_with_options(ConfigLoadOptions::default())
    }

    /// Load the effective configuration honoring explicit options (ignored
    /// user config, strict mode, profile and dotted-key overrides).
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError`] when config discovery, reading, parsing or
    /// validation fails, or when a requested profile or override is invalid.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn load_with_options(options: ConfigLoadOptions) -> Result<Self, ConfigError> {
        if options.ignore_user_config {
            let mut config = Config::default();
            // Env-only deployments (containers/systemd) have no TOML file;
            // the env overrides still have to be applied to the defaults.
            config.finalize_env_overrides(Path::new("."))?;
            // The shipped model authority still applies: ignoring USER config
            // must not mean ignoring the catalog that defines what a model is.
            model_authority::apply_authority(&mut config);
            return Ok(config);
        }
        let path = match Self::discover_path() {
            Ok(path) => path,
            Err(ConfigError::NotFound(_)) => {
                // No config file is legal: every setting can come from the
                // environment (external SurrealDB endpoint, credentials, ...).
                let mut config = Config::default();
                config.finalize_env_overrides(Path::new("."))?;
                model_authority::apply_authority(&mut config);
                return Ok(config);
            }
            Err(error) => return Err(error),
        };
        let contents = std::fs::read_to_string(&path).map_err(|e| ConfigError::Io {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        if options.strict {
            Self::reject_unknown_top_level_keys(&path, &contents)?;
        }
        let mut config = Self::from_toml_layers(&path, &contents, &options)?;
        // S4 bridge (model_authority): the operator profile wins for default
        // selection; authority providers/models fill gaps in the legacy
        // tables. Runs before validation so bridged entries pass it.
        model_authority::apply_authority(&mut config);
        config.apply_service_startup_grace_env_override()?;
        config.providers.retain(|p| p.enabled);
        let errs = config.validate();
        if !errs.is_empty() {
            return Err(ConfigError::Validation(errs));
        }
        Ok(config)
    }

    /// Apply environment overrides, credentials and relative-path resolution.
    /// Shared by file-based loads and the env-only (no TOML) path so both
    /// behave identically for external `SurrealDB` deployments.
    fn finalize_env_overrides(&mut self, base: &Path) -> Result<(), ConfigError> {
        self.apply_service_startup_grace_env_override()?;
        self.database
            .surreal
            .apply_env_overrides()
            .and_then(|()| self.database.surreal.resolve_credentials())
            .map_err(|message| {
                ConfigError::Validation(vec![ValidationError {
                    path: "database.surreal".into(),
                    message,
                }])
            })?;
        self.database
            .surreal
            .resolve_relative_to(base)
            .map_err(|message| {
                ConfigError::Validation(vec![ValidationError {
                    path: "database.surreal.path".into(),
                    message,
                }])
            })?;
        // No hidden alias -> id rewrite here. `Config::default_model_id()` is the
        // only resolver; the operator's configured value (id or alias) is kept
        // verbatim so every reader sees the same source of truth.
        Ok(())
    }

    fn apply_service_startup_grace_env_override(&mut self) -> Result<(), ConfigError> {
        let Some(value) = std::env::var_os("PHOENIX_SERVICE_STARTUP_GRACE_SECONDS") else {
            return Ok(());
        };
        self.service.startup_grace_seconds = parse_service_startup_grace(&value.to_string_lossy())?;
        Ok(())
    }

    fn from_toml_layers(
        path: &Path,
        contents: &str,
        options: &ConfigLoadOptions,
    ) -> Result<Config, ConfigError> {
        let value: toml::Value = toml::from_str(contents).map_err(|e| ConfigError::Parse {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        let toml::Value::Table(mut table) = value else {
            return Err(ConfigError::Parse {
                path: path.display().to_string(),
                message: "the configuration root must be a table".into(),
            });
        };
        let profiles = match table.remove("profiles") {
            None => toml::map::Map::new(),
            Some(toml::Value::Table(profiles)) => profiles,
            Some(_) => {
                return Err(ConfigError::Parse {
                    path: path.display().to_string(),
                    message: "`profiles` must be a table of profile tables".into(),
                });
            }
        };
        let mut merged = toml::Value::Table(table);
        let llm_profile = apply_llm_file(path, &mut merged, options.profile.as_deref())?;
        if let Some(name) = options.profile.as_deref() {
            if let Some(layer) = profiles.get(name) {
                merged = deep_merge(merged, layer.clone());
            } else if llm_profile.as_deref() == Some(name) {
                // The CLI profile was selected from the LLM file; the TOML
                // file does not need to repeat the same profile section.
            } else {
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
                            message: format!(
                                "profile `{name}` does not exist; {hint}. \
                                 If it is defined in llm.yaml, enable it with [llm] enabled = true \
                                 or select it with PHOENIX_LLM_PROFILE"
                            ),
                        }]));
                    }
                    Err((path, message)) => {
                        return Err(ConfigError::Parse { path, message });
                    }
                }
            }
        }
        // Environment topology beats the TOML file but stays below an
        // explicit `--set server.*` CLI override, which is applied next.
        let env_host = std::env::var("PHOENIX_HOST").ok();
        let env_port = std::env::var("PHOENIX_PORT").ok();
        apply_topology_env_overrides(&mut merged, env_host.as_deref(), env_port.as_deref())?;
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
        config.finalize_env_overrides(path.parent().unwrap_or_else(|| Path::new(".")))?;
        Ok(config)
    }

    fn reject_unknown_top_level_keys(path: &Path, contents: &str) -> Result<(), ConfigError> {
        let value: toml::Value = toml::from_str(contents).map_err(|e| ConfigError::Parse {
            path: path.display().to_string(),
            message: e.to_string(),
        })?;
        let toml::Value::Table(table) = value else {
            return Ok(());
        };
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

    /// Resolve the config file path from `PHOENIX_CONFIG` or the standard
    /// per-user and working-directory candidates.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::NotFound`] listing the tried candidates when no
    /// config file exists.
    pub fn discover_path() -> Result<PathBuf, ConfigError> {
        if let Ok(env) = std::env::var("PHOENIX_CONFIG") {
            return Ok(env.into());
        }
        let mut candidates: Vec<PathBuf> = ["phoenix.toml", "config.toml", ".phoenix.toml"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let appdata = std::env::var_os("APPDATA");
        let xdg = std::env::var_os("XDG_CONFIG_HOME");
        let home = std::env::var_os("HOME");
        candidates.extend(per_user_config_candidates(
            appdata.as_deref(),
            xdg.as_deref(),
            home.as_deref(),
        ));
        for candidate in &candidates {
            if candidate.is_file() {
                return Ok(candidate.clone());
            }
        }
        Err(ConfigError::NotFound(candidates))
    }

    #[must_use]
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errs = Vec::new();
        self.validate_core_settings(&mut errs);
        let mut model_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let model_id_lookup: std::collections::HashSet<&str> =
            self.models.iter().map(|model| model.id.as_str()).collect();
        let provider_id_lookup: std::collections::HashSet<&str> = self
            .providers
            .iter()
            .map(|provider| provider.id.as_str())
            .collect();
        let mut model_aliases: std::collections::HashSet<&str> = std::collections::HashSet::new();
        errs.extend(self.harness.validate());
        self.validate_permissions_and_messaging(&mut errs);
        self.validate_tools_and_code_mode(&mut errs);
        self.validate_toolsets(&mut errs);
        self.validate_evolution(&mut errs);
        self.validate_model_bridge(
            &mut model_ids,
            &model_id_lookup,
            &provider_id_lookup,
            &mut model_aliases,
            &mut errs,
        );
        self.validate_agent(&mut errs);
        self.validate_provider_and_model_entries(&model_id_lookup, &mut errs);
        self.validate_server(&mut errs);
        self.validate_orchestrator(&mut errs);
        self.validate_verification_recipes(&mut errs);
        self.validate_delegation_and_tools(&mut errs);
        self.validate_workspace_roots(&mut errs);
        self.validate_memory_retention(&mut errs);
        self.validate_security_risk_policies(&mut errs);
        self.validate_security_shell_policy(&mut errs);
        self.validate_shell_allowlist(&mut errs);
        self.validate_memory_limits(&mut errs);
        errs
    }

    fn validate_core_settings(&self, errs: &mut Vec<ValidationError>) {
        if self.database.engine != DatabaseEngine::Surreal {
            errs.push(ValidationError {
                path: "database.engine".into(),
                message:
                    "Phoenix supports SurrealDB only; configure the native connection settings"
                        .into(),
            });
        }
        if let Err(message) =
            phoenix_storage_surrealdb::SurrealConfig::from_settings(&self.database.surreal)
        {
            errs.push(ValidationError {
                path: "database.surreal".into(),
                message,
            });
        }
        if let Err(error) = self.plugin_composition.validate() {
            errs.push(ValidationError {
                path: "plugin_composition".into(),
                message: error.to_string(),
            });
        }
        errs.extend(self.peer_network.github.validate());
        errs.extend(self.peer_network.pairing_throttle.validate());
        if self.peer_network.max_agent_turns_in_flight == 0
            || self.peer_network.max_agent_turns_in_flight > 64
        {
            errs.push(ValidationError {
                path: "peer_network.max_agent_turns_in_flight".into(),
                message: "must be between 1 and 64".into(),
            });
        }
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
    }

    fn validate_permissions_and_messaging(&self, errs: &mut Vec<ValidationError>) {
        if let Some(raw) = self.permissions.default_mode.as_deref() {
            if phoenix_security::trust::SessionMode::parse(raw).is_none() {
                errs.push(ValidationError {
                    path: "permissions.default_mode".into(),
                    message: format!(
                        "`{raw}` is not a permission mode; use one of: {}",
                        phoenix_security::trust::SessionMode::all()
                            .iter()
                            .map(|mode| mode.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
            }
        }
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
        if phoenix_security::trust::InboundPolicy::parse(&self.messaging.cross_session_inbound)
            .is_none()
        {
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
        errs.extend(self.service.validate());
    }

    fn validate_tools_and_code_mode(&self, errs: &mut Vec<ValidationError>) {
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
        if !matches!(
            self.code_mode.dynamic_call_policy.trim(),
            "allow" | "require_approval" | "deny"
        ) {
            errs.push(ValidationError {
                path: "code_mode.dynamic_call_policy".into(),
                message: "must be one of allow, require_approval or deny".into(),
            });
        }
    }

    fn validate_toolsets(&self, errs: &mut Vec<ValidationError>) {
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
    }

    fn validate_evolution(&self, errs: &mut Vec<ValidationError>) {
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
    }

    fn validate_model_bridge<'a>(
        &'a self,
        model_ids: &mut std::collections::HashSet<&'a str>,
        model_id_lookup: &std::collections::HashSet<&'a str>,
        provider_id_lookup: &std::collections::HashSet<&'a str>,
        model_aliases: &mut std::collections::HashSet<&'a str>,
        errs: &mut Vec<ValidationError>,
    ) {
        for m in &self.models {
            if !model_ids.insert(m.id.as_str()) {
                errs.push(ValidationError {
                    path: format!("models.{}", m.id),
                    message: "duplicate model id".into(),
                });
            }
            if !provider_id_lookup.contains(m.provider.as_str()) {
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
                if model_id_lookup.contains(alias) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("alias `{alias}` shadows a model id"),
                    });
                    continue;
                }
                if !model_aliases.insert(alias) {
                    errs.push(ValidationError {
                        path: format!("models.{}.aliases", m.id),
                        message: format!("duplicate model alias `{alias}`"),
                    });
                }
            }
        }
        // Aliases are accepted exactly where the one resolver accepts them.
        // Never keep a stricter copy of the rule here: ask `default_model_id()`.
        if self.default_model.is_some() && self.default_model_id().is_none() {
            let default = self.default_model.as_deref().unwrap_or_default();
            errs.push(ValidationError {
                path: "default_model".into(),
                message: format!(
                    "default model `{default}` is unresolved: no configured model id or alias matches it"
                ),
            });
        }
    }

    fn validate_agent(&self, errs: &mut Vec<ValidationError>) {
        if !(1..=200).contains(&self.agent.max_steps) {
            errs.push(ValidationError {
                path: "agent.max_steps".into(),
                message: "must be between 1 and 200".into(),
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
        if !(1..=128).contains(&self.agent.goal_loop_max_turns) {
            errs.push(ValidationError {
                path: "agent.goal_loop_max_turns".into(),
                message: "must be between 1 and 128".into(),
            });
        }
        if self.agent.self_heal_max_retries > 10 {
            errs.push(ValidationError {
                path: "agent.self_heal_max_retries".into(),
                message: "must be between 0 and 10".into(),
            });
        }
        if !(1..=5_000).contains(&self.agent.history_message_limit) {
            errs.push(ValidationError {
                path: "agent.history_message_limit".into(),
                message: "must be between 1 and 5000".into(),
            });
        }
    }

    fn validate_provider_and_model_entries(
        &self,
        model_id_lookup: &std::collections::HashSet<&str>,
        errs: &mut Vec<ValidationError>,
    ) {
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
            for (setting_name, setting) in [
                (
                    "when_thinking_enabled",
                    model.when_thinking_enabled.as_ref(),
                ),
                (
                    "when_thinking_disabled",
                    model.when_thinking_disabled.as_ref(),
                ),
            ] {
                let Some(setting) = setting else { continue };
                let path = format!("models.{}.{setting_name}", model.id);
                let Some(setting) = setting.as_object() else {
                    errs.push(ValidationError {
                        path,
                        message: "must be an object containing an `extra_body` object".into(),
                    });
                    continue;
                };
                if setting.keys().any(|key| key != "extra_body") {
                    errs.push(ValidationError {
                        path: path.clone(),
                        message: "only the `extra_body` field is supported".into(),
                    });
                }
                if !setting.contains_key("extra_body") {
                    errs.push(ValidationError {
                        path: path.clone(),
                        message: "must include an `extra_body` object".into(),
                    });
                }
                if let Some(extra_body) = setting.get("extra_body") {
                    if let Some(fields) = extra_body.as_object() {
                        const RESERVED: &[&str] = &[
                            "model",
                            "messages",
                            "tools",
                            "tool_choice",
                            "max_tokens",
                            "temperature",
                            "top_p",
                            "stop",
                            "stream",
                            "response_format",
                            "reasoning_effort",
                        ];
                        if let Some(key) =
                            fields.keys().find(|key| RESERVED.contains(&key.as_str()))
                        {
                            errs.push(ValidationError {
                                path: format!("{path}.extra_body.{key}"),
                                message: "cannot override a normalized Phoenix request field"
                                    .into(),
                            });
                        }
                    } else {
                        errs.push(ValidationError {
                            path: format!("{path}.extra_body"),
                            message: "must be an object".into(),
                        });
                    }
                }
            }
            if model.when_thinking_enabled.is_some() && !model.supports_thinking {
                errs.push(ValidationError {
                    path: format!("models.{}.supports_thinking", model.id),
                    message: "must be true when `when_thinking_enabled` is configured".into(),
                });
            }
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
                    continue;
                }
                if !model_id_lookup.contains(fallback.as_str()) {
                    errs.push(ValidationError {
                        path: format!("models.{}.fallbacks", model.id),
                        message: format!("unknown fallback model `{fallback}`"),
                    });
                }
            }
        }
    }

    fn validate_server(&self, errs: &mut Vec<ValidationError>) {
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
        if let Some(public_url) = self.server.public_url.as_deref() {
            let parsed = url::Url::parse(public_url.trim());
            if public_url.trim().is_empty()
                || parsed.as_ref().map_or(true, |url| {
                    !matches!(url.scheme(), "http" | "https")
                        || url.host_str().is_none()
                        || !url.username().is_empty()
                        || url.password().is_some()
                })
            {
                errs.push(ValidationError {
                    path: "server.public_url".into(),
                    message: "must be an absolute HTTP(S) URL without credentials".into(),
                });
            }
        }
        if self.server.peer_name.trim().is_empty() || self.server.peer_name.trim().len() > 120 {
            errs.push(ValidationError {
                path: "server.peer_name".into(),
                message: "must contain between 1 and 120 bytes".into(),
            });
        }
        if self.server.port == 0 {
            errs.push(ValidationError {
                path: "server.port".into(),
                message: "must be a TCP port in 1..=65535".into(),
            });
        }
        if self.server.bind.trim().is_empty()
            || self
                .server
                .bind
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            errs.push(ValidationError {
                path: "server.bind".into(),
                message: "must be a non-empty host without whitespace".into(),
            });
        }
        if !(1..=4_096).contains(&self.server.max_in_flight_runs) {
            errs.push(ValidationError {
                path: "server.max_in_flight_runs".into(),
                message: "must be between 1 and 4096".into(),
            });
        }
    }

    fn validate_orchestrator(&self, errs: &mut Vec<ValidationError>) {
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
        // AUTO-15: mirror the bounds enforced again by AutoReviewConfig::validate
        // in the orchestrator so a bad operator value fails at config load.
        if !(60..=86_400).contains(&self.orchestrator.auto_review_min_age_secs) {
            errs.push(ValidationError {
                path: "orchestrator.auto_review_min_age_secs".into(),
                message: "must be between 60 and 86400 seconds".into(),
            });
        }
        if self.orchestrator.auto_review_max_attempts > 10 {
            errs.push(ValidationError {
                path: "orchestrator.auto_review_max_attempts".into(),
                message: "must not exceed 10".into(),
            });
        }
    }

    fn validate_verification_recipes(&self, errs: &mut Vec<ValidationError>) {
        if self.orchestrator.verification_recipes.len() > 64 {
            errs.push(ValidationError {
                path: "orchestrator.verification_recipes".into(),
                message: "must contain at most 64 trusted verification recipes".into(),
            });
        }
        let mut verification_criteria = std::collections::BTreeSet::new();
        for (index, recipe) in self.orchestrator.verification_recipes.iter().enumerate() {
            let path = format!("orchestrator.verification_recipes[{index}]");
            if recipe.criterion.trim().is_empty() || recipe.criterion.len() > 16 * 1024 {
                errs.push(ValidationError {
                    path: format!("{path}.criterion"),
                    message: "must be non-empty and at most 16 KiB".into(),
                });
            }
            if !verification_criteria.insert(recipe.criterion.trim()) {
                errs.push(ValidationError {
                    path: format!("{path}.criterion"),
                    message: "each acceptance criterion may have only one verification recipe"
                        .into(),
                });
            }
            if recipe.program.trim().is_empty()
                || recipe.program.len() > 512
                || recipe.program.contains(['\0', '\r', '\n'])
            {
                errs.push(ValidationError {
                    path: format!("{path}.program"),
                    message:
                        "must be non-empty, at most 512 bytes, and contain no control characters"
                            .into(),
                });
            }
            if recipe.args.len() > 128
                || recipe
                    .args
                    .iter()
                    .any(|argument| argument.len() > 8 * 1024 || argument.contains('\0'))
            {
                errs.push(ValidationError {
                    path: format!("{path}.args"),
                    message: "must contain at most 128 arguments, each at most 8 KiB and without NUL bytes".into(),
                });
            }
            if recipe.timeout_ms == 0 || recipe.timeout_ms > 600_000 {
                errs.push(ValidationError {
                    path: format!("{path}.timeout_ms"),
                    message: "must be between 1 and 600000 ms".into(),
                });
            }
            if recipe.cwd.as_deref().is_some_and(|cwd| {
                let path = Path::new(cwd);
                cwd.len() > 1024
                    || cwd.contains('\0')
                    || path.is_absolute()
                    || path.components().any(|component| {
                        matches!(
                            component,
                            std::path::Component::ParentDir
                                | std::path::Component::RootDir
                                | std::path::Component::Prefix(_)
                        )
                    })
            }) {
                errs.push(ValidationError {
                    path: format!("{path}.cwd"),
                    message: "must be a workspace-relative path of at most 1024 bytes without parent traversal or NUL bytes".into(),
                });
            }
        }
    }

    fn validate_delegation_and_tools(&self, errs: &mut Vec<ValidationError>) {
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
                "none"
                    | "false"
                    | "disabled"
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
        if !(1_000..=1_000_000).contains(&self.delegation.batch_max_result_chars) {
            errs.push(ValidationError {
                path: "delegation.batch_max_result_chars".into(),
                message: "must be between 1000 and 1000000 characters".into(),
            });
        }
        if !(1..=10).contains(&self.delegation.batch_max_attempts) {
            errs.push(ValidationError {
                path: "delegation.batch_max_attempts".into(),
                message: "must be between 1 and 10 attempts".into(),
            });
        }
        if !(64..=100_000).contains(&self.delegation.batch_result_preview_chars)
            || self.delegation.batch_result_preview_chars > self.delegation.batch_max_result_chars
        {
            errs.push(ValidationError {
                path: "delegation.batch_result_preview_chars".into(),
                message: "must be between 64 and 100000 characters and no greater than batch_max_result_chars".into(),
            });
        }
        if self.delegation.max_spawn_depth > 4 {
            errs.push(ValidationError {
                path: "delegation.max_spawn_depth".into(),
                message: "must be between 0 and 4".into(),
            });
        }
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
            if let Some(task_tools) = server.task_tools.as_ref() {
                if let Err(error) = task_tools.validate() {
                    errs.push(ValidationError {
                        path: format!("tools.mcp_servers.{}.task_tools", server.id),
                        message: error,
                    });
                }
            }
        }
        if let Err(error) = self.tools.mcp_tasks.validate() {
            errs.push(ValidationError {
                path: "tools.mcp_tasks".into(),
                message: error,
            });
        }
        if let Err(error) = self.tools.realtime_voice.validate() {
            errs.push(ValidationError {
                path: "tools.realtime_voice".into(),
                message: error,
            });
        }
        errs.extend(self.tools.validate());
    }

    fn validate_workspace_roots(&self, errs: &mut Vec<ValidationError>) {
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
    }

    fn validate_memory_retention(&self, errs: &mut Vec<ValidationError>) {
        if self.memory.retention_days > 36_500 {
            errs.push(ValidationError {
                path: "memory.retention_days".into(),
                message: "must not exceed 36500 days".into(),
            });
        }
        for (memory_type, days) in &self.memory.type_retention_days {
            if !MEMORY_TYPE_KEYS.contains(&memory_type.as_str()) {
                errs.push(ValidationError {
                    path: format!("memory.type_retention_days.{memory_type}"),
                    message: "must be one of the stable memory type names".into(),
                });
            }
            if *days > 36_500 {
                errs.push(ValidationError {
                    path: format!("memory.type_retention_days.{memory_type}"),
                    message: "must not exceed 36500 days (zero means no automatic expiry)".into(),
                });
            }
        }
    }

    fn validate_security_risk_policies(&self, errs: &mut Vec<ValidationError>) {
        for (setting, policies) in [
            ("type_capture_enabled", &self.memory.type_capture_enabled),
            (
                "type_retrieval_enabled",
                &self.memory.type_retrieval_enabled,
            ),
        ] {
            for memory_type in policies.keys() {
                if !MEMORY_TYPE_KEYS.contains(&memory_type.as_str()) {
                    errs.push(ValidationError {
                        path: format!("memory.{setting}.{memory_type}"),
                        message: "must be one of the stable memory type names".into(),
                    });
                }
            }
        }
    }

    fn validate_security_shell_policy(&self, errs: &mut Vec<ValidationError>) {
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
            #[cfg(windows)]
            if !self.security.sandbox_network_access {
                errs.push(ValidationError {
                    path: "security.sandbox_network_access".into(),
                    message: "the Windows restricted-token backend cannot enforce deny-network or proxy-only sandbox policies".into(),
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
    }

    fn validate_shell_allowlist(&self, errs: &mut Vec<ValidationError>) {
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
    }

    fn validate_memory_limits(&self, errs: &mut Vec<ValidationError>) {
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
    }
}

fn per_user_config_candidates(
    appdata: Option<&std::ffi::OsStr>,
    xdg_config_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(appdata) = appdata {
        let user_config = PathBuf::from(appdata).join("phoenix");
        candidates.push(user_config.join("config.toml"));
        candidates.push(user_config.join("phoenix.toml"));
    }
    let user_config = xdg_config_home
        .map(PathBuf::from)
        .map(|root| root.join("phoenix"))
        .or_else(|| home.map(|root| PathBuf::from(root).join(".config").join("phoenix")));
    if let Some(user_config) = user_config {
        candidates.push(user_config.join("config.toml"));
        candidates.push(user_config.join("phoenix.toml"));
    }
    candidates
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_bind")]
    pub bind: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_max_in_flight_runs")]
    pub max_in_flight_runs: usize,
    /// Optional machine credential for the API.
    ///
    /// A non-empty value is accepted as a bearer token by the auth
    /// middleware; when `[auth] enabled` is false it is also mandatory for
    /// ordinary `/api/*` requests, loopback included (health probes and the
    /// public auth/peer handshake routes excepted). `env:PHOENIX_API_TOKEN`
    /// resolves from the environment at load time. `None` preserves the
    /// loopback-only unauthenticated behavior.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "serde_optional_secret::deserialize",
        serialize_with = "serde_optional_secret::serialize"
    )]
    pub api_token: Option<Secret>,
    #[serde(default)]
    pub cors_origins: Vec<String>,
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default = "default_peer_name")]
    pub peer_name: String,
}

fn default_peer_name() -> String {
    defaults::configured("defaults.peer_name", "Phoenix".to_owned())
}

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
    known.push("profiles".to_string());
    known.sort();
    known.dedup();
    known
}

/// Layer the canonical topology variables over the TOML table. `ports.rs`
/// applies the same variables to every derived URL; without this step a
/// checked-in `server.bind`/`server.port` (for example from the shipped
/// template) would win over the environment and the server would listen on a
/// different address from the one announced to clients.
fn apply_topology_env_overrides(
    table: &mut toml::Value,
    host: Option<&str>,
    port: Option<&str>,
) -> Result<(), ConfigError> {
    let invalid = |path: &str, message: String| {
        ConfigError::Validation(vec![ValidationError {
            path: path.into(),
            message,
        }])
    };
    let toml::Value::Table(root) = table else {
        return Ok(());
    };
    if host.is_none() && port.is_none() {
        return Ok(());
    }
    if !root.contains_key("server") {
        root.insert(
            "server".into(),
            toml::Value::Table(toml::map::Map::default()),
        );
    }
    let server = root
        .get_mut("server")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| invalid("server", "`server` must be a table".into()))?;
    if let Some(raw) = host {
        let host = raw.trim();
        if host.is_empty() {
            return Err(invalid(
                "server.bind",
                "PHOENIX_HOST must not be empty".into(),
            ));
        }
        server.insert("bind".into(), toml::Value::String(host.to_string()));
    }
    if let Some(raw) = port {
        let port = raw.trim().parse::<u16>().map_err(|_| {
            invalid(
                "server.port",
                "PHOENIX_PORT must be a TCP port in 1..=65535".into(),
            )
        })?;
        if port == 0 {
            return Err(invalid(
                "server.port",
                "PHOENIX_PORT must be a TCP port in 1..=65535".into(),
            ));
        }
        server.insert("port".into(), toml::Value::Integer(i64::from(port)));
    }
    Ok(())
}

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

const LLM_FILE_VERSION: u64 = 1;

fn llm_validation(field: &str, message: impl Into<String>) -> ConfigError {
    ConfigError::Validation(vec![ValidationError {
        path: format!("llm.{field}"),
        message: message.into(),
    }])
}

fn llm_error(path: &Path, field: &str, message: impl Into<String>) -> ConfigError {
    ConfigError::Validation(vec![ValidationError {
        path: format!("llm.{field}"),
        message: format!("{}: {}", path.display(), message.into()),
    }])
}

/// The `[llm]` settings that drive the separate LLM file.
struct LlmFileSettings {
    file: String,
    profile: Option<String>,
    require_env_keys: bool,
}

/// Read the `[llm]` table, returning `None` when the separate file is disabled.
fn llm_file_settings(root: &toml::Value) -> Result<Option<LlmFileSettings>, ConfigError> {
    let Some(llm) = root.get("llm") else {
        return Ok(None);
    };
    let table = llm
        .as_table()
        .ok_or_else(|| llm_validation("llm", "`[llm]` must be a table"))?;
    let enabled = match table.get("enabled") {
        None => false,
        Some(toml::Value::Boolean(value)) => *value,
        Some(_) => {
            return Err(llm_validation(
                "enabled",
                "`llm.enabled` must be true or false",
            ));
        }
    };
    if !enabled {
        return Ok(None);
    }
    let file = match table.get("file") {
        None => default_llm_file(),
        Some(toml::Value::String(value)) if !value.trim().is_empty() => value.clone(),
        Some(_) => {
            return Err(llm_validation(
                "file",
                "`llm.file` must be a non-empty path string",
            ));
        }
    };
    let profile = match table.get("profile") {
        None => None,
        Some(toml::Value::String(value)) => Some(value.clone()),
        Some(_) => return Err(llm_validation("profile", "`llm.profile` must be a string")),
    };
    let require_env_keys = match table.get("require_env_keys") {
        None => true,
        Some(toml::Value::Boolean(value)) => *value,
        Some(_) => {
            return Err(llm_validation(
                "require_env_keys",
                "`llm.require_env_keys` must be true or false",
            ));
        }
    };
    Ok(Some(LlmFileSettings {
        file,
        profile,
        require_env_keys,
    }))
}

fn apply_llm_file(
    config_path: &Path,
    root: &mut toml::Value,
    cli_profile: Option<&str>,
) -> Result<Option<String>, ConfigError> {
    let Some(settings) = llm_file_settings(root)? else {
        return Ok(None);
    };
    let LlmFileSettings {
        file,
        profile: settings_profile,
        require_env_keys,
    } = settings;

    let configured = Path::new(&file);
    let path = if configured.is_absolute() {
        configured.to_path_buf()
    } else {
        config_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(configured)
    };
    let contents = std::fs::read_to_string(&path).map_err(|error| ConfigError::Io {
        path: path.display().to_string(),
        message: format!("{error}; the separate LLM file is enabled by `[llm] enabled = true`"),
    })?;
    let mut document = parse_llm_document(&path, &contents)?;
    let object = document
        .as_object_mut()
        .ok_or_else(|| llm_error(&path, "root", "the document root must be a mapping/object"))?;

    if let Some(version) = object.remove("version") {
        let version = version
            .as_u64()
            .ok_or_else(|| llm_error(&path, "version", "`version` must be an integer"))?;
        if version != LLM_FILE_VERSION {
            return Err(llm_error(
                &path,
                "version",
                format!(
                    "unsupported version {version}; this Phoenix understands version {LLM_FILE_VERSION}"
                ),
            ));
        }
    }
    let file_profile = match object.remove("profile") {
        None | Some(JsonValue::Null) => None,
        Some(JsonValue::String(value)) if !value.trim().is_empty() => Some(value),
        Some(_) => {
            return Err(llm_error(
                &path,
                "profile",
                "`profile` must be a non-empty string",
            ));
        }
    };
    let defaults = object
        .remove("defaults")
        .unwrap_or_else(|| JsonValue::Object(serde_json::Map::new()));
    if !defaults.is_object() {
        return Err(llm_error(&path, "defaults", "`defaults` must be a mapping"));
    }
    let profiles = object.remove("profiles");

    let (mut layer, specific_intent, applied_profile) = if let Some(profiles) = profiles {
        select_llm_profile(
            object,
            &profiles,
            &defaults,
            cli_profile,
            settings_profile,
            file_profile,
            &path,
        )?
    } else {
        let specific = JsonValue::Object(object.clone());
        let specific_intent = embeddings_intent(&specific);
        (
            deep_merge_json(defaults.clone(), specific),
            specific_intent,
            None,
        )
    };

    let force_local_embeddings = match specific_intent {
        EmbeddingIntent::Local => true,
        EmbeddingIntent::Remote => false,
        EmbeddingIntent::Unspecified => embeddings_intent(&defaults) == EmbeddingIntent::Local,
    };

    normalize_llm_layer(&mut layer, &path, require_env_keys)?;
    drop_json_nulls(&mut layer);
    let layer: toml::Value = serde_json::from_value(layer).map_err(|error| {
        llm_error(
            &path,
            "root",
            format!("the document cannot be represented as configuration: {error}"),
        )
    })?;
    // A default model set in both places used to be resolved by whichever file
    // happened to be merged last. Fail loudly so there is exactly one source.
    if let (Some(toml_default), Some(llm_default)) = (
        root.get("default_model").and_then(toml::Value::as_str),
        layer.get("default_model").and_then(toml::Value::as_str),
    ) {
        if toml_default != llm_default {
            return Err(llm_error(
                &path,
                "default_model",
                format!(
                    "phoenix.toml sets default_model `{toml_default}` but {} sets `{llm_default}`; keep exactly one source of truth",
                    path.display()
                ),
            ));
        }
    }
    *root = deep_merge(root.clone(), layer);
    // A profile that declares models must declare exactly one `default_model`.
    // The removed code guessed one from tags/first-model order, which made the
    // default a second source of truth. Report the unresolved default instead.
    let has_models = root
        .get("models")
        .and_then(toml::Value::as_array)
        .is_some_and(|models| !models.is_empty());
    let has_default = root
        .get("default_model")
        .and_then(toml::Value::as_str)
        .is_some_and(|value| !value.trim().is_empty());
    if has_models && !has_default {
        return Err(llm_error(
            &path,
            "default_model",
            "a profile with models must declare exactly one `default_model`; \
             it may be a model id or an alias resolved by the operator config",
        ));
    }
    if force_local_embeddings {
        clear_remote_embeddings(root);
    }
    Ok(applied_profile)
}

/// Select the active profile from a `profiles` document and merge it over
/// `defaults`.
///
/// Returns the merged layer, the profile-specific embedding intent and the
/// applied profile name.
fn select_llm_profile(
    object: &serde_json::Map<String, JsonValue>,
    profiles: &JsonValue,
    defaults: &JsonValue,
    cli_profile: Option<&str>,
    settings_profile: Option<String>,
    file_profile: Option<String>,
    path: &Path,
) -> Result<(JsonValue, EmbeddingIntent, Option<String>), ConfigError> {
    if let Some(first) = object.keys().min() {
        return Err(llm_error(
            path,
            first,
            "when `profiles` is used, shared settings belong under `defaults` and \
             profile-specific settings under `profiles.<name>`",
        ));
    }
    let profiles = profiles
        .as_object()
        .ok_or_else(|| llm_error(path, "profiles", "`profiles` must be a mapping of profiles"))?;
    let selected = cli_profile
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            std::env::var("PHOENIX_LLM_PROFILE")
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .or(settings_profile)
        .or(file_profile)
        .unwrap_or_else(|| "default".to_string());
    let profile = profiles.get(&selected).ok_or_else(|| {
        let mut names = profiles.keys().cloned().collect::<Vec<_>>();
        names.sort();
        llm_error(
            path,
            "profiles",
            format!(
                "profile `{selected}` does not exist; available profiles: {}",
                names.join(", ")
            ),
        )
    })?;
    if !profile.is_object() {
        return Err(llm_error(
            path,
            &format!("profiles.{selected}"),
            "a profile must be a mapping",
        ));
    }
    Ok((
        deep_merge_json(defaults.clone(), profile.clone()),
        embeddings_intent(profile),
        Some(selected),
    ))
}

fn parse_llm_document(path: &Path, contents: &str) -> Result<JsonValue, ConfigError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "yaml" | "yml" => serde_yaml::from_str(contents).map_err(|error| ConfigError::Parse {
            path: path.display().to_string(),
            message: error.to_string(),
        }),
        "json" => serde_json::from_str(contents).map_err(|error| ConfigError::Parse {
            path: path.display().to_string(),
            message: error.to_string(),
        }),
        "toml" => {
            let value =
                toml::from_str::<toml::Value>(contents).map_err(|error| ConfigError::Parse {
                    path: path.display().to_string(),
                    message: error.to_string(),
                })?;
            serde_json::to_value(value).map_err(|error| ConfigError::Parse {
                path: path.display().to_string(),
                message: error.to_string(),
            })
        }
        _ => Err(llm_error(
            path,
            "file",
            "unsupported extension; use `.yaml`, `.yml`, `.json` or `.toml`",
        )),
    }
}

fn deep_merge_json(base: JsonValue, layer: JsonValue) -> JsonValue {
    match (base, layer) {
        (JsonValue::Object(mut base), JsonValue::Object(layer)) => {
            for (key, value) in layer {
                let merged = match base.remove(&key) {
                    Some(existing) => deep_merge_json(existing, value),
                    None => value,
                };
                base.insert(key, merged);
            }
            JsonValue::Object(base)
        }
        (_, layer) => layer,
    }
}

fn drop_json_nulls(value: &mut JsonValue) {
    match value {
        JsonValue::Object(object) => {
            object.retain(|_, value| !value.is_null());
            for value in object.values_mut() {
                drop_json_nulls(value);
            }
        }
        JsonValue::Array(items) => {
            items.retain(|value| !value.is_null());
            for value in items {
                drop_json_nulls(value);
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmbeddingIntent {
    Local,
    Remote,
    Unspecified,
}

fn embeddings_intent(layer: &JsonValue) -> EmbeddingIntent {
    let Some(embeddings) = layer.get("embeddings").and_then(JsonValue::as_object) else {
        return EmbeddingIntent::Unspecified;
    };
    if embeddings.get("enabled").and_then(JsonValue::as_bool) == Some(false) {
        return EmbeddingIntent::Local;
    }
    let remote = ["provider", "model", "base_url"]
        .iter()
        .any(|key| embeddings.contains_key(*key));
    if embeddings.get("local").and_then(JsonValue::as_bool) == Some(true) && !remote {
        return EmbeddingIntent::Local;
    }
    if remote {
        return EmbeddingIntent::Remote;
    }
    EmbeddingIntent::Unspecified
}

fn clear_remote_embeddings(root: &mut toml::Value) {
    let Some(root) = root.as_table_mut() else {
        return;
    };
    let Some(toml::Value::Table(memory)) = root.get_mut("memory") else {
        return;
    };
    memory.remove("embedding_provider");
    memory.remove("embedding_model");
    memory.remove("embedding_base_url");
}

fn json_string(
    object: &serde_json::Map<String, JsonValue>,
    key: &str,
) -> Result<Option<String>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn json_bool(
    object: &serde_json::Map<String, JsonValue>,
    key: &str,
) -> Result<Option<bool>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("`{key}` must be true or false")),
    }
}

fn json_string_list(
    object: &serde_json::Map<String, JsonValue>,
    key: &str,
) -> Result<Option<Vec<String>>, String> {
    match object.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(value)) => Ok(Some(vec![value.clone()])),
        Some(JsonValue::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("`{key}` must contain only strings"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(format!("`{key}` must be a string or a list of strings")),
    }
}

fn nested_object<'a>(
    object: &'a mut serde_json::Map<String, JsonValue>,
    key: &str,
    path: &Path,
) -> Result<&'a mut serde_json::Map<String, JsonValue>, ConfigError> {
    if !object.contains_key(key) {
        object.insert(key.to_string(), JsonValue::Object(serde_json::Map::new()));
    }
    object
        .get_mut(key)
        .and_then(JsonValue::as_object_mut)
        .ok_or_else(|| llm_error(path, key, format!("`{key}` must be a mapping")))
}

#[derive(Clone)]
struct ProviderPreset {
    kind: &'static str,
    base_url: String,
    api_key_env: &'static str,
}

/// Process-wide index of provider presets declared by the editable authority
/// (`config/providers.toml`). Built once from the already-loaded model-config
/// snapshot and cached so repeated `Config::load` calls never re-read or
/// re-parse the authority.
struct RuntimePresetIndex {
    by_id: BTreeMap<String, ProviderPreset>,
}

static PRESETS_FROM_AUTHORITY: std::sync::OnceLock<RuntimePresetIndex> = std::sync::OnceLock::new();

/// Resolves `name` against the runtime provider authority first. Only when the
/// authority has no record for the id/alias does the historical literal table
/// (kept below, unchanged) supply the preset. This keeps every existing preset
/// name working while making new `providers.toml` entries usable immediately.
fn provider_preset(name: &str) -> Option<ProviderPreset> {
    PRESETS_FROM_AUTHORITY
        .get_or_init(runtime_preset_index)
        .by_id
        .get(name)
        .cloned()
        .or_else(|| legacy_provider_preset(name))
}

/// The compatibility shim: the original literal preset table. Kept byte-for-byte
/// in behaviour (all 15 arms, the `gemini`/`google` alias and the two
/// `openai_compatible`/`custom` spellings) for providers the authority does not
/// declare.
fn legacy_provider_preset(name: &str) -> Option<ProviderPreset> {
    let preset = match name {
        "openrouter" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://openrouter.ai/api".to_string(),
            api_key_env: "OPENROUTER_API_KEY",
        },
        "openai" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.openai.com".to_string(),
            api_key_env: "OPENAI_API_KEY",
        },
        "anthropic" => ProviderPreset {
            kind: "anthropic",
            base_url: "https://api.anthropic.com".to_string(),
            api_key_env: "ANTHROPIC_API_KEY",
        },
        "gemini" | "google" => ProviderPreset {
            kind: "gemini",
            base_url: "https://generativelanguage.googleapis.com".to_string(),
            api_key_env: "GEMINI_API_KEY",
        },
        "ollama" => ProviderPreset {
            kind: "ollama",
            base_url: ports::ollama_base_url(),
            api_key_env: "",
        },
        "lmstudio" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: ports::lm_studio_base_url(),
            api_key_env: "",
        },
        "groq" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.groq.com/openai".to_string(),
            api_key_env: "GROQ_API_KEY",
        },
        "deepseek" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.deepseek.com".to_string(),
            api_key_env: "DEEPSEEK_API_KEY",
        },
        "mistral" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.mistral.ai".to_string(),
            api_key_env: "MISTRAL_API_KEY",
        },
        "together" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.together.xyz".to_string(),
            api_key_env: "TOGETHER_API_KEY",
        },
        "fireworks" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.fireworks.ai/inference".to_string(),
            api_key_env: "FIREWORKS_API_KEY",
        },
        "xai" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.x.ai".to_string(),
            api_key_env: "XAI_API_KEY",
        },
        "cerebras" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.cerebras.ai".to_string(),
            api_key_env: "CEREBRAS_API_KEY",
        },
        "perplexity" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: "https://api.perplexity.ai".to_string(),
            api_key_env: "PERPLEXITY_API_KEY",
        },
        "openai_compatible" | "custom" => ProviderPreset {
            kind: "open_ai_compatible",
            base_url: String::new(),
            api_key_env: "",
        },
        _ => return None,
    };
    Some(preset)
}

/// Builds the runtime index. The generated catalog snapshot is consulted first:
/// `ModelConfigHandle::snapshot()` is the authoritative, atomically swapped view
/// of `providers.toml`, and `ResolvedCatalog::provider_for` resolves both ids and
/// declared aliases. When no snapshot can be built (for example while the
/// operator config is incomplete), the same authority file is read directly as
/// `toml::Value` — a tolerant reader that ignores keys the typed schema does not
/// yet model (`extra_env`, `[shared_env]`). Neither path embeds config bytes.
fn runtime_preset_index() -> RuntimePresetIndex {
    let mut by_id: BTreeMap<String, ProviderPreset> = BTreeMap::new();

    if let Ok(snapshot) = model_config::load() {
        for (id, entry) in snapshot.catalog.providers() {
            let preset = ProviderPreset {
                kind: runtime_wire_kind(entry.wire_protocol),
                base_url: entry.base_url.clone(),
                api_key_env: runtime_static_str(entry.api_key_env.as_deref().unwrap_or("")),
            };
            by_id.insert(id.clone(), preset.clone());
            for alias in &entry.aliases {
                by_id.insert(alias.clone(), preset.clone());
            }
        }
    }

    if by_id.is_empty() {
        if let Ok(sources) = model_config::locator::discover() {
            by_id = runtime_presets_from_toml(&sources.providers);
        }
    }

    RuntimePresetIndex { by_id }
}

fn runtime_presets_from_toml(path: &Path) -> BTreeMap<String, ProviderPreset> {
    let mut by_id = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(path) else {
        return by_id;
    };
    let Ok(authority) = toml::from_str::<toml::Value>(&text) else {
        return by_id;
    };
    let Some(providers) = authority.get("providers").and_then(toml::Value::as_array) else {
        return by_id;
    };

    for provider in providers {
        let Some(id) = provider.get("id").and_then(toml::Value::as_str) else {
            continue;
        };
        let preset = ProviderPreset {
            kind: runtime_wire_kind_str(
                provider
                    .get("wire_protocol")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(""),
            ),
            base_url: provider
                .get("base_url")
                .and_then(toml::Value::as_str)
                .unwrap_or("")
                .to_string(),
            api_key_env: runtime_static_str(
                provider
                    .get("api_key_env")
                    .and_then(toml::Value::as_str)
                    .unwrap_or(""),
            ),
        };
        by_id.insert(id.to_string(), preset.clone());
        let aliases = provider
            .get("aliases")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str);
        for alias in aliases {
            by_id.insert(alias.to_string(), preset.clone());
        }
    }
    by_id
}

fn runtime_wire_kind(protocol: phoenix_model_config::schema::WireProtocol) -> &'static str {
    use phoenix_model_config::schema::WireProtocol;
    match protocol {
        WireProtocol::Anthropic => "anthropic",
        WireProtocol::Gemini => "gemini",
        WireProtocol::Ollama => "ollama",
        // The legacy preset vocabulary has no distinct entries for the newer
        // wire variants; they are OpenAI-compatible at this shim's boundary.
        // The wildcard also keeps future authority-only variants compiling.
        _ => "open_ai_compatible",
    }
}

fn runtime_wire_kind_str(protocol: &str) -> &'static str {
    match protocol {
        value if value.starts_with("anthropic") => "anthropic",
        "gemini" => "gemini",
        "ollama" => "ollama",
        _ => "open_ai_compatible",
    }
}

/// `ProviderPreset` keeps its historical `&'static str` fields. Runtime names
/// are interned once per distinct value (the index is built once), so this
/// bounded leak is the compatibility cost of keeping the public shape intact.
fn runtime_static_str(value: &str) -> &'static str {
    if value.is_empty() {
        ""
    } else {
        Box::leak(value.to_owned().into_boxed_str())
    }
}

const PROVIDER_KEYS: &[&str] = &[
    "id",
    "enabled",
    "kind",
    "wire_api",
    "profile",
    "base_url",
    "api_key",
    "api_key_env",
    "timeout_ms",
    "max_retries",
    "retry_base_delay_ms",
    "retry_max_delay_ms",
    "retry_jitter",
    "headers",
    "cache_enabled",
    "cache_ttl_secs",
    "context_window",
    "vision_model",
    "generation_model",
];

/// Normalized provider entries plus per-provider extra environment keys.
type NormalizedProviders = (Vec<JsonValue>, BTreeMap<String, Vec<String>>);

fn normalize_providers(
    value: JsonValue,
    defaults: &serde_json::Map<String, JsonValue>,
    path: &Path,
    require_env_keys: bool,
) -> Result<NormalizedProviders, ConfigError> {
    let entries = collect_provider_entries(value, path)?;

    let mut providers = Vec::new();
    let mut extra_keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for (id, entry) in entries {
        if id.trim().is_empty() {
            return Err(llm_error(
                path,
                "providers",
                "a provider id must not be empty",
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(llm_error(
                path,
                &format!("providers.{id}"),
                "the provider id appears more than once",
            ));
        }
        let entry = match entry {
            JsonValue::String(preset) => {
                let mut object = serde_json::Map::new();
                object.insert("preset".into(), JsonValue::String(preset));
                JsonValue::Object(object)
            }
            other => other,
        };
        let entry = entry.as_object().ok_or_else(|| {
            llm_error(
                path,
                &format!("providers.{id}"),
                "a provider must be a mapping (or a preset name)",
            )
        })?;

        let mut object = defaults.clone();
        for (key, value) in entry {
            object.insert(key.clone(), value.clone());
        }

        let preset = resolve_provider_preset(&mut object, &id, path)?;

        object.insert("id".into(), JsonValue::String(id.clone()));
        if !object.contains_key("enabled") {
            object.insert("enabled".into(), JsonValue::Bool(true));
        }
        if let Some(ref preset) = preset {
            if !object.contains_key("kind") {
                object.insert("kind".into(), JsonValue::String(preset.kind.into()));
            }
            if !object.contains_key("base_url") && !preset.base_url.is_empty() {
                object.insert(
                    "base_url".into(),
                    JsonValue::String(preset.base_url.clone()),
                );
            }
        }

        let key_envs = collect_key_envs(&mut object, preset.as_ref(), &id, path)?;

        resolve_api_key(
            &mut object,
            &key_envs,
            &id,
            path,
            require_env_keys,
            &mut extra_keys,
        )?;

        for key in object.keys() {
            if !PROVIDER_KEYS.contains(&key.as_str()) {
                return Err(llm_error(
                    path,
                    &format!("providers.{id}.{key}"),
                    format!(
                        "unrecognized provider key `{key}`; recognized keys: {}",
                        PROVIDER_KEYS.join(", ")
                    ),
                ));
            }
        }
        providers.push(JsonValue::Object(object));
    }
    Ok((providers, extra_keys))
}

/// Flatten the mapping or list form of `providers` into `(id, entry)` pairs.
fn collect_provider_entries(
    value: JsonValue,
    path: &Path,
) -> Result<Vec<(String, JsonValue)>, ConfigError> {
    let mut entries: Vec<(String, JsonValue)> = Vec::new();
    match value {
        JsonValue::Null => {}
        JsonValue::Object(map) => {
            for (id, entry) in map {
                entries.push((id, entry));
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                let object = item.as_object().ok_or_else(|| {
                    llm_error(path, "providers", "each provider must be a mapping")
                })?;
                let id = json_string(object, "id")
                    .map_err(|message| llm_error(path, "providers", message))?
                    .ok_or_else(|| {
                        llm_error(path, "providers", "a provider in list form needs an `id`")
                    })?;
                entries.push((id, item));
            }
        }
        _ => {
            return Err(llm_error(
                path,
                "providers",
                "`providers` must be a mapping of id -> provider, or a list",
            ));
        }
    }
    Ok(entries)
}

/// Resolve the `preset`/`type` key of one provider entry.
fn resolve_provider_preset(
    object: &mut serde_json::Map<String, JsonValue>,
    id: &str,
    path: &Path,
) -> Result<Option<ProviderPreset>, ConfigError> {
    let preset_value = match object.remove("preset") {
        Some(value) => Some(value),
        None => object.remove("type"),
    };
    match preset_value {
        None => Ok(None),
        Some(JsonValue::String(name)) => Ok(Some(provider_preset(&name).ok_or_else(|| {
            llm_error(
                path,
                &format!("providers.{id}.preset"),
                format!(
                    "unknown preset `{name}`; known presets: openrouter, openai, anthropic, \
                     gemini, ollama, lmstudio, groq, deepseek, mistral, together, fireworks, \
                     xai, cerebras, perplexity, openai_compatible, custom"
                ),
            )
        })?)),
        Some(_) => Err(llm_error(
            path,
            &format!("providers.{id}.preset"),
            "`preset` must be a string",
        )),
    }
}

/// Read `api_key_env` from the entry, falling back to the preset default.
fn collect_key_envs(
    object: &mut serde_json::Map<String, JsonValue>,
    preset: Option<&ProviderPreset>,
    id: &str,
    path: &Path,
) -> Result<Vec<String>, ConfigError> {
    let mut key_envs: Vec<String> = Vec::new();
    if let Some(value) = object.remove("api_key_env") {
        match value {
            JsonValue::String(name) => key_envs.push(normalize_env_reference(&name)),
            JsonValue::Array(items) => {
                for item in items {
                    let name = item.as_str().ok_or_else(|| {
                        llm_error(
                            path,
                            &format!("providers.{id}.api_key_env"),
                            "every entry must be an environment variable name",
                        )
                    })?;
                    key_envs.push(normalize_env_reference(name));
                }
            }
            _ => {
                return Err(llm_error(
                    path,
                    &format!("providers.{id}.api_key_env"),
                    "`api_key_env` must be a name or a list of names",
                ));
            }
        }
    } else if let Some(preset) = preset.filter(|preset| !preset.api_key_env.is_empty()) {
        key_envs.push(preset.api_key_env.to_string());
    } else {
        // No preset default and no explicit api_key_env: nothing to add.
    }
    Ok(key_envs)
}

/// Validate the inline key (refused when `require_env_keys`) or resolve the
/// first environment key into `api_key`, recording the rest in `extra_keys`.
fn resolve_api_key(
    object: &mut serde_json::Map<String, JsonValue>,
    key_envs: &[String],
    id: &str,
    path: &Path,
    require_env_keys: bool,
    extra_keys: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), ConfigError> {
    if let Some(inline) = object.get("api_key") {
        if !inline.is_string() {
            return Err(llm_error(
                path,
                &format!("providers.{id}.api_key"),
                "`api_key` must be a string",
            ));
        }
        if require_env_keys {
            return Err(llm_error(
                path,
                &format!("providers.{id}.api_key"),
                "inline API keys are refused; put the secret in `.env` and use \
                 `api_key_env: ENV_NAME` instead",
            ));
        }
    } else if let Some(first) = key_envs.first() {
        let enabled = object
            .get("enabled")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true);
        let is_set = std::env::var(first).is_ok_and(|value| !value.trim().is_empty());
        if !is_set && enabled {
            return Err(llm_error(
                path,
                &format!("providers.{id}.api_key_env"),
                format!(
                    "environment variable `{first}` is not set; add `{first}=...` to `.env` \
                     (or export it) and restart"
                ),
            ));
        }
        if is_set {
            object.insert("api_key".into(), JsonValue::String(format!("env:{first}")));
            if let Some(rest) = key_envs.get(1..).filter(|rest| !rest.is_empty()) {
                extra_keys.insert(
                    id.to_string(),
                    rest.iter().map(|name| format!("env:{name}")).collect(),
                );
            }
        }
    } else {
        // No inline key and no environment key: nothing to resolve.
    }
    Ok(())
}

fn normalize_env_reference(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix("env:") {
        return name.trim().to_string();
    }
    if let Some(name) = raw
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
    {
        return name.trim().to_string();
    }
    raw.strip_prefix('$').unwrap_or(raw).trim().to_string()
}

const MODEL_KEYS: &[&str] = &[
    "id",
    "enabled",
    "provider",
    "model",
    "display_name",
    "aliases",
    "context_window",
    "max_output_tokens",
    "capabilities",
    "pricing",
    "tags",
    "fallbacks",
    "fallback_mode",
    "vision",
    "tools",
    "reasoning",
    "json",
    "embeddings",
    "streaming",
    "audio",
    "video",
    "files",
];

fn capability_state(value: &JsonValue, field: &str, path: &Path) -> Result<String, ConfigError> {
    let state = match value {
        JsonValue::Bool(true) => "supported",
        JsonValue::Bool(false) => "unsupported",
        JsonValue::String(value) => value.as_str(),
        _ => {
            return Err(llm_error(
                path,
                field,
                "a capability must be true, false, or one of supported/unsupported/unknown/not_verified",
            ));
        }
    };
    match state {
        "supported" | "unsupported" | "unknown" | "not_verified" => Ok(state.to_string()),
        other => Err(llm_error(
            path,
            field,
            format!(
                "unknown capability state `{other}`; use supported, unsupported, unknown or not_verified"
            ),
        )),
    }
}

fn normalize_model(
    id: &str,
    entry: JsonValue,
    defaults: &serde_json::Map<String, JsonValue>,
    default_provider: Option<&str>,
    provider_ids: &[String],
    path: &Path,
) -> Result<Option<JsonValue>, ConfigError> {
    let field = |name: &str| format!("models.{id}.{name}");
    let entry = match entry {
        JsonValue::String(model) => {
            let mut object = serde_json::Map::new();
            object.insert("model".into(), JsonValue::String(model));
            JsonValue::Object(object)
        }
        other => other,
    };
    let entry = entry.as_object().ok_or_else(|| {
        llm_error(
            path,
            &format!("models.{id}"),
            "a model must be a mapping (or a model name string)",
        )
    })?;
    let mut object = defaults.clone();
    for (key, value) in entry {
        let merged = match object.remove(key) {
            Some(base) => deep_merge_json(base, value.clone()),
            None => value.clone(),
        };
        object.insert(key.clone(), merged);
    }

    if let Some(enabled) = json_bool(&object, "enabled")
        .map_err(|message| llm_error(path, &field("enabled"), message))?
    {
        if !enabled {
            return Ok(None);
        }
    }
    object.remove("enabled");
    object.insert("id".into(), JsonValue::String(id.to_string()));

    let provider = match json_string(&object, "provider")
        .map_err(|message| llm_error(path, &field("provider"), message))?
    {
        Some(provider) if !provider.trim().is_empty() => provider,
        _ => default_provider
            .map(str::to_string)
            .or_else(|| match provider_ids {
                [only] => Some(only.clone()),
                _ => None,
            })
            .ok_or_else(|| {
                llm_error(
                    path,
                    &field("provider"),
                    "a model needs `provider`, or a `default_provider` shared by all models",
                )
            })?,
    };
    object.insert("provider".into(), JsonValue::String(provider));
    if object
        .get("model")
        .and_then(JsonValue::as_str)
        .is_none_or(str::is_empty)
    {
        object.insert("model".into(), JsonValue::String(id.to_string()));
    }
    if object
        .get("display_name")
        .and_then(JsonValue::as_str)
        .is_none_or(str::is_empty)
    {
        object.insert("display_name".into(), JsonValue::String(id.to_string()));
    }

    for list in ["aliases", "tags", "fallbacks"] {
        if let Some(values) = json_string_list(&object, list)
            .map_err(|message| llm_error(path, &field(list), message))?
        {
            object.insert(
                list.into(),
                JsonValue::Array(values.into_iter().map(JsonValue::String).collect()),
            );
        }
    }

    normalize_capabilities(&mut object, id, path)?;

    normalize_pricing(&mut object, id, path)?;

    for key in object.keys() {
        if !MODEL_KEYS.contains(&key.as_str()) {
            return Err(llm_error(
                path,
                &field(key),
                format!(
                    "unrecognized model key `{key}`; recognized keys: {}",
                    MODEL_KEYS.join(", ")
                ),
            ));
        }
    }
    Ok(Some(JsonValue::Object(object)))
}

/// Fold the capability shorthands into the `capabilities` map and validate
/// every entry against the known capability names.
fn normalize_capabilities(
    object: &mut serde_json::Map<String, JsonValue>,
    model_id: &str,
    path: &Path,
) -> Result<(), ConfigError> {
    let field = |name: &str| format!("models.{model_id}.{name}");
    let shorthand = [
        ("vision", "image_input"),
        ("tools", "tool_calling"),
        ("reasoning", "reasoning"),
        ("json", "structured_output"),
        ("embeddings", "embeddings"),
        ("streaming", "streaming"),
        ("audio", "audio_input"),
        ("video", "video_input"),
        ("files", "file_input"),
    ];
    let has_capabilities = object.contains_key("capabilities");
    let has_shorthand = shorthand.iter().any(|(key, _)| object.contains_key(*key));
    if !has_capabilities && !has_shorthand {
        return Ok(());
    }
    let mut capabilities = match object.remove("capabilities") {
        Some(JsonValue::Object(map)) => map,
        None => serde_json::Map::new(),
        Some(_) => {
            return Err(llm_error(
                path,
                &field("capabilities"),
                "`capabilities` must be a mapping",
            ));
        }
    };
    for (key, target) in shorthand {
        if let Some(value) = object.remove(key) {
            capabilities.insert(
                target.to_string(),
                JsonValue::String(capability_state(&value, &field(key), path)?),
            );
        }
    }
    let preset = Capabilities::default();
    let known = [
        ("text_input", preset.text_input),
        ("text_output", preset.text_output),
        ("image_input", preset.image_input),
        ("image_output", preset.image_output),
        ("audio_input", preset.audio_input),
        ("audio_output", preset.audio_output),
        ("video_input", preset.video_input),
        ("file_input", preset.file_input),
        ("tool_calling", preset.tool_calling),
        ("structured_output", preset.structured_output),
        ("embeddings", preset.embeddings),
        ("rerank", preset.rerank),
        ("reasoning", preset.reasoning),
        ("streaming", preset.streaming),
    ];
    for &(name, state) in &known {
        capabilities
            .entry(name.to_string())
            .or_insert_with(|| JsonValue::String(state.as_str().to_string()));
    }
    let entries = capabilities
        .iter()
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect::<Vec<_>>();
    for (name, value) in entries {
        if !known.iter().any(|(known, _)| *known == name.as_str()) {
            return Err(llm_error(
                path,
                &field(&format!("capabilities.{name}")),
                "unrecognized capability",
            ));
        }
        let normalized = capability_state(&value, &field(&format!("capabilities.{name}")), path)?;
        capabilities.insert(name, JsonValue::String(normalized));
    }
    object.insert("capabilities".into(), JsonValue::Object(capabilities));
    Ok(())
}

/// Validate the `pricing` map and fill the two required per-million prices.
fn normalize_pricing(
    object: &mut serde_json::Map<String, JsonValue>,
    model_id: &str,
    path: &Path,
) -> Result<(), ConfigError> {
    let field = |name: &str| format!("models.{model_id}.{name}");
    let Some(pricing) = object.remove("pricing") else {
        return Ok(());
    };
    let JsonValue::Object(pricing) = pricing else {
        return Err(llm_error(
            path,
            &field("pricing"),
            "`pricing` must be a mapping",
        ));
    };
    let mut normalized = serde_json::Map::new();
    for (key, value) in pricing {
        match key.as_str() {
            "input_per_million" | "output_per_million" | "cached_input_per_million" => {
                if !value.is_number() {
                    return Err(llm_error(
                        path,
                        &field(&format!("pricing.{key}")),
                        "a price must be a number of USD per million tokens",
                    ));
                }
                normalized.insert(key, value);
            }
            other => {
                return Err(llm_error(
                    path,
                    &field(&format!("pricing.{other}")),
                    "unrecognized price; use input_per_million, output_per_million or cached_input_per_million",
                ));
            }
        }
    }
    normalized
        .entry("input_per_million".to_string())
        .or_insert_with(|| JsonValue::from(0.0));
    normalized
        .entry("output_per_million".to_string())
        .or_insert_with(|| JsonValue::from(0.0));
    object.insert("pricing".into(), JsonValue::Object(normalized));
    Ok(())
}

fn normalize_models(
    value: JsonValue,
    defaults: &serde_json::Map<String, JsonValue>,
    default_provider: Option<&str>,
    provider_ids: &[String],
    path: &Path,
) -> Result<Vec<JsonValue>, ConfigError> {
    let mut entries: Vec<(String, JsonValue)> = Vec::new();
    match value {
        JsonValue::Null => {}
        JsonValue::Object(map) => {
            for (id, entry) in map {
                entries.push((id, entry));
            }
        }
        JsonValue::Array(items) => {
            for item in items {
                let object = item
                    .as_object()
                    .ok_or_else(|| llm_error(path, "models", "each model must be a mapping"))?;
                let id = json_string(object, "id")
                    .map_err(|message| llm_error(path, "models", message))?
                    .ok_or_else(|| {
                        llm_error(path, "models", "a model in list form needs an `id`")
                    })?;
                entries.push((id, item));
            }
        }
        _ => {
            return Err(llm_error(
                path,
                "models",
                "`models` must be a mapping of id -> model, or a list",
            ));
        }
    }

    let mut models = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (id, entry) in entries {
        if id.trim().is_empty() {
            return Err(llm_error(path, "models", "a model id must not be empty"));
        }
        if !seen.insert(id.clone()) {
            return Err(llm_error(
                path,
                &format!("models.{id}"),
                "the model id appears more than once",
            ));
        }
        if let Some(model) =
            normalize_model(&id, entry, defaults, default_provider, provider_ids, path)?
        {
            models.push(model);
        }
    }
    Ok(models)
}

const BUDGET_KEYS: &[&str] = &[
    "max_input_tokens",
    "max_output_tokens",
    "max_total_tokens",
    "max_cost_micros",
    "max_cost_usd",
    "max_steps",
    "max_tool_calls",
    "max_wall_clock_secs",
];

fn normalize_budget(value: &JsonValue, path: &Path) -> Result<JsonValue, ConfigError> {
    let budget = value
        .as_object()
        .ok_or_else(|| llm_error(path, "budgets", "`budgets` must be a mapping"))?;
    let mut normalized = serde_json::Map::new();
    for (key, value) in budget {
        if !BUDGET_KEYS.contains(&key.as_str()) {
            return Err(llm_error(
                path,
                &format!("budgets.{key}"),
                format!(
                    "unrecognized budget `{key}`; recognized budgets: {}",
                    BUDGET_KEYS.join(", ")
                ),
            ));
        }
        if key == "max_cost_usd" {
            let usd = value.as_f64().ok_or_else(|| {
                llm_error(
                    path,
                    "budgets.max_cost_usd",
                    "the cost budget must be a number of USD",
                )
            })?;
            if !usd.is_finite() || usd < 0.0 {
                return Err(llm_error(
                    path,
                    "budgets.max_cost_usd",
                    "the cost budget must be a non-negative number",
                ));
            }
            if budget.contains_key("max_cost_micros") {
                return Err(llm_error(
                    path,
                    "budgets",
                    "set `max_cost_usd` or `max_cost_micros`, not both",
                ));
            }
            let micros = (usd * 1_000_000.0).round();
            // `usd` is finite and non-negative; the decimal round-trip keeps the
            // conversion explicit and rejects values that overflow `u64`.
            let micros = micros.to_string().parse::<u64>().map_err(|_| {
                llm_error(path, "budgets.max_cost_usd", "the cost budget is too large")
            })?;
            normalized.insert("max_cost_micros".into(), JsonValue::from(micros));
            continue;
        }
        let number = value.as_u64().ok_or_else(|| {
            llm_error(
                path,
                &format!("budgets.{key}"),
                "a token, step, call or wall-clock budget must be a non-negative integer",
            )
        })?;
        normalized.insert(key.clone(), JsonValue::from(number));
    }
    Ok(JsonValue::Object(normalized))
}

const LLM_SECTIONS: &[&str] = &[
    "agent",
    "auxiliary",
    "memory",
    "tools",
    "delegation",
    "orchestrator",
    "provider_profiles",
];

fn normalize_llm_layer(
    layer: &mut JsonValue,
    path: &Path,
    require_env_keys: bool,
) -> Result<(), ConfigError> {
    const ALLOWED: &[&str] = &[
        "default_model",
        "default_provider",
        "provider_defaults",
        "model_defaults",
        "providers",
        "models",
        "budgets",
        "embeddings",
        "vision",
        "image_generation",
        "agent",
        "auxiliary",
        "memory",
        "tools",
        "delegation",
        "orchestrator",
        "provider_profiles",
    ];
    let object = layer
        .as_object_mut()
        .ok_or_else(|| llm_error(path, "root", "the selected profile must be a mapping"))?;

    for key in object.keys() {
        if !ALLOWED.contains(&key.as_str()) {
            return Err(llm_error(
                path,
                key,
                format!(
                    "unrecognized LLM section `{key}`; recognized sections: {}",
                    ALLOWED.join(", ")
                ),
            ));
        }
    }

    let default_provider = match object.remove("default_provider") {
        None | Some(JsonValue::Null) => None,
        Some(JsonValue::String(value)) if !value.trim().is_empty() => Some(value),
        Some(_) => {
            return Err(llm_error(
                path,
                "default_provider",
                "`default_provider` must be a provider id",
            ));
        }
    };
    let provider_defaults = take_json_object(object, "provider_defaults", path)?;
    let model_defaults = take_json_object(object, "model_defaults", path)?;

    let providers = object
        .remove("providers")
        .unwrap_or_else(|| JsonValue::Array(Vec::new()));
    let (providers, extra_keys) =
        normalize_providers(providers, &provider_defaults, path, require_env_keys)?;
    let provider_ids = providers
        .iter()
        .filter_map(|provider| {
            provider
                .get("id")
                .and_then(JsonValue::as_str)
                .map(str::to_string)
        })
        .collect::<Vec<_>>();
    object.insert("providers".into(), JsonValue::Array(providers));

    let models = object
        .remove("models")
        .unwrap_or_else(|| JsonValue::Array(Vec::new()));
    let models = normalize_models(
        models,
        &model_defaults,
        default_provider.as_deref(),
        &provider_ids,
        path,
    )?;

    // No invented default. A profile that declares models must declare exactly
    // one `default_model` itself; `Config::default_model_id()` is the only
    // resolver and the merged config reports an explicit error when unresolved.
    object.insert("models".into(), JsonValue::Array(models));

    if let Some(budgets) = object.remove("budgets") {
        let budgets = normalize_budget(&budgets, path)?;
        let agent = nested_object(object, "agent", path)?;
        let existing = agent
            .remove("budget")
            .unwrap_or_else(|| JsonValue::Object(serde_json::Map::new()));
        agent.insert("budget".into(), deep_merge_json(existing, budgets));
    }

    normalize_embeddings(object, path)?;

    normalize_modal_settings(object, path)?;

    merge_extra_provider_keys(object, extra_keys, path)?;

    for section in LLM_SECTIONS {
        if let Some(value) = object.get(*section) {
            if !value.is_object() {
                return Err(llm_error(
                    path,
                    section,
                    format!("`{section}` must be a mapping"),
                ));
            }
        }
    }
    Ok(())
}

/// Remove `key` from `object`, yielding an empty map when absent or null.
fn take_json_object(
    object: &mut serde_json::Map<String, JsonValue>,
    key: &str,
    path: &Path,
) -> Result<serde_json::Map<String, JsonValue>, ConfigError> {
    match object.remove(key) {
        None | Some(JsonValue::Null) => Ok(serde_json::Map::new()),
        Some(JsonValue::Object(map)) => Ok(map),
        Some(_) => Err(llm_error(path, key, format!("`{key}` must be a mapping"))),
    }
}

/// Fold the legacy `embeddings` section into the `memory` settings.
fn normalize_embeddings(
    object: &mut serde_json::Map<String, JsonValue>,
    path: &Path,
) -> Result<(), ConfigError> {
    let Some(embeddings) = object.remove("embeddings") else {
        return Ok(());
    };
    let embeddings = embeddings
        .as_object()
        .ok_or_else(|| llm_error(path, "embeddings", "`embeddings` must be a mapping"))?;
    let memory = nested_object(object, "memory", path)?;
    for (key, target) in [
        ("provider", "embedding_provider"),
        ("model", "embedding_model"),
        ("base_url", "embedding_base_url"),
        ("dimensions", "vector_dim"),
        ("timeout_ms", "embedding_timeout_ms"),
        ("local", "local_embedder"),
        ("enabled", "local_embedder"),
    ] {
        if let Some(value) = embeddings.get(key) {
            match key {
                "enabled" if value == &JsonValue::Bool(false) => {
                    memory.insert("embedding_provider".into(), JsonValue::Null);
                    memory.insert("embedding_model".into(), JsonValue::Null);
                    memory.insert("local_embedder".into(), JsonValue::Bool(true));
                }
                "enabled" if value == &JsonValue::Bool(true) => {}
                "enabled" => {
                    return Err(llm_error(
                        path,
                        "embeddings.enabled",
                        "`enabled` must be true or false",
                    ));
                }
                _ => {
                    memory.insert(target.into(), value.clone());
                }
            }
        }
    }
    for key in embeddings.keys() {
        if ![
            "provider",
            "model",
            "base_url",
            "dimensions",
            "timeout_ms",
            "local",
            "enabled",
        ]
        .contains(&key.as_str())
        {
            return Err(llm_error(
                path,
                &format!("embeddings.{key}"),
                "unrecognized embedding key; use provider, model, base_url, dimensions, \
                 timeout_ms, local or enabled",
            ));
        }
    }
    Ok(())
}

/// Fold `vision` and `image_generation` into the matching `tools` switches.
fn normalize_modal_settings(
    object: &mut serde_json::Map<String, JsonValue>,
    path: &Path,
) -> Result<(), ConfigError> {
    for (section, target, enabled_target, label) in [
        ("vision", "vision_model", "vision", "vision"),
        (
            "image_generation",
            "image_model",
            "image_generation",
            "image_generation",
        ),
    ] {
        let Some(value) = object.remove(section) else {
            continue;
        };
        let value = value
            .as_object()
            .ok_or_else(|| llm_error(path, section, format!("`{section}` must be a mapping")))?;
        let tools = nested_object(object, "tools", path)?;
        if let Some(enabled) = value.get("enabled") {
            let enabled = enabled.as_bool().ok_or_else(|| {
                llm_error(
                    path,
                    &format!("{section}.enabled"),
                    "`enabled` must be true or false",
                )
            })?;
            tools.insert(enabled_target.into(), JsonValue::Bool(enabled));
        }
        if let Some(model) = value.get("model") {
            if !model.is_string() {
                return Err(llm_error(
                    path,
                    &format!("{section}.model"),
                    "`model` must be the id of a model defined in this file",
                ));
            }
            tools.insert(target.into(), model.clone());
            tools
                .entry(enabled_target.to_string())
                .or_insert(JsonValue::Bool(true));
        }
        for key in value.keys() {
            if !["enabled", "model"].contains(&key.as_str()) {
                return Err(llm_error(
                    path,
                    &format!("{label}.{key}"),
                    "unrecognized key; use enabled or model",
                ));
            }
        }
    }
    Ok(())
}

/// Merge the per-provider extra environment keys into the credential pool.
fn merge_extra_provider_keys(
    object: &mut serde_json::Map<String, JsonValue>,
    extra_keys: BTreeMap<String, Vec<String>>,
    path: &Path,
) -> Result<(), ConfigError> {
    if extra_keys.is_empty() {
        return Ok(());
    }
    let auxiliary = nested_object(object, "auxiliary", path)?;
    let credentials = nested_object(auxiliary, "credentials", path)?;
    let extras = nested_object(credentials, "extra_keys", path)?;
    for (provider, keys) in extra_keys {
        match extras.get_mut(&provider) {
            Some(JsonValue::Array(existing)) => {
                existing.extend(keys.into_iter().map(JsonValue::String));
            }
            Some(_) => {
                return Err(llm_error(
                    path,
                    &format!("auxiliary.credentials.extra_keys.{provider}"),
                    "the credential pool entry must be a list of environment references",
                ));
            }
            None => {
                extras.insert(
                    provider,
                    JsonValue::Array(keys.into_iter().map(JsonValue::String).collect()),
                );
            }
        }
    }
    Ok(())
}

pub fn load_dotenv() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(explicit) = std::env::var_os("PHOENIX_ENV_FILE") {
        candidates.push(PathBuf::from(explicit));
    } else {
        candidates.push(PathBuf::from(".env"));
        if let Some(home) = phoenix_home_dir() {
            candidates.push(home.join(".env"));
        }
    }

    let mut loaded = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let identity = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !seen.insert(identity) {
            continue;
        }
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "cannot read .env file");
                continue;
            }
        };
        let mut applied = 0usize;
        for (key, value) in parse_dotenv(&contents) {
            if std::env::var_os(&key).is_some() {
                continue;
            }
            std::env::set_var(&key, &value);
            applied += 1;
        }
        tracing::debug!(path = %path.display(), applied, "loaded .env file");
        loaded.push(path);
    }
    loaded
}

fn phoenix_home_dir() -> Option<PathBuf> {
    std::env::var_os("PHOENIX_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("phoenix"))
        })
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME").map(|xdg| PathBuf::from(xdg).join("phoenix"))
        })
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config").join("phoenix"))
        })
}

fn parse_dotenv(contents: &str) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !is_env_key(key) {
            continue;
        }
        let raw_value = raw_value.trim();
        let value = if let Some(inner) = raw_value
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        {
            unescape_double_quoted(inner)
        } else if let Some(inner) = raw_value
            .strip_prefix('\'')
            .and_then(|rest| rest.strip_suffix('\''))
        {
            inner.to_string()
        } else {
            raw_value
                .split_once(" #")
                .map_or(raw_value, |(value, _)| value.trim_end())
                .to_string()
        };
        values.push((key.to_string(), value));
    }
    values
}

fn is_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn unescape_double_quoted(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            output.push(character);
            continue;
        }
        match chars.next() {
            Some('n') => output.push('\n'),
            Some('r') => output.push('\r'),
            Some('t') => output.push('\t'),
            Some(character @ ('\\' | '"')) => output.push(character),
            Some(other) => {
                output.push('\\');
                output.push(other);
            }
            None => output.push('\\'),
        }
    }
    output
}

fn parse_override_value(raw: &str) -> toml::Value {
    let wrapped = format!("x = {raw}");
    if let Ok(toml::Value::Table(table)) = toml::from_str::<toml::Value>(&wrapped) {
        if let Some(value) = table.get("x") {
            return value.clone();
        }
    }
    toml::Value::String(raw.trim_matches(|c| c == '"' || c == '\'').to_string())
}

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
    let Some(head) = segments.first().copied() else {
        return Err(format!("override `{raw}` has an empty path segment"));
    };
    let known = known_top_level_keys();
    let present = root
        .as_table()
        .is_some_and(|table| table.contains_key(head));
    if !present && !known.iter().any(|candidate| candidate == head) {
        return Err(unknown_path());
    }
    let mut cursor = &*root;
    for (index, segment) in segments.iter().enumerate().take(segments.len() - 1) {
        match cursor.as_table().and_then(|table| table.get(*segment)) {
            Some(value) if value.is_table() => cursor = value,
            Some(_) => {
                let prefix = segments
                    .iter()
                    .take(index + 1)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(".");
                return Err(format!("`{key}` cannot be set: `{prefix}` is not a table"));
            }
            None => break,
        }
    }
    let mut nested = parse_override_value(value.trim());
    for segment in segments.iter().rev() {
        let mut table = toml::map::Map::new();
        table.insert((*segment).to_string(), nested);
        nested = toml::Value::Table(table);
    }
    *root = deep_merge(root.clone(), nested);
    Ok(())
}
pub const OLLAMA_ID: &str = "ollama";
#[must_use]
pub fn ollama_base_url() -> String {
    ports::ollama_base_url()
}
pub const OLLAMA_DEFAULT_MODEL: &str = "gpt-oss:20b";
pub const LMSTUDIO_ID: &str = "lmstudio";
#[must_use]
pub fn lm_studio_base_url() -> String {
    ports::lm_studio_base_url()
}
pub const LMSTUDIO_DEFAULT_MODEL: &str = "openai/gpt-oss-20b";

impl Config {
    #[must_use]
    pub fn provider_profiles(&self) -> ProviderProfileRegistry {
        let mut registry = ProviderProfileRegistry::builtin();
        for profile in self.provider_profiles.values() {
            registry.register(profile.clone());
        }
        registry
    }

    /// The configured model catalog, or the bundled catalogue when none is
    /// configured.
    ///
    /// # Errors
    ///
    /// Returns a description when the catalogue text cannot be parsed or an
    /// entry carries invalid model metadata.
    pub fn model_catalog(&self) -> Result<Vec<ModelCatalogProvider>, String> {
        let entries = if self.model_catalog.is_empty() {
            serde_yaml::from_str::<Vec<ModelCatalogProvider>>(model_catalog_text())
                .map_err(|error| format!("the model provider catalog is invalid: {error}"))?
        } else {
            self.model_catalog.clone()
        };
        let mut seen = std::collections::HashSet::new();
        for entry in &entries {
            if entry.id.trim().is_empty()
                || entry.id.len() > 64
                || !entry
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
                || !seen.insert(entry.id.to_ascii_lowercase())
            {
                return Err(format!(
                    "invalid or duplicate provider catalog id `{}`",
                    entry.id
                ));
            }
            if entry.models.len() > 256
                || entry.models.iter().any(|model| {
                    model.id.trim().is_empty()
                        || model.id.len() > 256
                        || model.model_id.trim().is_empty()
                        || model.model_id.len() > 256
                })
            {
                return Err(format!(
                    "provider catalog `{}` has invalid model metadata",
                    entry.id
                ));
            }
        }
        Ok(entries)
    }

    /// Enabled keyless (`auth_type: none`) providers from the model
    /// authority, with their enabled models. This is the set the free
    /// catalog and free chat router serve; legacy-configured keyless
    /// providers are unioned in by those callers, not here.
    #[must_use]
    #[expect(
        clippy::unused_self,
        reason = "public API; making this an associated function ripples across the workspace and is tracked as a follow-up"
    )]
    pub fn keyless_authority_providers(&self) -> Vec<model_authority::KeylessAuthorityProvider> {
        model_authority::keyless_authority_providers()
    }

    /// Resolve every configured provider against its profile.
    ///
    /// # Errors
    ///
    /// Returns a description when a provider names a profile that is not known
    /// to the registry.
    pub fn resolve_providers(&self) -> Result<Vec<ProviderConfig>, String> {
        let registry = self.provider_profiles();
        let mut resolved = Vec::with_capacity(self.providers.len());
        for provider in &self.providers {
            let mut provider = provider.clone();
            if let Some(name) = &provider.profile {
                let profile = registry
                    .get(name)
                    .ok_or_else(|| format!("`{name}` is not a known provider profile"))?;
                apply_profile(&mut provider, profile);
            }
            resolved.push(provider);
        }
        Ok(resolved)
    }

    #[must_use]
    pub fn resolve_model_id(&self, name: &str) -> Option<String> {
        if self.models.iter().any(|model| model.id == name) {
            return Some(name.to_string());
        }
        self.models
            .iter()
            .find(|model| model.aliases.iter().any(|alias| alias == name))
            .map(|model| model.id.clone())
    }

    /// The one resolver for the effective default model. `phoenix.toml` and
    /// `llm.yaml` are merged at load time (and a disagreement is rejected), so
    /// doctor, agent and UI must all ask this method instead of guessing.
    #[must_use]
    pub fn default_model_id(&self) -> Option<&str> {
        let name = self.default_model.as_deref()?;
        if self.models.iter().any(|model| model.id == name) {
            return Some(name);
        }
        self.models
            .iter()
            .find(|model| model.aliases.iter().any(|alias| alias == name))
            .map(|model| model.id.as_str())
    }

    /// Validate that a model id is actually configured before advertising or
    /// assigning it. Never invent a fallback id: callers report "unconfigured".
    ///
    /// # Errors
    ///
    /// Returns a description listing the configured ids when `id` is unknown.
    pub fn validate_model_id(&self, id: &str) -> Result<(), String> {
        if self.models.iter().any(|model| model.id == id) {
            return Ok(());
        }
        let configured = self.configured_model_ids().join(", ");
        Err(format!(
            "model `{id}` is not configured; pick an alias or canonical id from config/models.toml (or set it in $PHOENIX_HOME/operator.toml) (configured: {configured})"
        ))
    }

    #[must_use]
    pub fn configured_model_ids(&self) -> Vec<&str> {
        self.models.iter().map(|model| model.id.as_str()).collect()
    }

    /// Enable a local provider (`ollama` or `lmstudio`) and ensure its default
    /// model is configured, returning the model id.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Validation`] when `provider` is not a known
    /// local provider, and propagates errors from [`Self::ensure_local_model`].
    pub fn apply_local_provider(&mut self, provider: &str) -> Result<String, ConfigError> {
        let (id, base_url, default_model, kind) = match provider {
            OLLAMA_ID => (
                OLLAMA_ID,
                ollama_base_url(),
                OLLAMA_DEFAULT_MODEL,
                ProviderKind::Ollama,
            ),
            LMSTUDIO_ID => (
                LMSTUDIO_ID,
                lm_studio_base_url(),
                LMSTUDIO_DEFAULT_MODEL,
                ProviderKind::OpenAiCompatible,
            ),
            other => {
                return Err(ConfigError::Validation(vec![ValidationError {
                    path: "--local-provider".into(),
                    message: format!(
                        "unknown local provider `{other}`; expected `{OLLAMA_ID}` or `{LMSTUDIO_ID}`"
                    ),
                }]));
            }
        };
        if let Some(provider) = self.providers.iter_mut().find(|entry| entry.id == id) {
            provider.enabled = true;
            if provider.base_url.trim().is_empty() {
                provider.base_url.clone_from(&base_url);
            }
            provider.kind = kind;
        } else {
            self.providers.push(ProviderConfig {
                id: id.to_string(),
                enabled: true,
                kind,
                base_url: base_url.clone(),
                ..ProviderConfig::default()
            });
        }
        let model_id = self.ensure_local_model(id, default_model)?;
        if self.default_model.is_none() {
            self.default_model = Some(model_id.clone());
        }
        Ok(model_id)
    }

    /// Ensure `model` is listed under `provider`, returning the full model id.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigError::Validation`] when `provider` is not configured.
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
    // The listener address belongs to the endpoint resolver. The old
    // defaults.toml literal silently overrode PHOENIX_HOST / endpoints.json.
    ports::host().to_string()
}
fn default_port() -> u16 {
    ports::phoenix_port()
}
fn default_max_in_flight_runs() -> usize {
    defaults::configured("defaults.max_in_flight_runs", 128)
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            port: default_port(),
            max_in_flight_runs: default_max_in_flight_runs(),
            api_token: None,
            cors_origins: Vec::new(),
            public_url: None,
            peer_name: default_peer_name(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_database_url")]
    pub url: String,
    #[serde(default)]
    pub engine: DatabaseEngine,
    #[serde(default)]
    pub surreal: SurrealDatabaseConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum DatabaseEngine {
    Sqlite,
    #[default]
    Surreal,
}

pub use phoenix_storage_surrealdb::config::DatabaseSettings as SurrealDatabaseConfig;

fn default_database_url() -> String {
    defaults::configured("defaults.database_url", "phoenix.db".into())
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum WireApi {
    #[default]
    ChatCompletions,
    Responses,
}

impl WireApi {
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            WireApi::ChatCompletions => "/v1/chat/completions",
            WireApi::Responses => "/v1/responses",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogProvider {
    pub id: String,
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub key_env: Option<String>,
    #[serde(default)]
    pub portal_url: String,
    #[serde(default)]
    pub free_tier_note: String,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub default_use: Option<String>,
    #[serde(default)]
    pub models: Vec<ModelCatalogModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogModel {
    pub id: String,
    pub name: String,
    pub model_id: String,
    #[serde(default)]
    pub supports_thinking: bool,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    #[serde(default)]
    pub enabled: bool,
    pub kind: ProviderKind,
    #[serde(default)]
    pub wire_api: WireApi,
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
    #[serde(default = "default_retry_base_delay_ms")]
    pub retry_base_delay_ms: u64,
    #[serde(default = "default_retry_max_delay_ms")]
    pub retry_max_delay_ms: u64,
    #[serde(default = "default_true")]
    pub retry_jitter: bool,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub cache_enabled: bool,
    #[serde(default = "default_cache_ttl_secs")]
    pub cache_ttl_secs: u32,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub vision_model: Option<String>,
    #[serde(default)]
    pub generation_model: Option<String>,
    /// Ceiling on tool declarations sent in one request to this provider.
    ///
    /// Unset uses the agent's portable default (the strictest documented
    /// ceiling among the OpenAI-compatible gateways Phoenix can target). Set
    /// it lower for a gateway with a stricter limit, or higher only when the
    /// provider is known to accept more.
    #[serde(default)]
    pub max_tools: Option<usize>,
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
            max_tools: None,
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
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub max_output_tokens: Option<u32>,
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    #[serde(default)]
    pub supports_thinking: bool,
    #[serde(default)]
    pub when_thinking_enabled: Option<serde_json::Value>,
    #[serde(default)]
    pub when_thinking_disabled: Option<serde_json::Value>,
    #[serde(default)]
    pub pricing: Pricing,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub fallbacks: Vec<String>,
    #[serde(default)]
    pub fallback_mode: Option<FallbackMode>,
}

/// When a computer action needs the local review prompt: only actions
/// classified as destructive (the default), every action, or none. `never`
/// removes only the local review; the destructive gate still requires the
/// approval dispatcher or refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ComputerConfirmPolicy {
    #[default]
    Destructive,
    Always,
    Never,
}

/// The desktop driver backend. `auto` picks the native backend for the host;
/// the named variants force one, mostly for testing and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ComputerBackend {
    #[default]
    Auto,
    X11,
    Wayland,
    Win32,
    Macos,
}

impl ComputerBackend {
    /// The wire name written in configuration files and diagnostics.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ComputerBackend::Auto => "auto",
            ComputerBackend::X11 => "x11",
            ComputerBackend::Wayland => "wayland",
            ComputerBackend::Win32 => "win32",
            ComputerBackend::Macos => "macos",
        }
    }

    /// Whether this backend can serve on the host the code is compiled for.
    /// `auto` resolves to the native backend, so it is always available.
    #[must_use]
    pub fn is_available_on_this_host(self) -> bool {
        match self {
            ComputerBackend::Auto => true,
            ComputerBackend::Win32 => cfg!(windows),
            ComputerBackend::X11 | ComputerBackend::Wayland => cfg!(target_os = "linux"),
            ComputerBackend::Macos => cfg!(target_os = "macos"),
        }
    }
}

const fn default_computer_confirm_policy() -> ComputerConfirmPolicy {
    ComputerConfirmPolicy::Destructive
}

/// Which backend drives the browser. `chrome_cdp` keeps the built-in CDP
/// client; the external backends are opt-in and never replace it silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BrowserBackendSetting {
    #[default]
    ChromeCdp,
    AgentBrowser,
    Obscura,
}

impl BrowserBackendSetting {
    /// The wire name written in configuration files and diagnostics.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChromeCdp => "chrome_cdp",
            Self::AgentBrowser => "agent_browser",
            Self::Obscura => "obscura",
        }
    }
}

const fn default_computer_capture_fps() -> u32 {
    30
}
const fn default_computer_hud_enabled() -> bool {
    true
}
const fn default_computer_backend() -> ComputerBackend {
    ComputerBackend::Auto
}
const fn default_computer_takeover_deadband_px() -> i32 {
    8
}
const fn default_computer_max_actions_per_second() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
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
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    #[serde(default)]
    pub mcp_tasks: phoenix_mcp::tasks::service::McpTaskServiceSettings,
    #[serde(default)]
    pub realtime_voice: RealtimeVoiceConfig,
    #[serde(default)]
    pub hooks: Vec<HookConfig>,
    #[serde(default)]
    pub web_search: bool,
    #[serde(default = "default_web_search_backend")]
    pub web_search_backend: String,
    #[serde(default)]
    pub image_generation: bool,
    #[serde(default)]
    pub image_model: Option<String>,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub vision_model: Option<String>,
    #[serde(default)]
    pub ocr_tesseract_binary: Option<String>,
    /// Local-first OCR: run the OCR engine inside phoenix-multimodal.
    #[serde(default)]
    pub ocr_local: bool,
    /// Directory holding the operator-supplied OCR models.
    #[serde(default)]
    pub ocr_models_dir: Option<String>,
    /// CPU threads for local OCR inference.
    #[serde(default = "default_ocr_threads")]
    pub ocr_threads: i32,
    #[serde(default)]
    pub tts: bool,
    #[serde(default)]
    pub tts_endpoint: Option<String>,
    #[serde(default = "default_tts_model")]
    pub tts_model: String,
    #[serde(default = "default_tts_voice")]
    pub tts_voice: String,
    #[serde(default, with = "serde_optional_secret")]
    pub tts_api_key: Option<Secret>,
    #[serde(default)]
    pub stt: bool,
    #[serde(default)]
    pub stt_endpoint: Option<String>,
    #[serde(default = "default_stt_model")]
    pub stt_model: String,
    #[serde(default, with = "serde_optional_secret")]
    pub stt_api_key: Option<Secret>,
    /// Local-first speech: run the sherpa-onnx engines inside phoenix-voice.
    #[serde(default)]
    pub speech_local: bool,
    /// Directory holding the operator-supplied speech models.
    #[serde(default)]
    pub speech_models_dir: Option<String>,
    /// CPU threads for local speech inference.
    #[serde(default = "default_speech_threads")]
    pub speech_threads: i32,
    #[serde(default)]
    pub deep_research: bool,
    #[serde(default)]
    pub research_model: Option<String>,
    #[serde(default)]
    pub web: bool,
    #[serde(default)]
    pub web_crawl: bool,
    #[serde(default)]
    pub web_archive: bool,
    #[serde(default)]
    pub web_render: bool,
    #[serde(default)]
    pub web_providers: Vec<String>,
    #[serde(default = "default_web_search_mode")]
    pub web_search_mode: String,
    #[serde(default)]
    pub web_searxng_url: Option<String>,
    #[serde(default)]
    pub web_user_agent: Option<String>,
    #[serde(default = "default_web_crawl_max_pages")]
    pub web_crawl_max_pages: usize,
    #[serde(default)]
    pub enabled_toolsets: Option<Vec<String>>,
    #[serde(default)]
    pub disabled_toolsets: Vec<String>,
    #[serde(default = "default_tool_search_mode")]
    pub tool_search: String,
    #[serde(default = "default_tool_search_threshold")]
    pub tool_search_threshold: usize,
    #[serde(default)]
    pub tool_search_defer: Vec<String>,
    #[serde(default)]
    pub lazy_tools: bool,
    #[serde(default)]
    pub checkpoints: bool,
    #[serde(default)]
    pub mixture_models: Vec<String>,
    #[serde(default)]
    pub execute_code: bool,
    #[serde(default)]
    pub python_program: Option<String>,
    #[serde(default)]
    pub node_program: Option<String>,
    #[serde(default = "default_code_timeout_ms")]
    pub code_timeout_ms: u64,
    #[serde(default)]
    pub browser: bool,
    #[serde(default)]
    pub browser_program: Option<String>,
    #[serde(default = "default_browser_headless")]
    pub browser_headless: bool,
    #[serde(default = "default_browser_timeout_ms")]
    pub browser_timeout_ms: u64,
    #[serde(default)]
    pub browser_allow_private_urls: bool,
    /// Which backend drives the browser: the built-in CDP client (default),
    /// the external `agent-browser` driver, or the external `obscura` engine.
    #[serde(default = "default_browser_backend")]
    pub browser_backend: BrowserBackendSetting,
    /// Engine names the agent may request per browser call. Empty refuses
    /// every explicit engine instead of silently falling back to a default.
    #[serde(default = "default_browser_engine_allowlist")]
    pub browser_engine_allowlist: Vec<String>,
    /// Path or PATH name of the `agent-browser` binary. Unset detects the
    /// backend on PATH by its default name.
    #[serde(default)]
    pub browser_agent_browser_binary: Option<String>,
    /// Path or PATH name of the `obscura` binary. Unset detects the backend on
    /// PATH by its default name.
    #[serde(default)]
    pub browser_obscura_binary: Option<String>,
    /// How long an idle external browser backend session may live, in seconds.
    /// Zero disables the idle timeout.
    #[serde(default = "default_browser_idle_timeout_s")]
    pub browser_idle_timeout_s: u64,
    /// Maximum accessibility-tree depth kept from a browser snapshot.
    #[serde(default = "default_browser_snapshot_max_depth")]
    pub browser_snapshot_max_depth: u32,
    /// Maximum accessibility-tree nodes kept from a browser snapshot.
    #[serde(default = "default_browser_snapshot_max_nodes")]
    pub browser_snapshot_max_nodes: u32,
    /// Whether the browser backend may reach loopback/private addresses.
    #[serde(default)]
    pub browser_allow_private_network: bool,
    #[serde(default)]
    pub computer_control: bool,
    #[serde(default)]
    pub computer_allow_paste: bool,
    #[serde(default)]
    pub computer_allowed_windows: Vec<String>,
    /// Local review policy for computer actions.
    #[serde(default = "default_computer_confirm_policy")]
    pub computer_confirm_policy: ComputerConfirmPolicy,
    /// Capture rate of the desktop control loop, in frames per second.
    #[serde(default = "default_computer_capture_fps")]
    pub computer_capture_fps: u32,
    /// Whether the on-screen HUD overlay is shown. Its region is excluded from
    /// capture.
    #[serde(default = "default_computer_hud_enabled")]
    pub computer_hud_enabled: bool,
    /// Desktop driver backend; `auto` picks the native one for the host.
    #[serde(default = "default_computer_backend")]
    pub computer_backend: ComputerBackend,
    /// Physical pointer movement, in pixels, that pauses the session
    /// (takeover). Zero pauses on any movement.
    #[serde(default = "default_computer_takeover_deadband_px")]
    pub computer_takeover_deadband_px: i32,
    /// Upper bound on dispatched computer actions per second.
    #[serde(default = "default_computer_max_actions_per_second")]
    pub computer_max_actions_per_second: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealtimeVoiceConfig {
    #[serde(default = "default_voice_max_sessions")]
    pub max_sessions: usize,
    #[serde(default = "default_voice_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_voice_frame_ms")]
    pub frame_ms: u32,
    #[serde(default = "default_voice_max_utterance_bytes")]
    pub max_utterance_bytes: usize,
    #[serde(default = "default_voice_energy_threshold")]
    pub energy_threshold: u32,
    #[serde(default = "default_voice_endpoint_silence_ms")]
    pub endpoint_silence_ms: u32,
    #[serde(default = "default_voice_min_speech_ms")]
    pub min_speech_ms: u32,
    #[serde(default = "default_voice_pre_roll_ms")]
    pub pre_roll_ms: u32,
    #[serde(default = "default_voice_idle_reset_ms")]
    pub idle_reset_ms: u32,
    #[serde(default = "default_voice_max_message_bytes")]
    pub max_message_bytes: usize,
    #[serde(default)]
    pub wake_word_endpoint: Option<String>,
    #[serde(default = "default_voice_wake_threshold")]
    pub wake_word_threshold: f64,
    #[serde(default = "default_voice_wake_window_frames")]
    pub wake_word_window_frames: u32,
    #[serde(default)]
    pub stt_local_endpoint: Option<String>,
    /// Live duplex voice provider for the native desktop session (for example
    /// `gemini-live` or `openai-realtime`). Unset keeps the existing
    /// wake-word/VAD/STT/TTS path.
    #[serde(default)]
    pub live_provider: Option<String>,
}

impl Default for RealtimeVoiceConfig {
    fn default() -> Self {
        Self {
            max_sessions: default_voice_max_sessions(),
            sample_rate: default_voice_sample_rate(),
            frame_ms: default_voice_frame_ms(),
            max_utterance_bytes: default_voice_max_utterance_bytes(),
            energy_threshold: default_voice_energy_threshold(),
            endpoint_silence_ms: default_voice_endpoint_silence_ms(),
            min_speech_ms: default_voice_min_speech_ms(),
            pre_roll_ms: default_voice_pre_roll_ms(),
            idle_reset_ms: default_voice_idle_reset_ms(),
            max_message_bytes: default_voice_max_message_bytes(),
            wake_word_endpoint: None,
            wake_word_threshold: default_voice_wake_threshold(),
            wake_word_window_frames: default_voice_wake_window_frames(),
            stt_local_endpoint: None,
            live_provider: None,
        }
    }
}

impl RealtimeVoiceConfig {
    /// Validate the voice capture settings.
    ///
    /// # Errors
    ///
    /// Returns a description of the first out-of-range setting.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=256).contains(&self.max_sessions) {
            return Err("max_sessions must be between 1 and 256".into());
        }
        if !(0.0..=1.0).contains(&self.wake_word_threshold) {
            return Err("wake_word_threshold must be between 0.0 and 1.0".into());
        }
        if !(1..=500).contains(&self.wake_word_window_frames) {
            return Err("wake_word_window_frames must be between 1 and 500".into());
        }
        if let Some(endpoint) = &self.wake_word_endpoint {
            let ok = url::Url::parse(endpoint).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
            });
            if !ok {
                return Err("wake_word_endpoint must be an http(s) URL when set".into());
            }
        }
        if let Some(endpoint) = &self.stt_local_endpoint {
            let ok = url::Url::parse(endpoint).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
            });
            if !ok {
                return Err("stt_local_endpoint must be an http(s) URL when set".into());
            }
        }
        if ![8_000, 16_000, 32_000, 48_000].contains(&self.sample_rate) {
            return Err("sample_rate must be one of 8000, 16000, 32000, or 48000".into());
        }
        if ![10, 20, 30].contains(&self.frame_ms) {
            return Err("frame_ms must be 10, 20, or 30".into());
        }
        let max_utterance_bytes = u32::try_from(self.max_utterance_bytes).unwrap_or(u32::MAX);
        if !(self.sample_rate.div_euclid(10) * 2..=48_000 * 2 * 60).contains(&max_utterance_bytes) {
            return Err("max_utterance_bytes must bound at least one frame and not exceed 60 seconds at 48 kHz".into());
        }
        if !(1..=32_767).contains(&self.energy_threshold) {
            return Err("energy_threshold must be between 1 and 32767".into());
        }
        if !(100..=5_000).contains(&self.endpoint_silence_ms) {
            return Err("endpoint_silence_ms must be between 100 and 5000".into());
        }
        if !(50..=10_000).contains(&self.min_speech_ms) {
            return Err("min_speech_ms must be between 50 and 10000".into());
        }
        if self.pre_roll_ms > 2_000 {
            return Err("pre_roll_ms must be between 0 and 2000".into());
        }
        if !(500..=30_000).contains(&self.idle_reset_ms) {
            return Err("idle_reset_ms must be between 500 and 30000".into());
        }
        if !(64 * 1024..=8 * 1024 * 1024).contains(&self.max_message_bytes) {
            return Err("max_message_bytes must be between 65536 and 8388608".into());
        }
        let effective_max_bytes = max_utterance_bytes.min(self.sample_rate * 2 * 60);
        let max_duration_ms = u64::from(effective_max_bytes)
            .saturating_mul(1_000)
            .div_euclid(u64::from(self.sample_rate * 2));
        if max_duration_ms < u64::from(self.min_speech_ms) + u64::from(self.endpoint_silence_ms) {
            return Err(
                "max_utterance_bytes must fit min_speech_ms plus endpoint_silence_ms".into(),
            );
        }
        Ok(())
    }
}

const fn default_voice_max_sessions() -> usize {
    16
}
const fn default_voice_sample_rate() -> u32 {
    16_000
}
const fn default_voice_frame_ms() -> u32 {
    20
}
const fn default_voice_max_utterance_bytes() -> usize {
    16_000 * 2 * 60
}
const fn default_voice_energy_threshold() -> u32 {
    500
}
const fn default_voice_endpoint_silence_ms() -> u32 {
    600
}
const fn default_voice_min_speech_ms() -> u32 {
    250
}
const fn default_voice_pre_roll_ms() -> u32 {
    150
}
const fn default_voice_idle_reset_ms() -> u32 {
    3_000
}
const fn default_voice_max_message_bytes() -> usize {
    4 * 1024 * 1024
}
const fn default_voice_wake_threshold() -> f64 {
    0.5
}
const fn default_voice_wake_window_frames() -> u32 {
    50
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WebhooksConfig {
    #[serde(default, rename = "github_secret")]
    pub secret: Option<Secret>,
    #[serde(default, rename = "github_events")]
    pub events: Vec<String>,
    #[serde(default, rename = "github_workspace")]
    pub workspace: Option<PathBuf>,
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
            mcp_tasks: phoenix_mcp::tasks::service::McpTaskServiceSettings::default(),
            realtime_voice: RealtimeVoiceConfig::default(),
            hooks: Vec::new(),
            web_search: false,
            web_search_backend: default_web_search_backend(),
            image_generation: false,
            image_model: None,
            vision: false,
            vision_model: None,
            ocr_tesseract_binary: None,
            ocr_local: defaults::configured("defaults.ocr_local", false),
            ocr_models_dir: None,
            ocr_threads: default_ocr_threads(),
            tts: false,
            tts_endpoint: None,
            tts_model: default_tts_model(),
            tts_voice: default_tts_voice(),
            tts_api_key: None,
            stt: false,
            stt_endpoint: None,
            stt_model: default_stt_model(),
            stt_api_key: None,
            speech_local: defaults::configured("defaults.speech_local", false),
            speech_models_dir: None,
            speech_threads: default_speech_threads(),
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
            browser_backend: default_browser_backend(),
            browser_engine_allowlist: default_browser_engine_allowlist(),
            browser_agent_browser_binary: None,
            browser_obscura_binary: None,
            browser_idle_timeout_s: default_browser_idle_timeout_s(),
            browser_snapshot_max_depth: default_browser_snapshot_max_depth(),
            browser_snapshot_max_nodes: default_browser_snapshot_max_nodes(),
            browser_allow_private_network: false,
            computer_control: false,
            computer_allow_paste: false,
            computer_allowed_windows: Vec::new(),
            computer_confirm_policy: default_computer_confirm_policy(),
            computer_capture_fps: default_computer_capture_fps(),
            computer_hud_enabled: default_computer_hud_enabled(),
            computer_backend: default_computer_backend(),
            computer_takeover_deadband_px: default_computer_takeover_deadband_px(),
            computer_max_actions_per_second: default_computer_max_actions_per_second(),
        }
    }
}

impl ToolsConfig {
    /// Validate the desktop-control limits. Out-of-range values are rejected
    /// here so a misconfigured capture rate or input rate cannot reach the
    /// desktop loop, and a backend the host build cannot serve is refused
    /// instead of failing later at driver selection.
    #[must_use]
    pub fn validate(&self) -> Vec<ValidationError> {
        let mut errors = Vec::new();
        if !(1..=60).contains(&self.computer_capture_fps) {
            errors.push(ValidationError {
                path: "tools.computer_capture_fps".into(),
                message: "must be between 1 and 60 frames per second".into(),
            });
        }
        if !(0..=200).contains(&self.computer_takeover_deadband_px) {
            errors.push(ValidationError {
                path: "tools.computer_takeover_deadband_px".into(),
                message: "must be between 0 and 200 pixels".into(),
            });
        }
        if !(1..=100).contains(&self.computer_max_actions_per_second) {
            errors.push(ValidationError {
                path: "tools.computer_max_actions_per_second".into(),
                message: "must be between 1 and 100 actions per second".into(),
            });
        }
        if !self.computer_backend.is_available_on_this_host() {
            errors.push(ValidationError {
                path: "tools.computer_backend".into(),
                message: format!(
                    "computer_backend `{}` is not available on this {} build; use `auto`",
                    self.computer_backend.as_str(),
                    std::env::consts::OS,
                ),
            });
        }
        errors
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeModeSettings {
    #[serde(default = "default_code_mode_mode")]
    pub mode: String,
    #[serde(default = "default_code_mode_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_code_mode_max_output_bytes")]
    pub max_output_bytes: usize,
    #[serde(default = "default_code_mode_max_code_bytes")]
    pub max_code_bytes: usize,
    #[serde(default = "default_code_mode_worker_slots")]
    pub worker_slots: usize,
    #[serde(default = "default_code_mode_dynamic_call_policy")]
    pub dynamic_call_policy: String,
    #[serde(default)]
    pub report: bool,
}

impl Default for CodeModeSettings {
    fn default() -> Self {
        Self {
            mode: default_code_mode_mode(),
            timeout_ms: default_code_mode_timeout_ms(),
            max_output_bytes: default_code_mode_max_output_bytes(),
            max_code_bytes: default_code_mode_max_code_bytes(),
            worker_slots: default_code_mode_worker_slots(),
            dynamic_call_policy: default_code_mode_dynamic_call_policy(),
            report: false,
        }
    }
}

fn default_code_mode_mode() -> String {
    defaults::configured("defaults.code_mode_mode", "off".to_string())
}

fn default_code_mode_timeout_ms() -> u64 {
    defaults::configured("defaults.code_mode_timeout_ms", 120_000)
}

fn default_code_mode_max_output_bytes() -> usize {
    defaults::configured("defaults.code_mode_max_output_bytes", 1024 * 1024)
}

fn default_code_mode_max_code_bytes() -> usize {
    defaults::configured("defaults.code_mode_max_code_bytes", 128 * 1024)
}

fn default_code_mode_worker_slots() -> usize {
    defaults::configured("defaults.code_mode_worker_slots", 4)
}

fn default_code_mode_dynamic_call_policy() -> String {
    "allow".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default = "default_max_steps")]
    pub max_steps: u64,
    #[serde(default = "default_agent_request_timeout_seconds")]
    pub request_timeout_seconds: u64,
    #[serde(default = "default_memory_recall_budget_ms")]
    pub memory_recall_budget_ms: u64,
    /// Turns the post-turn self-review goal loop may run before it stops.
    #[serde(default = "default_goal_loop_max_turns")]
    pub goal_loop_max_turns: usize,
    /// Self-heal retries allowed per turn when a model response looks stuck.
    #[serde(default = "default_self_heal_max_retries")]
    pub self_heal_max_retries: usize,
    /// Messages loaded from the thread before compaction runs.
    #[serde(default = "default_history_message_limit")]
    pub history_message_limit: usize,
    #[serde(default = "default_max_consecutive_tool_errors")]
    pub max_consecutive_tool_errors: u64,
    #[serde(default)]
    pub strict_capabilities: bool,
    #[serde(default)]
    pub verifier_enabled: bool,
    #[serde(default = "default_interrupt_message")]
    pub interrupt_message: bool,
    #[serde(default)]
    pub temperature: Option<f32>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub budget: Budget,
    #[serde(default = "default_compaction_threshold")]
    pub compaction_threshold: usize,
    #[serde(default = "default_compaction_keep_recent")]
    pub compaction_keep_recent: usize,
    #[serde(default = "default_micro_compaction_threshold")]
    pub micro_compaction_threshold: usize,
    #[serde(default = "default_micro_compaction_keep_recent")]
    pub micro_compaction_keep_recent: usize,
    #[serde(default = "default_micro_compaction_min_bytes")]
    pub micro_compaction_min_bytes: usize,
    #[serde(default)]
    pub personality: Option<String>,
    #[serde(default)]
    pub personalities: BTreeMap<String, String>,
    #[serde(default)]
    pub context_files: ContextFilesConfig,
    #[serde(default)]
    pub context_archive: ContextArchiveConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchedulerConfig {
    #[serde(default = "default_scheduler_max_parallel_jobs")]
    pub max_parallel_jobs: usize,
    #[serde(default)]
    pub catch_up_missed: bool,
    #[serde(default = "default_scheduler_catch_up_grace_seconds")]
    pub catch_up_grace_seconds: i64,
    #[serde(default = "default_scheduler_inactivity_timeout_seconds")]
    pub inactivity_timeout_seconds: i64,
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

/// Lower bound for [`SchedulerConfig::tick_seconds`]. A shorter tick adds no
/// scheduling resolution and spins the scheduler.
pub const MIN_SCHEDULER_TICK_SECONDS: u64 = 5;

impl SchedulerConfig {
    /// The tick the scheduler actually runs at, clamped to the documented floor.
    #[must_use]
    pub fn effective_tick_seconds(&self) -> u64 {
        self.tick_seconds.max(MIN_SCHEDULER_TICK_SECONDS)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextFilesConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_context_file_max_chars")]
    pub max_chars: usize,
    #[serde(default = "default_context_files_total_max_chars")]
    pub total_max_chars: usize,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextArchiveConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_context_archive_window_span")]
    pub window_span: usize,
    #[serde(default = "default_context_archive_max_windows")]
    pub max_windows: usize,
    #[serde(default = "default_context_archive_lineage_windows")]
    pub lineage_windows: usize,
    #[serde(default = "default_context_archive_max_window_bytes")]
    pub max_window_bytes: usize,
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
            memory_recall_budget_ms: default_memory_recall_budget_ms(),
            goal_loop_max_turns: default_goal_loop_max_turns(),
            self_heal_max_retries: default_self_heal_max_retries(),
            history_message_limit: default_history_message_limit(),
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[derive(Default)]
pub struct GraphConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub memory_root: Option<String>,
    #[serde(default = "default_letta_memory_layout")]
    pub memory_layout: String,
    #[serde(default)]
    pub memory_constraints: LettaConstraintsConfig,
    #[serde(default)]
    pub dreaming: LettaDreamingConfig,
    #[serde(default)]
    pub subagents: LettaSubagentConfig,
    #[serde(default)]
    pub search: LettaSearchConfig,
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

fn default_letta_memory_layout() -> String {
    defaults::configured("defaults.letta_memory_layout", "root_marker".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaConstraintsConfig {
    #[serde(default = "default_letta_max_depth")]
    pub max_depth: usize,
    #[serde(default = "default_letta_max_file_characters")]
    pub max_file_characters: usize,
    #[serde(default = "default_letta_max_core_characters")]
    pub max_core_memory_characters: usize,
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

fn default_letta_max_depth() -> usize {
    defaults::configured("defaults.letta_max_depth", 2)
}

fn default_letta_max_file_characters() -> usize {
    defaults::configured("defaults.letta_max_file_characters", 20_000)
}

fn default_letta_max_core_characters() -> usize {
    defaults::configured("defaults.letta_max_core_characters", 65_536)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaDreamingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_letta_dream_trigger")]
    pub trigger: String,
    #[serde(default = "default_letta_dream_interval")]
    pub interval_steps: u32,
    #[serde(default = "default_true")]
    pub on_compaction: bool,
    #[serde(default = "default_true")]
    pub review_before_apply: bool,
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

fn default_letta_dream_trigger() -> String {
    defaults::configured("defaults.letta_dream_trigger", "steps".to_string())
}

fn default_letta_dream_interval() -> u32 {
    defaults::configured("defaults.letta_dream_interval", 20)
}

fn default_letta_max_proposals() -> usize {
    defaults::configured("defaults.letta_max_proposals", 16)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaSubagentConfig {
    #[serde(default = "default_letta_max_concurrent_subagents")]
    pub max_concurrent: usize,
    #[serde(default = "default_letta_max_subagent_steps")]
    pub max_steps: u32,
    #[serde(default = "default_letta_max_subagent_depth")]
    pub max_depth: u8,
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

fn default_letta_max_concurrent_subagents() -> usize {
    defaults::configured("defaults.letta_max_concurrent_subagents", 4)
}

fn default_letta_max_subagent_steps() -> u32 {
    defaults::configured("defaults.letta_max_subagent_steps", 64)
}

fn default_letta_max_subagent_depth() -> u8 {
    defaults::configured("defaults.letta_max_subagent_depth", 2)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaSearchConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_letta_search_limit")]
    pub limit: usize,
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

fn default_letta_search_limit() -> usize {
    defaults::configured("defaults.letta_search_limit", 20)
}

fn default_letta_search_mode() -> String {
    defaults::configured("defaults.letta_search_mode", "hybrid".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LettaModsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct MemoryConfig {
    #[serde(default)]
    pub embedding_provider: Option<String>,
    #[serde(default)]
    pub embedding_model: Option<String>,
    #[serde(default = "default_retention_days")]
    pub retention_days: u64,
    #[serde(default)]
    pub type_retention_days: BTreeMap<String, u64>,
    #[serde(default)]
    pub type_capture_enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub type_retrieval_enabled: BTreeMap<String, bool>,
    #[serde(default)]
    pub vector_dim: Option<usize>,
    #[serde(default = "default_memory_retrieval_enabled")]
    pub retrieval_enabled: bool,
    #[serde(default = "default_memory_retrieval_limit")]
    pub retrieval_limit: usize,
    #[serde(default = "default_memory_context_budget_bytes")]
    pub context_budget_bytes: usize,
    #[serde(default = "default_true")]
    pub hybrid_search: bool,
    #[serde(default = "default_true")]
    pub local_embedder: bool,
    #[serde(default = "default_memory_parametric_budget_bytes")]
    pub parametric_budget_bytes: usize,
    #[serde(default = "default_memory_preference_budget_bytes")]
    pub preference_budget_bytes: usize,
    #[serde(default = "default_true")]
    pub conflict_detection: bool,
    #[serde(default = "default_true")]
    pub record_episodes: bool,
    #[serde(default)]
    pub consolidation_enabled: bool,
    #[serde(default = "default_memory_consolidation_interval_hours")]
    pub consolidation_interval_hours: u64,
    #[serde(default = "default_memory_maintenance_owners")]
    pub maintenance_owners: Vec<String>,
    #[serde(default)]
    pub max_items_per_type: usize,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub embedding_base_url: Option<String>,
    #[serde(default = "default_memory_embedding_timeout_ms")]
    pub embedding_timeout_ms: u64,
    #[serde(default = "default_true")]
    pub decay_enabled: bool,
    #[serde(default)]
    pub model_conflict_detection: bool,
    #[serde(default)]
    pub model_summarization: bool,
    #[serde(default)]
    pub cognition: CognitionConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct CognitionConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub knowledge_graph: bool,
    #[serde(default = "default_true")]
    pub ppr_retrieval: bool,
    #[serde(default = "default_true")]
    pub communities: bool,
    #[serde(default = "default_true")]
    pub zettel: bool,
    #[serde(default = "default_true")]
    pub stream_scoring: bool,
    #[serde(default)]
    pub reflection: bool,
    #[serde(default = "default_true")]
    pub forgetting: bool,
    #[serde(default = "default_true")]
    pub bandit: bool,
    #[serde(default = "default_true")]
    pub affect: bool,
    #[serde(default = "default_true")]
    pub metamemory: bool,
    #[serde(default = "default_true")]
    pub prospective: bool,
    #[serde(default = "default_true")]
    pub blackboard: bool,
    #[serde(default = "default_true")]
    pub profiles: bool,
    #[serde(default = "default_true")]
    pub sensory: bool,
    #[serde(default = "default_true")]
    pub working: bool,
    #[serde(default = "default_true")]
    pub handoff: bool,
    #[serde(default = "default_true")]
    pub skills: bool,
    #[serde(default = "default_true")]
    pub hierarchy: bool,
    #[serde(default = "default_true")]
    pub tomind: bool,
    #[serde(default = "default_true")]
    pub causality: bool,
    #[serde(default = "default_true")]
    pub compress: bool,
    #[serde(default = "default_true")]
    pub memory_os: bool,
    #[serde(default = "default_true")]
    pub portable: bool,
    #[serde(default)]
    pub dreaming: bool,
    #[serde(default = "default_cognition_skill_promote")]
    pub skill_promote_successes: usize,
    #[serde(default = "default_cognition_skill_retire")]
    pub skill_retire_failures: usize,
    #[serde(default = "default_cognition_hierarchy_window")]
    pub hierarchy_window_hours: u64,
    #[serde(default = "default_cognition_w_recency")]
    pub stream_w_recency: f64,
    #[serde(default = "default_cognition_w_importance")]
    pub stream_w_importance: f64,
    #[serde(default = "default_cognition_w_relevance")]
    pub stream_w_relevance: f64,
    #[serde(default = "default_cognition_half_life_days")]
    pub recency_half_life_days: f64,
    #[serde(default = "default_cognition_stability_days")]
    pub default_stability_days: f64,
    #[serde(default = "default_cognition_bandit_c")]
    pub bandit_c: f64,
    #[serde(default = "default_cognition_affect_bias")]
    pub affect_bias: f64,
    #[serde(default = "default_cognition_sensory_capacity")]
    pub sensory_capacity: usize,
    #[serde(default = "default_cognition_sensory_top_k")]
    pub sensory_top_k: usize,
    #[serde(default = "default_cognition_working_budget_bytes")]
    pub working_budget_bytes: usize,
    #[serde(default = "default_cognition_reflection_threshold")]
    pub reflection_threshold: f64,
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
    #[must_use]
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
            type_retention_days: BTreeMap::new(),
            type_capture_enabled: BTreeMap::new(),
            type_retrieval_enabled: BTreeMap::new(),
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
            maintenance_owners: default_memory_maintenance_owners(),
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionsConfig {
    #[serde(default)]
    pub default_mode: Option<String>,
    #[serde(default)]
    pub auto_max_risk: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessagingConfig {
    #[serde(default = "default_cross_session_inbound")]
    pub cross_session_inbound: String,
    #[serde(default)]
    pub isolate_peer_machines: bool,
    #[serde(default)]
    pub dialog_expiry_minutes: Option<u32>,
    #[serde(default)]
    pub machine_id: String,
}

fn default_cross_session_inbound() -> String {
    defaults::configured("defaults.cross_session_inbound", "accept".to_string())
}

fn default_web_search_mode() -> String {
    defaults::configured("defaults.web_search_mode", "standard".to_string())
}

fn default_web_crawl_max_pages() -> usize {
    defaults::configured("defaults.web_crawl_max_pages", 10)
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
    #[must_use]
    pub fn permissions_default_mode(&self) -> Option<phoenix_security::trust::SessionMode> {
        let raw = self.permissions.default_mode.as_deref()?;
        let mode = phoenix_security::trust::SessionMode::parse(raw)?;
        if !mode.settable_from_settings() {
            return None;
        }
        Some(mode)
    }

    #[must_use]
    pub fn permissions_default_mode_request(&self) -> Option<phoenix_security::trust::SessionMode> {
        let raw = self.permissions.default_mode.as_deref()?;
        phoenix_security::trust::SessionMode::parse(raw)
    }

    #[must_use]
    pub fn permissions_auto_max_risk(&self) -> Option<phoenix_core::RiskLevel> {
        let raw = self.permissions.auto_max_risk.as_deref()?;
        phoenix_core::RiskLevel::parse(raw)
    }

    #[must_use]
    pub fn messaging_policy(&self) -> phoenix_security::trust::MessagingPolicy {
        let mut policy = phoenix_security::trust::MessagingPolicy::default();
        if let Some(inbound) =
            phoenix_security::trust::InboundPolicy::parse(&self.messaging.cross_session_inbound)
        {
            policy.inbound = inbound;
        }
        policy.isolate_peer_machines = self.messaging.isolate_peer_machines;
        if let Some(minutes) = self.messaging.dialog_expiry_minutes {
            policy.dialog_expiry_minutes = minutes;
        }
        policy
    }

    /// The outbound egress policy described by the `[security] egress_*`
    /// settings.
    ///
    /// This is the single reader of those fields. A deny entry always wins,
    /// an allow list only restricts when it is non-empty, and private
    /// addresses stay blocked unless `egress_allow_private` allows them.
    #[must_use]
    pub fn egress_policy(&self) -> phoenix_security::EgressPolicy {
        phoenix_security::EgressPolicy {
            allow_private_networks: self.security.egress_allow_private,
            allowed_hosts: self
                .security
                .egress_allowed_hosts
                .clone()
                .filter(|hosts| !hosts.is_empty()),
            denied_hosts: self.security.egress_denied_hosts.clone(),
            ..phoenix_security::EgressPolicy::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct SecurityConfig {
    #[serde(default)]
    pub workspace_roots: Vec<PathBuf>,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub allow_shell: bool,
    #[serde(default)]
    pub process_sandbox: ProcessSandboxMode,
    #[serde(default)]
    pub sandbox_mode: phoenix_sandbox::SandboxScope,
    #[serde(default = "default_sandbox_network_access")]
    pub sandbox_network_access: bool,
    #[serde(default)]
    pub sandbox_writable_roots: Vec<PathBuf>,
    #[serde(default)]
    pub sandbox_deny_read: Vec<PathBuf>,
    #[serde(default)]
    pub sandbox_allowed_hosts: Vec<String>,
    #[serde(default)]
    pub sandbox_allow_local_binding: bool,
    #[serde(default = "default_syntax_guard")]
    pub syntax_guard: bool,
    #[serde(default = "default_plan_lint")]
    pub plan_lint: String,
    #[serde(default)]
    pub sandbox_exclude_tmpdir: bool,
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
    #[serde(default)]
    pub gate: GateConfig,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GateConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub capabilities: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for SecurityConfig {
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
    #[serde(default)]
    pub otlp_endpoint: String,
    #[serde(default)]
    pub capture_provider_traffic: bool,
    #[serde(default = "default_capture_dir")]
    pub capture_dir: String,
}

fn default_capture_dir() -> String {
    defaults::configured("defaults.capture_dir", ".phoenix/captures".into())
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationRecipeConfig {
    pub criterion: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_verification_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub expected_exit_code: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct OrchestratorConfig {
    #[serde(default = "default_concurrency")]
    pub max_concurrency: usize,
    #[serde(default)]
    pub enable_subagents: bool,
    #[serde(default = "default_delegation_depth")]
    pub max_delegation_depth: u8,
    #[serde(default)]
    pub subagent_model: Option<String>,
    #[serde(default)]
    pub subagent_provider: Option<String>,
    #[serde(default = "default_heartbeat_seconds")]
    pub heartbeat_seconds: u64,
    #[serde(default)]
    pub delegation_worktree: bool,
    #[serde(default = "default_collaboration_mode")]
    pub collaboration: String,
    #[serde(default)]
    pub guardian: bool,
    /// AUTO-15: operator switch for the bounded auto-review sweep of tasks
    /// parked in `verifying`. This only enables the sweep; each task must still
    /// carry the explicit, low-risk `auto_review` evidence marker to be eligible.
    #[serde(default = "default_auto_review_enabled")]
    pub auto_review_enabled: bool,
    /// AUTO-15: minimum age, in seconds, of the park event before auto-review.
    #[serde(default = "default_auto_review_min_age_secs")]
    pub auto_review_min_age_secs: u64,
    /// AUTO-15: maximum auto-review attempts per task.
    #[serde(default = "default_auto_review_max_attempts")]
    pub auto_review_max_attempts: u32,
    #[serde(default)]
    pub verification_recipes: Vec<VerificationRecipeConfig>,
    #[serde(default)]
    pub tui: TuiConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct AutonomyConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_autonomy_mode")]
    pub mode: String,
    #[serde(default = "default_autonomy_tick_seconds")]
    pub tick_seconds: u64,
    #[serde(default = "default_autonomy_max_goals")]
    pub max_goals_in_flight: usize,
    #[serde(default = "default_true")]
    pub auto_staff: bool,
    #[serde(default = "default_autonomy_max_bots")]
    pub max_bots_per_goal: usize,
    #[serde(default = "default_true")]
    pub allow_web_research: bool,
    #[serde(default = "default_true")]
    pub allow_replan: bool,
    #[serde(default = "default_autonomy_max_replans")]
    pub max_replans_per_goal: u32,
    #[serde(default = "default_autonomy_max_repair_tasks")]
    pub max_repair_tasks_per_replan: usize,
    #[serde(default = "default_autonomy_stalled_ticks")]
    pub stalled_ticks_before_flag: u32,
}

impl Default for AutonomyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_autonomy_mode(),
            tick_seconds: default_autonomy_tick_seconds(),
            max_goals_in_flight: default_autonomy_max_goals(),
            auto_staff: true,
            max_bots_per_goal: default_autonomy_max_bots(),
            allow_web_research: true,
            allow_replan: true,
            max_replans_per_goal: default_autonomy_max_replans(),
            max_repair_tasks_per_replan: default_autonomy_max_repair_tasks(),
            stalled_ticks_before_flag: default_autonomy_stalled_ticks(),
        }
    }
}

fn default_autonomy_mode() -> String {
    defaults::configured("defaults.autonomy_mode", "supervised".to_string())
}

fn default_autonomy_tick_seconds() -> u64 {
    defaults::configured("defaults.autonomy_tick_seconds", 15)
}

fn default_autonomy_max_goals() -> usize {
    defaults::configured("defaults.autonomy_max_goals", 8)
}

fn default_autonomy_max_bots() -> usize {
    defaults::configured("defaults.autonomy_max_bots", 8)
}

fn default_autonomy_max_replans() -> u32 {
    defaults::configured("defaults.autonomy_max_replans", 3)
}

fn default_autonomy_max_repair_tasks() -> usize {
    defaults::configured("defaults.autonomy_max_repair_tasks", 8)
}

fn default_autonomy_stalled_ticks() -> u32 {
    defaults::configured("defaults.autonomy_stalled_ticks", 8)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DelegationConfig {
    #[serde(default)]
    pub backend: String,
    #[serde(default)]
    pub backends: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub fallback_providers: Option<Vec<String>>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub request_overrides: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub reasoning_effort: String,
    #[serde(default = "default_delegation_max_iterations")]
    pub max_iterations: u32,
    #[serde(default = "default_delegation_max_summary_chars")]
    pub max_summary_chars: usize,
    #[serde(default)]
    pub child_timeout_seconds: u64,
    #[serde(default = "default_delegation_max_children")]
    pub max_concurrent_children: usize,
    #[serde(default = "default_batch_max_result_chars")]
    pub batch_max_result_chars: usize,
    #[serde(default = "default_batch_max_attempts")]
    pub batch_max_attempts: usize,
    #[serde(default = "default_batch_result_preview_chars")]
    pub batch_result_preview_chars: usize,
    #[serde(default = "default_delegation_max_spawn_depth")]
    pub max_spawn_depth: u8,
    #[serde(default = "default_delegation_oneshot_children")]
    pub oneshot_max_children: usize,
}

impl Default for DelegationConfig {
    fn default() -> Self {
        Self {
            backend: String::new(),
            backends: BTreeMap::new(),
            model: None,
            provider: None,
            fallback_providers: None,
            base_url: None,
            api_key: None,
            request_overrides: BTreeMap::new(),
            reasoning_effort: String::new(),
            max_iterations: default_delegation_max_iterations(),
            max_summary_chars: default_delegation_max_summary_chars(),
            child_timeout_seconds: 0,
            max_concurrent_children: default_delegation_max_children(),
            batch_max_result_chars: default_batch_max_result_chars(),
            batch_max_attempts: default_batch_max_attempts(),
            batch_result_preview_chars: default_batch_result_preview_chars(),
            max_spawn_depth: default_delegation_max_spawn_depth(),
            oneshot_max_children: default_delegation_oneshot_children(),
        }
    }
}

impl DelegationConfig {
    #[must_use]
    pub fn configured_backend(&self) -> &str {
        let name = self.backend.trim();
        if name.is_empty() {
            DEFAULT_DELEGATION_BACKEND
        } else {
            name
        }
    }
}

pub const DEFAULT_DELEGATION_BACKEND: &str = "default";

pub const DELEGATION_BACKEND_NAME_PATTERN: &str = "^[a-z0-9][a-z0-9_-]{0,63}$";

#[must_use]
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
    defaults::configured("defaults.delegation_max_iterations", 250)
}
fn default_delegation_max_summary_chars() -> usize {
    defaults::configured("defaults.delegation_max_summary_chars", 24_000)
}
fn default_delegation_max_children() -> usize {
    defaults::configured("defaults.delegation_max_children", 10)
}

fn default_batch_max_result_chars() -> usize {
    defaults::configured("defaults.batch_max_result_chars", 100_000)
}

fn default_batch_max_attempts() -> usize {
    defaults::configured("defaults.batch_max_attempts", 3)
}

fn default_batch_result_preview_chars() -> usize {
    defaults::configured("defaults.batch_result_preview_chars", 2_000)
}
fn default_delegation_max_spawn_depth() -> u8 {
    defaults::configured("defaults.delegation_max_spawn_depth", 1)
}
fn default_delegation_oneshot_children() -> usize {
    defaults::configured("defaults.delegation_oneshot_children", 2)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TuiConfig {
    #[serde(default = "default_tui_theme")]
    pub theme: String,
    #[serde(default)]
    pub keymap: BTreeMap<String, String>,
}

impl Default for TuiConfig {
    fn default() -> Self {
        Self {
            theme: default_tui_theme(),
            keymap: BTreeMap::new(),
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
            auto_review_enabled: default_auto_review_enabled(),
            auto_review_min_age_secs: default_auto_review_min_age_secs(),
            auto_review_max_attempts: default_auto_review_max_attempts(),
            verification_recipes: Vec::new(),
            tui: TuiConfig::default(),
        }
    }
}

fn default_auto_review_enabled() -> bool {
    defaults::configured("defaults.auto_review_enabled", true)
}

fn default_auto_review_min_age_secs() -> u64 {
    defaults::configured("defaults.auto_review_min_age_secs", 900)
}

fn default_auto_review_max_attempts() -> u32 {
    defaults::configured("defaults.auto_review_max_attempts", 2)
}

fn default_verification_timeout_ms() -> u64 {
    defaults::configured("defaults.verification_timeout_ms", 120_000)
}

pub(crate) fn default_timeout_ms() -> u64 {
    defaults::configured("defaults.timeout_ms", 120_000)
}
pub(crate) fn default_max_retries() -> u32 {
    defaults::configured("defaults.max_retries", 2)
}
fn default_tool_timeout_ms() -> u64 {
    defaults::configured("defaults.tool_timeout_ms", 60_000)
}
fn default_max_output_bytes() -> usize {
    defaults::configured("defaults.max_output_bytes", 256 * 1024)
}
fn default_tool_search_mode() -> String {
    defaults::configured("defaults.tool_search_mode", "off".to_string())
}
fn default_commands_path() -> PathBuf {
    defaults::configured("defaults.commands_path", PathBuf::from("commands.toml"))
}
fn default_brain_root() -> PathBuf {
    defaults::configured("defaults.brain_root", PathBuf::from("brain"))
}
fn default_brain_core_files() -> Vec<String> {
    defaults::configured(
        "defaults.brain_core_files",
        ["SOUL.md", "USER.md", "AGENTS.md"]
            .into_iter()
            .map(str::to_string)
            .collect(),
    )
}
fn default_brain_contextual_files() -> Vec<String> {
    defaults::configured(
        "defaults.brain_contextual_files",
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
        .collect(),
    )
}
fn default_brain_preamble() -> String {
    defaults::configured("defaults.brain_preamble", "default".into())
}
fn default_brain_max_bytes() -> usize {
    defaults::configured("defaults.brain_max_bytes", 256 * 1024)
}
fn default_tool_search_threshold() -> usize {
    defaults::configured("defaults.tool_search_threshold", 24)
}
fn default_context_file_max_chars() -> usize {
    defaults::configured("defaults.context_file_max_chars", 16 * 1024)
}
fn default_context_files_total_max_chars() -> usize {
    defaults::configured("defaults.context_files_total_max_chars", 48 * 1024)
}
fn default_context_file_read_timeout_ms() -> u64 {
    defaults::configured("defaults.context_file_read_timeout_ms", 5_000)
}
fn default_max_steps() -> u64 {
    defaults::configured("defaults.max_steps", 60)
}
fn default_agent_request_timeout_seconds() -> u64 {
    defaults::configured("defaults.agent_request_timeout_seconds", 120)
}
fn default_memory_recall_budget_ms() -> u64 {
    defaults::configured("defaults.memory_recall_budget_ms", 1_500)
}

fn default_goal_loop_max_turns() -> usize {
    defaults::configured("defaults.goal_loop_max_turns", 32)
}

fn default_self_heal_max_retries() -> usize {
    defaults::configured("defaults.self_heal_max_retries", 3)
}

fn default_history_message_limit() -> usize {
    defaults::configured("defaults.history_message_limit", 500)
}
fn default_max_consecutive_tool_errors() -> u64 {
    defaults::configured("defaults.max_consecutive_tool_errors", 3)
}
pub(crate) fn default_retry_base_delay_ms() -> u64 {
    defaults::configured("defaults.retry_base_delay_ms", 250)
}
pub(crate) fn default_retry_max_delay_ms() -> u64 {
    defaults::configured("defaults.retry_max_delay_ms", 30_000)
}
pub(crate) fn default_cache_ttl_secs() -> u32 {
    defaults::configured("defaults.cache_ttl_secs", 300)
}
fn default_interrupt_message() -> bool {
    defaults::configured("defaults.interrupt_message", true)
}
fn default_retention_days() -> u64 {
    defaults::configured("defaults.retention_days", 90)
}
fn default_memory_retrieval_enabled() -> bool {
    defaults::configured("defaults.memory_retrieval_enabled", true)
}
fn default_memory_retrieval_limit() -> usize {
    defaults::configured("defaults.memory_retrieval_limit", 4)
}
fn default_memory_context_budget_bytes() -> usize {
    defaults::configured("defaults.memory_context_budget_bytes", 4096)
}
fn default_memory_parametric_budget_bytes() -> usize {
    defaults::configured("defaults.memory_parametric_budget_bytes", 1024)
}
fn default_memory_preference_budget_bytes() -> usize {
    defaults::configured("defaults.memory_preference_budget_bytes", 512)
}
fn default_memory_consolidation_interval_hours() -> u64 {
    defaults::configured("defaults.memory_consolidation_interval_hours", 24)
}
fn default_memory_maintenance_owners() -> Vec<String> {
    defaults::configured(
        "defaults.memory_maintenance_owners",
        vec![phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string()],
    )
}
fn default_memory_embedding_timeout_ms() -> u64 {
    defaults::configured("defaults.memory_embedding_timeout_ms", 30_000)
}
fn default_cognition_w_recency() -> f64 {
    defaults::configured("defaults.cognition_w_recency", 0.2)
}
fn default_cognition_w_importance() -> f64 {
    defaults::configured("defaults.cognition_w_importance", 0.3)
}
fn default_cognition_w_relevance() -> f64 {
    defaults::configured("defaults.cognition_w_relevance", 0.5)
}
fn default_cognition_half_life_days() -> f64 {
    defaults::configured("defaults.cognition_half_life_days", 7.0)
}
fn default_cognition_stability_days() -> f64 {
    defaults::configured("defaults.cognition_stability_days", 7.0)
}
fn default_cognition_bandit_c() -> f64 {
    defaults::configured("defaults.cognition_bandit_c", 1.2)
}
fn default_cognition_affect_bias() -> f64 {
    defaults::configured("defaults.cognition_affect_bias", 0.15)
}
fn default_cognition_sensory_capacity() -> usize {
    defaults::configured("defaults.cognition_sensory_capacity", 256)
}
fn default_cognition_sensory_top_k() -> usize {
    defaults::configured("defaults.cognition_sensory_top_k", 6)
}
fn default_cognition_working_budget_bytes() -> usize {
    defaults::configured("defaults.cognition_working_budget_bytes", 12_288)
}
fn default_cognition_reflection_threshold() -> f64 {
    defaults::configured("defaults.cognition_reflection_threshold", 0.65)
}
fn default_cognition_reflection_min_episodes() -> usize {
    defaults::configured("defaults.cognition_reflection_min_episodes", 5)
}
fn default_cognition_skill_promote() -> usize {
    defaults::configured("defaults.cognition_skill_promote", 3)
}
fn default_cognition_skill_retire() -> usize {
    defaults::configured("defaults.cognition_skill_retire", 2)
}
fn default_cognition_hierarchy_window() -> u64 {
    defaults::configured("defaults.cognition_hierarchy_window", 24)
}
fn default_log_level() -> String {
    defaults::configured("defaults.log_level", "info".into())
}
fn default_log_format() -> String {
    defaults::configured("defaults.log_format", "text".into())
}
fn default_metrics_interval_sec() -> u64 {
    defaults::configured("defaults.metrics_interval_sec", 60)
}
fn default_python_enabled() -> bool {
    defaults::configured("defaults.python_enabled", true)
}
fn default_python_port() -> u16 {
    defaults::configured("defaults.python_port", 0)
}
fn default_python_startup_timeout_ms() -> u64 {
    defaults::configured("defaults.python_startup_timeout_ms", 30_000)
}
fn default_python_max_output_bytes() -> usize {
    defaults::configured("defaults.python_max_output_bytes", 512 * 1024)
}
fn default_concurrency() -> usize {
    defaults::configured("defaults.concurrency", 4)
}
fn default_heartbeat_seconds() -> u64 {
    defaults::configured("defaults.heartbeat_seconds", 30)
}
fn default_delegation_depth() -> u8 {
    defaults::configured("defaults.delegation_depth", 2)
}

fn default_collaboration_mode() -> String {
    defaults::configured("defaults.collaboration_mode", "single".into())
}

fn default_compaction_threshold() -> usize {
    defaults::configured("defaults.compaction_threshold", 120)
}

fn default_compaction_keep_recent() -> usize {
    defaults::configured("defaults.compaction_keep_recent", 40)
}

fn default_micro_compaction_threshold() -> usize {
    defaults::configured("defaults.micro_compaction_threshold", 20)
}

fn default_micro_compaction_keep_recent() -> usize {
    defaults::configured("defaults.micro_compaction_keep_recent", 4)
}

fn default_micro_compaction_min_bytes() -> usize {
    defaults::configured("defaults.micro_compaction_min_bytes", 1_024)
}

fn default_context_archive_window_span() -> usize {
    defaults::configured("defaults.context_archive_window_span", 40)
}

fn default_context_archive_max_windows() -> usize {
    defaults::configured("defaults.context_archive_max_windows", 64)
}

fn default_context_archive_lineage_windows() -> usize {
    defaults::configured("defaults.context_archive_lineage_windows", 20)
}

fn default_context_archive_max_window_bytes() -> usize {
    defaults::configured("defaults.context_archive_max_window_bytes", 4 * 1024 * 1024)
}

fn default_code_timeout_ms() -> u64 {
    defaults::configured("defaults.code_timeout_ms", 30_000)
}

fn default_browser_headless() -> bool {
    defaults::configured("defaults.browser_headless", true)
}

fn default_browser_timeout_ms() -> u64 {
    defaults::configured("defaults.browser_timeout_ms", 30_000)
}

fn default_browser_backend() -> BrowserBackendSetting {
    defaults::configured("defaults.browser_backend", BrowserBackendSetting::ChromeCdp)
}

fn default_browser_engine_allowlist() -> Vec<String> {
    defaults::configured(
        "defaults.browser_engine_allowlist",
        vec!["chrome".to_string()],
    )
}

fn default_browser_idle_timeout_s() -> u64 {
    defaults::configured("defaults.browser_idle_timeout_s", 300)
}

fn default_browser_snapshot_max_depth() -> u32 {
    defaults::configured("defaults.browser_snapshot_max_depth", 8)
}

fn default_browser_snapshot_max_nodes() -> u32 {
    defaults::configured("defaults.browser_snapshot_max_nodes", 500)
}

fn default_tts_model() -> String {
    defaults::configured("defaults.tts_model", "tts-1".into())
}

fn default_tts_voice() -> String {
    defaults::configured("defaults.tts_voice", "alloy".into())
}

fn default_stt_model() -> String {
    defaults::configured("defaults.stt_model", "whisper-1".into())
}

fn default_speech_threads() -> i32 {
    defaults::configured("defaults.speech_threads", 2)
}

fn default_ocr_threads() -> i32 {
    defaults::configured("defaults.ocr_threads", 2)
}

fn default_web_search_backend() -> String {
    defaults::configured("defaults.web_search_backend", "duckduckgo".into())
}

fn default_tui_theme() -> String {
    defaults::configured("defaults.tui_theme", "default".into())
}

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

    fn configured_host() -> Config {
        let mut config = Config::default();
        // `validate` fails closed without an external SurrealDB store, so a
        // fixture that expects a valid config must declare one.
        config.database.surreal.endpoint = Some("ws://127.0.0.1:8000".into());
        config.providers.push(ProviderConfig {
            id: "test-local".into(),
            kind: ProviderKind::Ollama,
            base_url: ports::ollama_base_url(),
            ..ProviderConfig::default()
        });
        config
    }

    #[test]
    fn local_ocr_defaults_are_off_and_parsed_from_toml() {
        let defaults = ToolsConfig::default();
        assert!(!defaults.ocr_local);
        assert_eq!(defaults.ocr_models_dir, None);
        assert_eq!(defaults.ocr_threads, 2);

        let parsed: ToolsConfig = toml::from_str(
            "ocr_local = true\nocr_models_dir = \"C:/models/ocr\"\nocr_threads = 2\n",
        )
        .expect("parse");
        assert!(parsed.ocr_local);
        assert_eq!(parsed.ocr_models_dir.as_deref(), Some("C:/models/ocr"));
        assert_eq!(parsed.ocr_threads, 2);
    }

    #[test]
    fn browser_backend_defaults_to_chrome_and_parses_overrides() {
        let defaults = ToolsConfig::default();
        assert_eq!(defaults.browser_backend, BrowserBackendSetting::ChromeCdp);
        assert_eq!(defaults.browser_engine_allowlist, vec!["chrome".to_owned()]);
        assert_eq!(defaults.browser_agent_browser_binary, None);
        assert_eq!(defaults.browser_obscura_binary, None);
        assert_eq!(defaults.browser_idle_timeout_s, 300);
        assert_eq!(defaults.browser_snapshot_max_depth, 8);
        assert_eq!(defaults.browser_snapshot_max_nodes, 500);
        assert!(!defaults.browser_allow_private_network);

        let parsed: ToolsConfig = toml::from_str(
            "browser_backend = \"agent_browser\"\n\
             browser_engine_allowlist = [\"chrome\", \"obscura\"]\n\
             browser_agent_browser_binary = \"C:/tools/agent-browser.exe\"\n\
             browser_obscura_binary = \"obscura\"\n\
             browser_idle_timeout_s = 60\n\
             browser_snapshot_max_depth = 4\n\
             browser_snapshot_max_nodes = 120\n\
             browser_allow_private_network = true\n",
        )
        .expect("parse");
        assert_eq!(parsed.browser_backend, BrowserBackendSetting::AgentBrowser);
        assert_eq!(
            parsed.browser_engine_allowlist,
            vec!["chrome".to_owned(), "obscura".to_owned()]
        );
        assert_eq!(
            parsed.browser_agent_browser_binary.as_deref(),
            Some("C:/tools/agent-browser.exe")
        );
        assert_eq!(parsed.browser_obscura_binary.as_deref(), Some("obscura"));
        assert_eq!(parsed.browser_idle_timeout_s, 60);
        assert_eq!(parsed.browser_snapshot_max_depth, 4);
        assert_eq!(parsed.browser_snapshot_max_nodes, 120);
        assert!(parsed.browser_allow_private_network);

        assert!(toml::from_str::<ToolsConfig>("browser_backend = \"firefox\"").is_err());
    }

    #[test]
    fn local_speech_defaults_are_off_and_parsed_from_toml() {
        let defaults = ToolsConfig::default();
        assert!(!defaults.speech_local);
        assert_eq!(defaults.speech_models_dir, None);
        assert_eq!(defaults.speech_threads, 2);

        let parsed: ToolsConfig = toml::from_str(
            "speech_local = true\nspeech_models_dir = \"C:/models/speech\"\nspeech_threads = 2\n",
        )
        .expect("parse");
        assert!(parsed.speech_local);
        assert_eq!(
            parsed.speech_models_dir.as_deref(),
            Some("C:/models/speech")
        );
        assert_eq!(parsed.speech_threads, 2);
    }

    #[test]
    fn shared_frontend_provider_catalog_defaults_to_alpha_metadata_and_allows_override() {
        // The bundled YAML catalog was retired in the model-config
        // consolidation; the provider authority is the one source for
        // provider identity, bridged into the legacy frontend shape by the S4
        // bridge in `model_authority`.
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "openrouter".into(),
            enabled: true,
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://openrouter.ai/api/v1".into(),
            ..ProviderConfig::default()
        });
        model_authority::apply_authority(&mut config);
        let bundled = config.model_catalog().unwrap();
        assert!(!bundled.is_empty());
        assert!(bundled.iter().any(|provider| provider.id == "openrouter"));
        // Keyed authority providers stay unclassified; keyless ones carry
        // the factual `keyless_free` category (auth_type: none) with their
        // enabled models listed, capped at the catalog bound.
        assert!(bundled
            .iter()
            .filter(|provider| provider.id == "openrouter")
            .all(|provider| provider.category == "custom"));
        let keyless = bundled
            .iter()
            .find(|provider| provider.id == "ovhcloud-anonymous")
            .unwrap();
        assert_eq!(keyless.category, "keyless_free");
        assert!(!keyless.models.is_empty());

        let configured = Config {
            model_catalog: vec![ModelCatalogProvider {
                id: "private-gateway".into(),
                name: "Private Gateway".into(),
                category: "custom".into(),
                key_env: None,
                portal_url: String::new(),
                free_tier_note: String::new(),
                base_url: Some("https://gateway.example/v1".into()),
                default_use: None,
                models: Vec::new(),
            }],
            ..Config::default()
        };
        assert_eq!(configured.model_catalog().unwrap()[0].id, "private-gateway");
    }

    #[test]
    fn shared_frontend_provider_catalog_rejects_duplicate_and_unbounded_entries() {
        let mut config = Config::default();
        let entry = ModelCatalogProvider {
            id: "duplicate".into(),
            name: "Duplicate".into(),
            category: "custom".into(),
            key_env: None,
            portal_url: String::new(),
            free_tier_note: String::new(),
            base_url: None,
            default_use: None,
            models: Vec::new(),
        };
        config.model_catalog = vec![entry.clone(), entry];
        assert!(config.model_catalog().is_err());
    }

    #[test]
    fn peer_github_config_is_opt_in_and_rejects_unsafe_targets() {
        let mut config = configured_host();
        assert!(!config.peer_network.enabled);
        assert!(!config.peer_network.mdns_enabled);
        assert!(config.peer_network.github.repo.is_none());
        assert!(config.validate().is_empty());

        config.peer_network.github.repo = Some("phoenix-network/peer-cards".into());
        config.peer_network.github.token = Some(Secret::new("test-token"));
        assert!(config.validate().is_empty());

        config
            .peer_network
            .pairing_throttle
            .max_attempts_per_identity = 0;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.pairing_throttle.max_attempts_per_identity"));
        config
            .peer_network
            .pairing_throttle
            .max_attempts_per_identity = 5;

        config.peer_network.github.directory = "../private".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.github.directory"));
        config.peer_network.github.directory = ".alpha-network/peers".into();
        config.peer_network.github.branch = "release/../main".into();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "peer_network.github.branch"));
    }

    #[test]
    fn peer_github_branch_rejects_lock_suffixes_case_insensitively() {
        assert!(valid_peer_github_branch("main"));
        assert!(valid_peer_github_branch("release/v1.2"));
        // Git refuses any ref ending in `.lock`, including the bare name and
        // case variants on case-insensitive filesystems.
        assert!(!valid_peer_github_branch(".lock"));
        assert!(!valid_peer_github_branch("feature.lock"));
        assert!(!valid_peer_github_branch("feature.Lock"));
        assert!(!valid_peer_github_branch("feature.LOCK"));
    }

    #[test]
    fn peer_network_mdns_field_is_backward_compatible_and_opt_in() {
        let mut config = configured_host();
        config.peer_network.enabled = true;
        config.peer_network.mdns_enabled = true;
        assert!(config.validate().is_empty());
        let decoded: PeerNetworkConfig = toml::from_str("enabled = true").unwrap();
        assert!(decoded.enabled);
        assert!(!decoded.mdns_enabled);
    }

    #[test]
    fn realtime_voice_policy_has_bounded_defaults_and_rejects_invalid_limits() {
        let mut config = configured_host();
        assert_eq!(config.tools.realtime_voice.sample_rate, 16_000);
        assert_eq!(config.tools.realtime_voice.frame_ms, 20);
        assert!(config.validate().is_empty());

        config.tools.realtime_voice.sample_rate = 8_000;
        assert!(config.validate().is_empty());

        config.tools.realtime_voice.max_sessions = 0;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "tools.realtime_voice"));
    }

    #[test]
    fn computer_control_defaults_are_bounded_and_valid() {
        let config = configured_host();
        assert_eq!(
            config.tools.computer_confirm_policy,
            ComputerConfirmPolicy::Destructive
        );
        assert_eq!(config.tools.computer_capture_fps, 30);
        assert!(config.tools.computer_hud_enabled);
        assert_eq!(config.tools.computer_backend, ComputerBackend::Auto);
        assert_eq!(config.tools.computer_takeover_deadband_px, 8);
        assert_eq!(config.tools.computer_max_actions_per_second, 10);
        assert_eq!(config.tools.realtime_voice.live_provider, None);
        assert!(config.validate().is_empty());
    }

    #[test]
    fn computer_control_limits_reject_out_of_range_values() {
        let mut config = configured_host();
        for fps in [0, 61] {
            config.tools.computer_capture_fps = fps;
            assert!(
                config
                    .validate()
                    .iter()
                    .any(|error| error.path == "tools.computer_capture_fps"),
                "capture_fps {fps} should be rejected"
            );
        }
        config.tools.computer_capture_fps = 60;
        assert!(config.validate().is_empty());

        for deadband in [-1, 201] {
            config.tools.computer_takeover_deadband_px = deadband;
            assert!(
                config
                    .validate()
                    .iter()
                    .any(|error| error.path == "tools.computer_takeover_deadband_px"),
                "takeover_deadband_px {deadband} should be rejected"
            );
        }
        config.tools.computer_takeover_deadband_px = 0;
        assert!(config.validate().is_empty());

        for rate in [0, 101] {
            config.tools.computer_max_actions_per_second = rate;
            assert!(
                config
                    .validate()
                    .iter()
                    .any(|error| error.path == "tools.computer_max_actions_per_second"),
                "max_actions_per_second {rate} should be rejected"
            );
        }
        config.tools.computer_max_actions_per_second = 100;
        assert!(config.validate().is_empty());
    }

    #[test]
    fn computer_control_wire_names_are_snake_case_and_unknown_fields_still_rejected() {
        for (raw, expected) in [
            ("destructive", ComputerConfirmPolicy::Destructive),
            ("always", ComputerConfirmPolicy::Always),
            ("never", ComputerConfirmPolicy::Never),
        ] {
            let decoded =
                toml::from_str::<ToolsConfig>(&format!("computer_confirm_policy = \"{raw}\""));
            assert!(
                decoded.is_ok(),
                "confirm policy {raw} should decode: {decoded:?}"
            );
            if let Ok(decoded) = decoded {
                assert_eq!(decoded.computer_confirm_policy, expected);
            }
        }
        for (raw, expected) in [
            ("auto", ComputerBackend::Auto),
            ("x11", ComputerBackend::X11),
            ("wayland", ComputerBackend::Wayland),
            ("win32", ComputerBackend::Win32),
            ("macos", ComputerBackend::Macos),
        ] {
            let decoded = toml::from_str::<ToolsConfig>(&format!("computer_backend = \"{raw}\""));
            assert!(decoded.is_ok(), "backend {raw} should decode: {decoded:?}");
            if let Ok(decoded) = decoded {
                assert_eq!(decoded.computer_backend, expected);
            }
        }

        let decoded =
            toml::from_str::<ToolsConfig>("[realtime_voice]\nlive_provider = \"gemini-live\"");
        assert!(decoded.is_ok(), "live_provider should decode: {decoded:?}");
        if let Ok(decoded) = decoded {
            assert_eq!(
                decoded.realtime_voice.live_provider.as_deref(),
                Some("gemini-live")
            );
        }

        assert!(toml::from_str::<ToolsConfig>("computer_backend = \"solaris\"").is_err());
        assert!(toml::from_str::<ToolsConfig>("computer_unknown_setting = 1").is_err());
    }

    #[test]
    fn computer_backend_must_be_servable_by_the_host_build(
    ) -> Result<(), Box<dyn std::error::Error>> {
        // The expected set is selected by the target this test is compiled
        // for, independently of the implementation's own availability check.
        let native: &[ComputerBackend] = if cfg!(windows) {
            &[ComputerBackend::Win32]
        } else if cfg!(target_os = "linux") {
            &[ComputerBackend::X11, ComputerBackend::Wayland]
        } else if cfg!(target_os = "macos") {
            &[ComputerBackend::Macos]
        } else {
            &[]
        };

        let mut config = configured_host();
        for (backend, raw) in [
            (ComputerBackend::Auto, "auto"),
            (ComputerBackend::X11, "x11"),
            (ComputerBackend::Wayland, "wayland"),
            (ComputerBackend::Win32, "win32"),
            (ComputerBackend::Macos, "macos"),
        ] {
            config.tools.computer_backend = backend;
            let errors = config.validate();
            if backend == ComputerBackend::Auto || native.contains(&backend) {
                assert!(
                    errors.is_empty(),
                    "{raw} should validate on this host: {errors:?}"
                );
                continue;
            }
            let error = errors
                .iter()
                .find(|error| error.path == "tools.computer_backend")
                .ok_or_else(|| format!("{raw} should be rejected on this host"))?;
            assert!(
                error.message.contains(raw),
                "error for {raw} should name the configured value: {}",
                error.message
            );
        }
        Ok(())
    }

    #[test]
    fn batch_result_storage_limits_have_safe_defaults_and_validation() {
        let mut config = configured_host();
        assert_eq!(config.delegation.batch_max_result_chars, 100_000);
        assert_eq!(config.delegation.batch_result_preview_chars, 2_000);
        assert_eq!(config.delegation.batch_max_attempts, 3);
        assert!(config.validate().is_empty());

        config.delegation.batch_max_result_chars = 500;
        config.delegation.batch_result_preview_chars = 2_000;
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| error.path == "delegation.batch_max_result_chars"));
        assert!(errors
            .iter()
            .any(|error| error.path == "delegation.batch_result_preview_chars"));

        config.delegation.batch_max_attempts = 11;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "delegation.batch_max_attempts"));
    }

    #[test]
    fn per_type_memory_retention_rejects_unknown_names_and_excessive_lifetimes() {
        let mut config = configured_host();
        config
            .memory
            .type_retention_days
            .insert("episodic".into(), 180);
        assert!(config.validate().is_empty());

        config
            .memory
            .type_retention_days
            .insert("episode".into(), 30);
        config
            .memory
            .type_retention_days
            .insert("semantic".into(), 36_501);
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| { error.path == "memory.type_retention_days.episode" }));
        assert!(errors
            .iter()
            .any(|error| { error.path == "memory.type_retention_days.semantic" }));
    }

    #[test]
    fn memory_config_without_type_overrides_keeps_legacy_retention_behavior() {
        let config: MemoryConfig = toml::from_str("retention_days = 90").unwrap();
        assert_eq!(config.retention_days, 90);
        assert!(config.type_retention_days.is_empty());
    }

    #[test]
    fn per_type_capture_and_retrieval_reject_unknown_memory_names() {
        let mut config = configured_host();
        config
            .memory
            .type_capture_enabled
            .insert("episodic".into(), false);
        config
            .memory
            .type_retrieval_enabled
            .insert("semantic".into(), false);
        assert!(config.validate().is_empty());

        config
            .memory
            .type_capture_enabled
            .insert("episode".into(), false);
        config
            .memory
            .type_retrieval_enabled
            .insert("semantic_memory".into(), false);
        let errors = config.validate();
        assert!(errors
            .iter()
            .any(|error| { error.path == "memory.type_capture_enabled.episode" }));
        assert!(errors
            .iter()
            .any(|error| { error.path == "memory.type_retrieval_enabled.semantic_memory" }));
    }

    #[test]
    fn an_unrecognised_permission_mode_is_a_configuration_error() {
        let mut config = Config::default();
        config.permissions.default_mode = Some("something_new".into());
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
        assert!(
            !config
                .validate()
                .iter()
                .any(|error| error.path == "permissions.default_mode"),
            "a widening mode must not be a configuration error"
        );
        assert_eq!(
            config.permissions_default_mode_request(),
            Some(phoenix_security::trust::SessionMode::BypassPermissions)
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
        assert_eq!(policy.inbound, phoenix_security::trust::InboundPolicy::Ask);
        assert!(policy.isolate_peer_machines);
        assert_eq!(policy.expiry_seconds(), 540);
    }

    #[test]
    fn the_context_archive_section_parses_and_defaults_to_the_same_values() {
        let raw = r"
            [agent.context_archive]
            window_span = 10
            max_windows = 5
            lineage_windows = 3
        ";
        let config: Config = toml::from_str(raw).unwrap();
        let archive = &config.agent.context_archive;
        assert_eq!(archive.window_span, 10);
        assert_eq!(archive.max_windows, 5);
        assert_eq!(archive.lineage_windows, 3);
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
        assert!(archive.lineage_windows <= archive.max_windows);
    }

    #[test]
    fn database_tuning_is_read_from_config() {
        let raw = r#"
            [database.surreal]
            endpoint = "ws://127.0.0.1:8000"
            [database.surreal.tuning]
            query_timeout_ms = 45000
            prune_max_per_table = 500
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.database.surreal.tuning.query_timeout_ms, 45_000);
        assert_eq!(config.database.surreal.tuning.prune_max_per_table, 500);
    }

    #[test]
    fn agent_memory_recall_budget_is_configurable_and_defaults_to_1500() {
        assert_eq!(Config::default().agent.memory_recall_budget_ms, 1_500);
        let config: Config = toml::from_str(
            r"
            [agent]
            memory_recall_budget_ms = 2500
        ",
        )
        .unwrap();
        assert_eq!(config.agent.memory_recall_budget_ms, 2_500);
    }

    #[test]
    fn agent_loop_policy_is_configurable_and_defaults_to_todays_limits() {
        let defaults = Config::default();
        assert_eq!(defaults.agent.goal_loop_max_turns, 32);
        assert_eq!(defaults.agent.self_heal_max_retries, 3);
        assert_eq!(defaults.agent.history_message_limit, 500);

        let config: Config = toml::from_str(
            r"
            [agent]
            goal_loop_max_turns = 7
            self_heal_max_retries = 1
            history_message_limit = 42
        ",
        )
        .unwrap();
        assert_eq!(config.agent.goal_loop_max_turns, 7);
        assert_eq!(config.agent.self_heal_max_retries, 1);
        assert_eq!(config.agent.history_message_limit, 42);
    }

    #[test]
    fn agent_loop_policy_is_bounded() {
        let mut config = Config::default();
        config.agent.goal_loop_max_turns = 0;
        config.agent.self_heal_max_retries = 11;
        config.agent.history_message_limit = 0;
        let errors = config.validate();
        for path in [
            "agent.goal_loop_max_turns",
            "agent.self_heal_max_retries",
            "agent.history_message_limit",
        ] {
            assert!(
                errors.iter().any(|error| error.path == path),
                "expected a validation error for {path}, got {errors:?}"
            );
        }
    }

    #[test]
    fn the_operator_template_documents_every_database_setting() {
        let template = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../phoenix.toml.example"
        ))
        .unwrap();
        for key in [
            "namespace",
            "database",
            "endpoint",
            "path",
            "username",
            "password",
            "tuning",
        ] {
            assert!(
                template.contains(key),
                "phoenix.toml.example must document database.surreal.{key}"
            );
        }
    }

    #[test]
    fn the_evolution_section_uses_the_same_defaults_as_a_missing_section() {
        let raw = r#"
            [[providers]]
            id = "openai"
            kind = "open_ai_compatible"
            base_url = "https://api.openai.com/v1"
            api_key = "phoenix-test-api-key"

            [database.surreal]
            endpoint = "ws://127.0.0.1:8000"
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

            [database.surreal]
            endpoint = "ws://127.0.0.1:8000"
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
        assert!(toml::from_str::<Config>(raw).is_err());
    }

    #[test]
    fn topology_env_overrides_win_over_toml_but_not_over_cli_set() {
        let mut table: toml::Value = toml::from_str(
            r#"
            [server]
            bind = "127.0.0.1"
            port = 8181
            "#,
        )
        .unwrap();
        apply_topology_env_overrides(&mut table, Some("example.test"), Some("9443")).unwrap();
        let server = table.get("server").unwrap().as_table().unwrap();
        assert_eq!(
            server.get("bind").and_then(toml::Value::as_str),
            Some("example.test")
        );
        assert_eq!(
            server.get("port").and_then(toml::Value::as_integer),
            Some(9443)
        );

        // A CLI `--set` is applied after the environment layer, so it remains
        // the highest-precedence source.
        apply_override(&mut table, "server.port=9555").unwrap();
        let server = table.get("server").unwrap().as_table().unwrap();
        assert_eq!(
            server.get("port").and_then(toml::Value::as_integer),
            Some(9555)
        );

        let error = apply_topology_env_overrides(&mut table, None, Some("0")).unwrap_err();
        assert!(error.to_string().contains("server.port"), "{error}");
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
        assert_eq!(config.server.max_in_flight_runs, 128);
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

        let empty_sections: Config = toml::from_str(&format!(
            "{raw}\n[server]\n[tools]\n[agent]\n[observability]\n[python]\n"
        ))
        .unwrap();
        assert_eq!(config.server.port, empty_sections.server.port);
        assert_eq!(
            config.server.max_in_flight_runs,
            empty_sections.server.max_in_flight_runs
        );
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
    fn run_admission_limit_must_be_bounded() {
        let mut config = Config::default();
        config.server.max_in_flight_runs = 0;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "server.max_in_flight_runs"));
        config.server.max_in_flight_runs = 4_097;
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "server.max_in_flight_runs"));
    }

    #[test]
    fn peer_advertisement_settings_validate_and_default() {
        let mut config = Config::default();
        assert_eq!(config.server.peer_name, "Phoenix");
        assert_eq!(config.server.public_url, None);
        config.server.public_url = Some("file:///tmp/phoenix".into());
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "server.public_url"));
        config.server.public_url = Some("https://phoenix.example.test".into());
        config.server.peer_name.clear();
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "server.peer_name"));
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
    fn auto_review_operator_defaults_and_bounds_are_validated() {
        let defaults = Config::default();
        assert!(defaults.orchestrator.auto_review_enabled);
        assert_eq!(defaults.orchestrator.auto_review_min_age_secs, 900);
        assert_eq!(defaults.orchestrator.auto_review_max_attempts, 2);
        assert!(defaults
            .validate()
            .iter()
            .all(|error| !error.path.starts_with("orchestrator.auto_review")));

        let parsed: Config = toml::from_str(
            r"[orchestrator]
auto_review_enabled = false
auto_review_min_age_secs = 60
auto_review_max_attempts = 10
",
        )
        .unwrap();
        assert!(!parsed.orchestrator.auto_review_enabled);
        assert_eq!(parsed.orchestrator.auto_review_min_age_secs, 60);
        assert_eq!(parsed.orchestrator.auto_review_max_attempts, 10);
        assert!(parsed
            .validate()
            .iter()
            .all(|error| !error.path.starts_with("orchestrator.auto_review")));

        let mut too_young = Config::default();
        too_young.orchestrator.auto_review_min_age_secs = 59;
        assert!(too_young
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.auto_review_min_age_secs"));
        too_young.orchestrator.auto_review_min_age_secs = 86_401;
        assert!(too_young
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.auto_review_min_age_secs"));
        let mut too_many = Config::default();
        too_many.orchestrator.auto_review_max_attempts = 11;
        assert!(too_many
            .validate()
            .iter()
            .any(|error| error.path == "orchestrator.auto_review_max_attempts"));
    }

    #[test]
    fn agent_execution_limits_are_validated() {
        let mut invalid_steps = Config::default();
        invalid_steps.agent.max_steps = 0;
        assert!(invalid_steps
            .validate()
            .iter()
            .any(|error| error.path == "agent.max_steps"));
        invalid_steps.agent.max_steps = 201;
        assert!(invalid_steps
            .validate()
            .iter()
            .any(|error| error.path == "agent.max_steps"));
        let mut deep_research_steps = Config::default();
        deep_research_steps.agent.max_steps = 150;
        assert!(!deep_research_steps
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

            [database.surreal]
            endpoint = "ws://127.0.0.1:8000"
        "#;
        let config: Config = toml::from_str(raw).unwrap();
        let errs = config.validate();
        assert!(!errs.is_empty());
        assert!(errs[0].message.contains("unknown provider"));
    }

    #[test]
    fn shipped_example_config_parses_and_validates() {
        std::env::set_var("OPENAI_API_KEY", "phoenix-test-api-key");
        let raw = include_str!("../../../../phoenix.toml.example");
        let mut config: Config = toml::from_str(raw).unwrap();
        assert!(config.providers.is_empty());
        assert!(config.models.is_empty());
        assert!(config.default_model.is_none());
        assert!(!config.llm.enabled);
        // Runtime loading fills provider/model facts from the canonical
        // authorities before validation. The template deliberately does not
        // carry those facts inline.
        model_authority::apply_authority(&mut config);
        // The example leaves the store to the environment (endpoint or
        // PHOENIX_SURREAL_ENDPOINT); validation fails closed without one.
        config.database.surreal.endpoint = Some("ws://127.0.0.1:8000".into());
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
    fn egress_policy_reads_the_configured_allow_deny_and_private_settings() {
        let default_policy = Config::default().egress_policy();
        assert!(!default_policy.allow_private_networks);
        assert!(default_policy.allowed_hosts.is_none());
        assert_eq!(default_policy.denied_hosts, Vec::<String>::new());
        assert!(default_policy.allow_http);

        let configured: Config = toml::from_str(
            r#"
[security]
egress_allow_private = true
egress_allowed_hosts = ["api.example.com"]
egress_denied_hosts = ["blocked.example.com"]
"#,
        )
        .unwrap();
        let policy = configured.egress_policy();
        assert!(policy.allow_private_networks);
        assert_eq!(
            policy.allowed_hosts.as_deref(),
            Some(["api.example.com".to_string()].as_slice())
        );
        assert_eq!(policy.denied_hosts, ["blocked.example.com"]);

        let empty_allow: Config =
            toml::from_str("[security]\negress_allowed_hosts = []\n").unwrap();
        assert!(
            empty_allow.egress_policy().allowed_hosts.is_none(),
            "an empty allow list means no allow-list restriction"
        );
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

    #[cfg(windows)]
    #[test]
    fn windows_config_rejects_unenforceable_deny_network_shell_policy() {
        let mut config = Config::default();
        config.security.allow_shell = true;
        config.security.process_sandbox = ProcessSandboxMode::OsEnforced;
        config.security.sandbox_network_access = false;
        config.tools.shell_allowlist = vec!["cargo".into()];
        assert!(config
            .validate()
            .iter()
            .any(|error| error.path == "security.sandbox_network_access"));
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
        let path = Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            profile: Some("fast".into()),
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("fast-model"));
        assert!(!config.security.read_only);
        assert_eq!(config.providers.len(), 1);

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
        let path = Path::new("phoenix.toml");
        let options = ConfigLoadOptions {
            overrides: vec!["security.read_only=false".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert!(!config.security.read_only);

        let options = ConfigLoadOptions {
            overrides: vec!["default_model=my-model".into()],
            ..ConfigLoadOptions::default()
        };
        let config = Config::from_toml_layers(path, base, &options).unwrap();
        assert_eq!(config.default_model.as_deref(), Some("my-model"));

        let options = ConfigLoadOptions {
            overrides: vec!["nonsense=1".into()],
            ..ConfigLoadOptions::default()
        };
        let error = Config::from_toml_layers(path, base, &options).unwrap_err();
        assert!(error.to_string().contains("nonsense"));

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
    fn code_mode_settings_default_to_allow_without_a_report() {
        let settings = CodeModeSettings::default();
        assert_eq!(settings.dynamic_call_policy, "allow");
        assert!(!settings.report);
    }

    #[test]
    fn an_unknown_dynamic_call_policy_is_rejected() {
        let mut config = Config::default();
        config.code_mode.dynamic_call_policy = "sometimes".into();
        let issues = config.validate();
        assert!(issues
            .iter()
            .any(|issue| issue.path == "code_mode.dynamic_call_policy"));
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
            ProviderProfile {
                name: "openai".into(),
                display_name: "My gateway".into(),
                description: String::new(),
                aliases: Vec::new(),
                base_url: Some("http://127.0.0.1:9/v1".into()),
                models_url: None,
                auth_type: AuthType::None,
                env_vars: Vec::new(),
                wire_api: ProfileWireApi::ChatCompletions,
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

        let raw = "default_model = \"m\"\n[security]\nread_only = true\n";
        Config::reject_unknown_top_level_keys(&path, raw).expect("known keys are accepted");
    }

    #[test]
    fn ignore_user_config_returns_defaults_without_reading_the_user_file() {
        let options = ConfigLoadOptions {
            ignore_user_config: true,
            strict: true,
            ..ConfigLoadOptions::default()
        };
        let config = Config::load_with_options(options).unwrap();
        // Ignoring USER config does not ignore the shipped model authority:
        // providers and the default model are bridged from
        // `config/providers.toml` + `config/models.toml` (see the S4 bridge).
        assert!(!config.providers.is_empty());
        assert!(config.default_model.is_some());
    }

    #[test]
    fn per_user_config_discovery_accepts_installer_filenames() {
        let windows = per_user_config_candidates(Some(std::ffi::OsStr::new("roaming")), None, None);
        assert_eq!(
            windows,
            vec![
                PathBuf::from("roaming/phoenix/config.toml"),
                PathBuf::from("roaming/phoenix/phoenix.toml"),
            ]
        );

        let unix_xdg = per_user_config_candidates(
            None,
            Some(std::ffi::OsStr::new("xdg")),
            Some(std::ffi::OsStr::new("home")),
        );
        assert_eq!(
            unix_xdg,
            vec![
                PathBuf::from("xdg/phoenix/config.toml"),
                PathBuf::from("xdg/phoenix/phoenix.toml"),
            ]
        );
        let unix_home = per_user_config_candidates(None, None, Some(std::ffi::OsStr::new("home")));
        assert_eq!(
            unix_home,
            vec![
                PathBuf::from("home/.config/phoenix/config.toml"),
                PathBuf::from("home/.config/phoenix/phoenix.toml"),
            ]
        );
    }

    const LLM_TEST_KEY: &str = "PHOENIX_TEST_LLM_API_KEY_7C1F";
    const LLM_FLAT_TEST_KEY: &str = "PHOENIX_TEST_LLM_FLAT_KEY_3A9D";

    #[test]
    fn enabled_legacy_llm_uses_the_canonical_default_file() -> Result<(), String> {
        let root = toml::from_str::<toml::Value>("[llm]\nenabled = true\n")
            .map_err(|error| error.to_string())?;
        let settings = llm_file_settings(&root)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "enabled legacy importer returned no settings".to_string())?;
        assert_eq!(settings.file, default_llm_file());
        Ok(())
    }

    fn write_llm_case(dir: &tempfile::TempDir, llm: &str) -> (PathBuf, String) {
        std::fs::write(dir.path().join("llm.yaml"), llm).unwrap();
        let path = dir.path().join("phoenix.toml");
        let phoenix = "[llm]\nenabled = true\nfile = \"llm.yaml\"\nprofile = \"fast\"\n";
        (path, phoenix.to_string())
    }

    #[test]
    fn the_llm_file_selects_a_profile_and_normalizes_maps_and_shorthands() {
        std::env::set_var(LLM_TEST_KEY, "test-secret");
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            r"
version: 1
profile: default
defaults:
  default_provider: openrouter
  providers:
    openrouter:
      preset: openrouter
      api_key_env: PHOENIX_TEST_LLM_API_KEY_7C1F
  budgets:
    max_cost_usd: 1.5
    max_steps: 20
  model_defaults:
    context_window: 64000
    tags: [chat]
    pricing:
      output_per_million: 0.60
profiles:
  default:
    default_model: chat
    models:
      chat:
        model: openai/gpt-4o-mini
        max_output_tokens: 1024
  fast:
    default_model: chat
    models:
      chat:
        model: openai/gpt-4o-mini
        max_output_tokens: 256
        aliases: quick
        vision: true
        tools: true
        pricing:
          input_per_million: 0.15
    vision:
      model: chat
",
        );
        let config =
            Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default()).unwrap();

        assert!(config.llm.enabled);
        assert_eq!(config.llm.profile.as_deref(), Some("fast"));
        assert_eq!(config.default_model.as_deref(), Some("chat"));

        assert_eq!(config.providers.len(), 1);
        let provider = &config.providers[0];
        assert_eq!(provider.id, "openrouter");
        assert_eq!(provider.base_url, "https://openrouter.ai/api/v1");
        assert_eq!(provider.kind, ProviderKind::OpenAiCompatible);
        assert_eq!(provider.api_key.expose(), "test-secret");

        let model = config
            .models
            .iter()
            .find(|model| model.id == "chat")
            .expect("the selected profile's model");
        assert_eq!(model.provider, "openrouter");
        assert_eq!(model.model, "openai/gpt-4o-mini");
        assert_eq!(model.max_output_tokens, Some(256));
        assert_eq!(model.context_window, Some(64000));
        assert_eq!(model.aliases, vec!["quick"]);
        assert_eq!(model.tags, vec!["chat"]);
        let capabilities = model.capabilities.as_ref().expect("shorthand capabilities");
        assert!(capabilities.image_input.is_supported());
        assert!(capabilities.tool_calling.is_supported());
        assert_eq!(model.pricing.input_per_million, 0.15);
        assert_eq!(model.pricing.output_per_million, 0.60);

        assert!(config.tools.vision);
        assert_eq!(config.tools.vision_model.as_deref(), Some("chat"));
        assert_eq!(config.agent.budget.max_cost_micros, Some(1_500_000));
        assert_eq!(config.agent.budget.max_steps, Some(20));

        std::env::remove_var(LLM_TEST_KEY);
    }

    #[test]
    fn a_flat_llm_file_accepts_a_model_name_shorthand() {
        std::env::set_var(LLM_FLAT_TEST_KEY, "test-secret");
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            r"
default_provider: openai
default_model: mini
providers:
  openai:
    preset: openai
    api_key_env: PHOENIX_TEST_LLM_FLAT_KEY_3A9D
models:
  mini: gpt-4o-mini
",
        );
        let mut options = ConfigLoadOptions::default();
        let phoenix = phoenix.replace("profile = \"fast\"\n", "");
        options.profile = None;
        let config = Config::from_toml_layers(&path, &phoenix, &options).unwrap();
        assert_eq!(config.providers[0].base_url, "https://api.openai.com/v1");
        assert_eq!(config.models[0].id, "mini");
        assert_eq!(config.models[0].provider, "openai");
        assert_eq!(config.models[0].model, "gpt-4o-mini");
        assert_eq!(config.default_model.as_deref(), Some("mini"));
        std::env::remove_var(LLM_FLAT_TEST_KEY);
    }

    #[test]
    fn a_conflicting_default_model_in_two_files_is_rejected() {
        std::env::set_var(LLM_TEST_KEY, "test-secret");
        let dir = tempfile::tempdir().unwrap();
        let (path, mut phoenix) = write_llm_case(
            &dir,
            r"
version: 1
defaults:
  default_provider: openrouter
  providers:
    openrouter:
      preset: openrouter
      api_key_env: PHOENIX_TEST_LLM_API_KEY_7C1F
profiles:
  default:
    default_model: chat
    models:
      chat:
        model: openai/gpt-4o-mini
",
        );
        phoenix = format!("default_model = \"other\"\n{phoenix}");
        phoenix = phoenix.replace("profile = \"fast\"", "profile = \"default\"");
        let error = Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default())
            .expect_err("two disagreeing default models must not be silently merged");
        assert!(format!("{error}").contains("default_model"));
        std::env::remove_var(LLM_TEST_KEY);
    }

    #[test]
    fn the_default_model_resolver_accepts_an_alias_and_rejects_unconfigured_ids() {
        let config = Config {
            default_model: Some("chat".into()),
            models: vec![ModelConfig {
                id: "openrouter/gpt-4o-mini".into(),
                aliases: vec!["chat".into()],
                ..ModelConfig::default()
            }],
            ..Config::default()
        };
        assert_eq!(config.default_model_id(), Some("openrouter/gpt-4o-mini"));
        assert!(config.validate_model_id("openrouter/gpt-4o-mini").is_ok());
        assert!(config.validate_model_id("nemotron").is_err());
    }

    #[test]
    fn an_alias_valued_default_validates_resolves_and_is_never_rewritten() {
        let mut config = configured_host();
        config.default_model = Some("chat".into());
        config.models.push(ModelConfig {
            id: "openrouter/gpt-4o-mini".into(),
            provider: "test-local".into(),
            aliases: vec!["chat".into()],
            ..ModelConfig::default()
        });
        assert!(config.validate().is_empty(), "{:?}", config.validate());
        assert_eq!(config.default_model_id(), Some("openrouter/gpt-4o-mini"));

        // Reading through the one resolver does not mutate the operator value.
        assert_eq!(config.default_model.as_deref(), Some("chat"));
        config
            .finalize_env_overrides(Path::new("."))
            .expect("finalizing an alias-valued default must not rewrite or reject it");
        assert_eq!(
            config.default_model.as_deref(),
            Some("chat"),
            "no hidden alias -> id rewrite"
        );
        assert_eq!(config.default_model_id(), Some("openrouter/gpt-4o-mini"));
    }

    #[test]
    fn service_startup_grace_environment_override_is_bounded() {
        assert_eq!(parse_service_startup_grace("180").unwrap(), 180);
        assert_eq!(parse_service_startup_grace("0").unwrap(), 0);
        let error = parse_service_startup_grace("3601").unwrap_err();
        assert!(error.to_string().contains("between 0 and 3600"));
        assert!(parse_service_startup_grace("never").is_err());
    }

    #[test]
    fn an_unresolvable_default_model_is_rejected_by_validation() {
        let mut config = configured_host();
        config.default_model = Some("does-not-exist".into());
        config.models.push(ModelConfig {
            id: "configured-model".into(),
            provider: "test-local".into(),
            ..ModelConfig::default()
        });
        let errs = config.validate();
        assert!(
            errs.iter().any(|error| {
                error.path == "default_model" && error.message.contains("unresolved")
            }),
            "{errs:?}"
        );
        assert_eq!(config.default_model_id(), None);
    }

    #[test]
    fn a_profile_with_models_and_no_default_model_is_rejected() {
        std::env::set_var("PHOENIX_TEST_LLM_NO_DEFAULT_KEY", "test-secret");
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            r"
default_provider: openai
providers:
  openai:
    preset: openai
    api_key_env: PHOENIX_TEST_LLM_NO_DEFAULT_KEY
models:
  mini: gpt-4o-mini
",
        );
        let error = Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default())
            .expect_err("a profile with models must declare exactly one default_model");
        assert!(
            format!("{error}").contains("default_model"),
            "unexpected error: {error}"
        );
        std::env::remove_var("PHOENIX_TEST_LLM_NO_DEFAULT_KEY");
    }

    #[test]
    fn choosing_the_local_embedder_clears_an_inherited_remote_provider() {
        let dir = tempfile::tempdir().unwrap();
        for (name, body) in [
            ("local", "embeddings:\n      local: true\n"),
            ("enabled", "embeddings:\n      enabled: false\n"),
        ] {
            let (path, mut phoenix) =
                write_llm_case(&dir, &format!("version: 1\nprofiles:\n  fast:\n    {body}"));
            phoenix.push_str(
                "\n[memory]\n\
                 embedding_provider = \"remote\"\n\
                 embedding_model = \"text-embedding-3-small\"\n\
                 embedding_base_url = \"https://api.example.com/v1\"\n\
                 local_embedder = false\n",
            );
            let config = Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(
                config.memory.embedding_provider, None,
                "{name}: the remote provider inherited from phoenix.toml must be cleared"
            );
            assert_eq!(config.memory.embedding_model, None, "{name}");
            assert_eq!(config.memory.embedding_base_url, None, "{name}");
            assert!(config.memory.local_embedder, "{name}");
        }
    }

    #[test]
    fn a_remote_profile_keeps_the_remote_embedder() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut phoenix) = write_llm_case(
            &dir,
            "version: 1\nprofiles:\n  fast:\n    embeddings:\n      provider: openai\n      model: text-embedding-3-small\n",
        );
        phoenix.push_str(
            "\n[memory]\n\
             embedding_provider = \"remote\"\n\
             embedding_model = \"legacy\"\n\
             local_embedder = true\n",
        );
        let config =
            Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default()).unwrap();
        assert_eq!(config.memory.embedding_provider.as_deref(), Some("openai"));
        assert_eq!(
            config.memory.embedding_model.as_deref(),
            Some("text-embedding-3-small")
        );
    }

    #[test]
    fn a_profile_local_embedder_beats_a_remote_default() {
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            "version: 1\n\
             defaults:\n\
             \x20 embeddings:\n\
             \x20   provider: openai\n\
             \x20   model: text-embedding-3-small\n\
             profiles:\n\
             \x20 fast:\n\
             \x20   embeddings:\n\
             \x20     local: true\n",
        );
        let config =
            Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default()).unwrap();
        assert_eq!(config.memory.embedding_provider, None);
        assert_eq!(config.memory.embedding_model, None);
        assert!(config.memory.local_embedder);
    }

    #[test]
    fn inline_provider_keys_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            r"
providers:
  openai:
    preset: openai
    api_key: sk-literal-secret
models:
  mini:
    model: gpt-4o-mini
",
        );
        let error =
            Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default()).unwrap_err();
        let ConfigError::Validation(errors) = error else {
            panic!("expected a validation error");
        };
        assert!(
            errors[0].path.contains("providers.openai.api_key"),
            "{errors:?}"
        );
        assert!(errors[0].message.contains(".env"));
    }

    #[test]
    fn a_missing_provider_secret_names_the_environment_variable() {
        let dir = tempfile::tempdir().unwrap();
        let (path, phoenix) = write_llm_case(
            &dir,
            r"
providers:
  openrouter:
    preset: openrouter
    api_key_env: PHOENIX_TEST_LLM_DEFINITELY_MISSING_4B2A
models:
  chat:
    provider: openrouter
    model: openai/gpt-4o-mini
",
        );
        std::env::remove_var("PHOENIX_TEST_LLM_DEFINITELY_MISSING_4B2A");
        let error =
            Config::from_toml_layers(&path, &phoenix, &ConfigLoadOptions::default()).unwrap_err();
        let ConfigError::Validation(errors) = error else {
            panic!("expected a validation error");
        };
        assert!(
            errors[0]
                .message
                .contains("PHOENIX_TEST_LLM_DEFINITELY_MISSING_4B2A"),
            "{errors:?}"
        );
    }

    #[test]
    fn dotenv_parsing_handles_quotes_comments_and_exports() {
        let values = parse_dotenv(
            "# a comment\n\
             OPENROUTER_API_KEY=sk-plain # trailing comment\n\
             export ANTHROPIC_API_KEY=\"line\\nvalue\"\n\
             GEMINI_API_KEY='single quoted'\n\
             not a variable\n",
        );
        assert_eq!(
            values,
            vec![
                ("OPENROUTER_API_KEY".to_string(), "sk-plain".to_string()),
                ("ANTHROPIC_API_KEY".to_string(), "line\nvalue".to_string()),
                ("GEMINI_API_KEY".to_string(), "single quoted".to_string()),
            ]
        );
    }

    #[test]
    fn load_dotenv_does_not_override_the_process_environment() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        std::fs::write(
            &path,
            "PHOENIX_TEST_DOTENV_KEEP=from-file\nPHOENIX_TEST_DOTENV_NEW=\"from file\"\n",
        )
        .unwrap();
        std::env::set_var("PHOENIX_TEST_DOTENV_KEEP", "from-shell");
        std::env::remove_var("PHOENIX_TEST_DOTENV_NEW");
        std::env::set_var("PHOENIX_ENV_FILE", &path);
        let loaded = load_dotenv();
        std::env::remove_var("PHOENIX_ENV_FILE");
        assert_eq!(loaded, vec![path]);
        assert_eq!(
            std::env::var("PHOENIX_TEST_DOTENV_KEEP").as_deref(),
            Ok("from-shell")
        );
        assert_eq!(
            std::env::var("PHOENIX_TEST_DOTENV_NEW").as_deref(),
            Ok("from file")
        );
        std::env::remove_var("PHOENIX_TEST_DOTENV_KEEP");
        std::env::remove_var("PHOENIX_TEST_DOTENV_NEW");
    }

    #[test]
    fn the_out_of_box_service_defaults_to_enabled_system_scope() {
        let service = ServiceConfig::default();
        assert!(
            service.enabled,
            "SL-11: the lifecycle gate must not be off by default"
        );
        assert_eq!(
            service.scope,
            ServiceScope::System,
            "SL-07: boot persistence must be the default"
        );
        assert_eq!(ServiceScope::default(), ServiceScope::System);
        assert!(
            service.validate().is_empty(),
            "the defaults must be a valid combination"
        );
    }

    #[test]
    fn validation_explains_the_disabled_service_without_failing_load() {
        let mut service = ServiceConfig::default();
        assert!(service.lifecycle_explanation().is_none());

        service.enabled = false;
        service.autostart = true;
        let explanation = service
            .lifecycle_explanation()
            .expect("SL-11: the gate must be explained");
        assert!(explanation.contains("service.autostart=false"));
        assert!(explanation.contains("PHOENIX_SERVICE_FORCE=1"));
        assert!(
            service.validate().is_empty(),
            "an advisory note must not break an existing config"
        );
    }

    #[test]
    fn the_scheduler_tick_is_floored_at_the_documented_minimum() {
        let mut scheduler = SchedulerConfig {
            tick_seconds: 0,
            ..SchedulerConfig::default()
        };
        assert_eq!(
            scheduler.effective_tick_seconds(),
            MIN_SCHEDULER_TICK_SECONDS
        );

        scheduler.tick_seconds = 30;
        assert_eq!(scheduler.effective_tick_seconds(), 30);
    }
}
