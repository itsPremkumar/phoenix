//! Session policy (phoenix.policy.sandbox, phoenix.policy.presets, phoenix.policy.checkpoint).
//!
//! Three decisions that must be made per session rather than per call:
//!
//! * what a confined process may write and which programs may run;
//! * which permission preset is selected, and whether the effective grants have
//!   drifted into a custom state;
//! * when a turn boundary deserves a checkpoint.
//!
//! All three fail closed. An unreadable policy is a refusal, not a default allow.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Sandbox service name.
pub const SANDBOX_SERVICE: &str = "policy.sandbox";
/// Preset service name.
pub const PRESETS_SERVICE: &str = "policy.presets";
/// Checkpoint service name.
pub const CHECKPOINTS_SERVICE: &str = "policy.checkpoints";

/// How much a confined process may change on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileEffectMode {
    /// Reads only.
    ReadOnly,
    /// Writes under the declared roots.
    WorkspaceWrite,
    /// Unrestricted writes. Requires an explicit operator choice.
    DangerFullAccess,
}

/// Which programs may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    /// Nothing runs.
    Deny,
    /// Only programs on the allow list.
    AllowListed,
    /// Any bare program name.
    Trusted,
}

/// One session's confinement policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxPolicy {
    /// File effects.
    pub file_effects: FileEffectMode,
    /// Execution.
    pub execution: ExecutionMode,
    /// Whether network egress is permitted.
    pub network: bool,
    /// Programs allowed under AllowListed.
    pub allowed_programs: Vec<String>,
    /// Roots a workspace write may touch.
    pub write_roots: Vec<String>,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self {
            file_effects: FileEffectMode::WorkspaceWrite,
            execution: ExecutionMode::AllowListed,
            network: false,
            allowed_programs: Vec::new(),
            write_roots: Vec::new(),
        }
    }
}

/// One proposed execution.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxRequest {
    /// Bare program name.
    pub program: String,
    /// Literal arguments.
    pub args: Vec<String>,
    /// Working directory.
    #[serde(default)]
    pub cwd: Option<String>,
    /// Paths the call intends to write.
    #[serde(default)]
    pub write_paths: Vec<String>,
}

/// The argv a supervisor may execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfinedArgv {
    /// Bare program name.
    pub program: String,
    /// Literal arguments.
    pub args: Vec<String>,
    /// Working directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

/// Why a request was refused.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SandboxError {
    /// The program was not a bare name.
    #[error("program {0} must be a bare name without a path separator")]
    InvalidProgram(String),
    /// Execution is denied by policy.
    #[error("execution is denied by policy")]
    ExecutionDenied,
    /// The program is not on the allow list.
    #[error("program {0} is not allowed by policy")]
    ProgramDenied(String),
    /// The write is outside the permitted roots.
    #[error("write to {0} is outside the permitted roots")]
    WriteDenied(String),
    /// A read-only session attempted a write.
    #[error("a read-only session cannot write {0}")]
    ReadOnlyDenied(String),
}

/// Resolves one policy per session.
#[derive(Debug, Default, Clone)]
pub struct SandboxResolver {
    default: SandboxPolicy,
    per_session: std::sync::Arc<Mutex<HashMap<String, SandboxPolicy>>>,
}

impl SandboxResolver {
    /// Build a resolver with a fallback policy.
    pub fn new(default: SandboxPolicy) -> Self {
        Self {
            default,
            per_session: std::sync::Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Set one session's policy.
    pub fn set(&self, session: &str, policy: SandboxPolicy) {
        self.per_session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(session.to_string(), policy);
    }

    /// The policy in force for one session.
    pub fn resolve(&self, session: &str) -> SandboxPolicy {
        self.per_session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(session)
            .cloned()
            .unwrap_or_else(|| self.default.clone())
    }

    /// Confine one request, or refuse it.
    pub fn confine(
        &self,
        session: &str,
        request: &SandboxRequest,
    ) -> Result<ConfinedArgv, SandboxError> {
        let policy = self.resolve(session);
        if request.program.is_empty()
            || request.program.contains('/')
            || request.program.contains('\\')
            || request.program == "."
            || request.program == ".."
        {
            return Err(SandboxError::InvalidProgram(request.program.clone()));
        }
        match policy.execution {
            ExecutionMode::Deny => return Err(SandboxError::ExecutionDenied),
            ExecutionMode::AllowListed => {
                if !policy
                    .allowed_programs
                    .iter()
                    .any(|allowed| allowed == &request.program)
                {
                    return Err(SandboxError::ProgramDenied(request.program.clone()));
                }
            }
            ExecutionMode::Trusted => {}
        }
        for path in &request.write_paths {
            check_write(&policy, path)?;
        }
        Ok(ConfinedArgv {
            program: request.program.clone(),
            args: request.args.clone(),
            cwd: request.cwd.clone(),
        })
    }
}

fn normalize(path: &str) -> String {
    let slash = path.replace('\\', "/");
    let trimmed = slash.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn check_write(policy: &SandboxPolicy, path: &str) -> Result<(), SandboxError> {
    let normalized = normalize(path);
    if normalized.split('/').any(|part| part == "..") {
        return Err(SandboxError::WriteDenied(path.to_string()));
    }
    match policy.file_effects {
        FileEffectMode::DangerFullAccess => Ok(()),
        FileEffectMode::ReadOnly => Err(SandboxError::ReadOnlyDenied(path.to_string())),
        FileEffectMode::WorkspaceWrite => {
            let inside = policy
                .write_roots
                .iter()
                .map(|root| normalize(root))
                .any(|root| normalized == root || normalized.starts_with(&format!("{root}/")));
            if inside {
                Ok(())
            } else {
                Err(SandboxError::WriteDenied(path.to_string()))
            }
        }
    }
}

/// One selectable permission preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetOption {
    /// Option id.
    pub id: String,
    /// Display label.
    pub label: String,
    /// Grants this option implies.
    pub grants: BTreeSet<String>,
}

/// The set of options one deployment offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetSpec {
    /// Preset name.
    pub name: String,
    /// Offered options.
    pub options: Vec<PresetOption>,
    /// The option selected before anyone chooses.
    pub default_option: String,
}

/// The effective state derived from a selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetState {
    /// Selected option id.
    pub selected: String,
    /// Effective grants.
    pub grants: BTreeSet<String>,
    /// True when the grants carry additions beyond the selected option.
    pub custom: bool,
}

/// Why a preset operation failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PolicyError {
    /// The specification is unusable.
    #[error("invalid preset specification: {0}")]
    InvalidSpec(String),
    /// The option id is unknown.
    #[error("unknown preset option {0}")]
    UnknownOption(String),
}

impl PresetSpec {
    /// Validate the specification.
    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.options.is_empty() {
            return Err(PolicyError::InvalidSpec("no options".into()));
        }
        let mut seen = BTreeSet::new();
        for option in &self.options {
            if option.id.trim().is_empty() {
                return Err(PolicyError::InvalidSpec("an option id is empty".into()));
            }
            if !seen.insert(option.id.clone()) {
                return Err(PolicyError::InvalidSpec(format!(
                    "duplicate option {}",
                    option.id
                )));
            }
        }
        if !seen.contains(&self.default_option) {
            return Err(PolicyError::InvalidSpec(format!(
                "default option {} is not offered",
                self.default_option
            )));
        }
        Ok(())
    }

    /// Derive the effective state.
    pub fn state(
        &self,
        selected: Option<&str>,
        extra_grants: &BTreeSet<String>,
    ) -> Result<PresetState, PolicyError> {
        self.validate()?;
        let id = selected.unwrap_or(&self.default_option);
        let option = self
            .options
            .iter()
            .find(|option| option.id == id)
            .ok_or_else(|| PolicyError::UnknownOption(id.to_string()))?;
        let mut grants = option.grants.clone();
        grants.extend(extra_grants.iter().cloned());
        let custom = extra_grants
            .iter()
            .any(|grant| !option.grants.contains(grant));
        Ok(PresetState {
            selected: id.to_string(),
            grants,
            custom,
        })
    }
}

/// When to checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckpointPolicy {
    /// Checkpoint every N turns. Zero disables the periodic rule.
    pub every_turns: u32,
    /// Checkpoint after a turn that changed files.
    pub on_write: bool,
    /// Retain at most this many checkpoints.
    pub max_checkpoints: usize,
}

impl Default for CheckpointPolicy {
    fn default() -> Self {
        Self {
            every_turns: 5,
            on_write: true,
            max_checkpoints: 20,
        }
    }
}

/// The answer for one turn boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointDecision {
    /// Whether to take a checkpoint.
    pub should_checkpoint: bool,
    /// Why.
    pub reason: String,
    /// How many checkpoints to retain.
    pub prune_to: usize,
}

/// Decides checkpointing at turn boundaries.
#[derive(Debug, Clone)]
pub struct CheckpointScheduler {
    policy: CheckpointPolicy,
}

impl CheckpointScheduler {
    /// Build a scheduler.
    pub fn new(policy: CheckpointPolicy) -> Self {
        Self { policy }
    }

    /// The policy in force.
    pub fn policy(&self) -> CheckpointPolicy {
        self.policy
    }

    /// Decide for one completed turn.
    pub fn observe(&self, turn: u64, had_writes: bool) -> CheckpointDecision {
        let (should_checkpoint, reason) = if had_writes && self.policy.on_write {
            (true, "the turn changed files".to_string())
        } else if self.policy.every_turns > 0 && turn % u64::from(self.policy.every_turns) == 0 {
            (
                true,
                format!(
                    "periodic checkpoint every {} turns",
                    self.policy.every_turns
                ),
            )
        } else {
            (false, "no rule matched".to_string())
        };
        CheckpointDecision {
            should_checkpoint,
            reason,
            prune_to: self.policy.max_checkpoints,
        }
    }
}

/// The sandbox plugin (phoenix.policy.sandbox).
pub struct SandboxPolicyPlugin {
    manifest: PluginManifest,
    resolver: SandboxResolver,
}

impl SandboxPolicyPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.policy.sandbox";

    /// Build the plugin.
    pub fn new(default: SandboxPolicy) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "sandbox"));
        manifest.capabilities.extend([
            "policy.sandbox.per_session".to_string(),
            "policy.sandbox.confined_argv".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            resolver: SandboxResolver::new(default),
        }
    }
}

impl Default for SandboxPolicyPlugin {
    fn default() -> Self {
        Self::new(SandboxPolicy::default())
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SandboxPolicyPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(SANDBOX_SERVICE, std::sync::Arc::new(self.resolver.clone()))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

/// The preset plugin (phoenix.policy.presets).
pub struct PresetPlugin {
    manifest: PluginManifest,
    spec: PresetSpec,
}

impl PresetPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.policy.presets";

    /// Build the plugin.
    pub fn new(spec: PresetSpec) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "permission_presets"));
        manifest
            .capabilities
            .extend(["policy.permission_presets".to_string()]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, spec }
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for PresetPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, _settings: &serde_json::Value) -> Result<(), String> {
        self.spec.validate().map_err(|error| error.to_string())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(PRESETS_SERVICE, std::sync::Arc::new(self.spec.clone()))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

/// The checkpoint plugin (phoenix.policy.checkpoint).
pub struct CheckpointPolicyPlugin {
    manifest: PluginManifest,
    scheduler: CheckpointScheduler,
}

impl CheckpointPolicyPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.policy.checkpoint";

    /// Build the plugin.
    pub fn new(policy: CheckpointPolicy) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "checkpoint"));
        manifest
            .capabilities
            .extend(["policy.checkpoint_cadence".to_string()]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            scheduler: CheckpointScheduler::new(policy),
        }
    }
}

impl Default for CheckpointPolicyPlugin {
    fn default() -> Self {
        Self::new(CheckpointPolicy::default())
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for CheckpointPolicyPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(
                CHECKPOINTS_SERVICE,
                std::sync::Arc::new(self.scheduler.clone()),
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver() -> SandboxResolver {
        SandboxResolver::new(SandboxPolicy {
            file_effects: FileEffectMode::WorkspaceWrite,
            execution: ExecutionMode::AllowListed,
            network: false,
            allowed_programs: vec!["cargo".into(), "git".into()],
            write_roots: vec!["C:/work/project".into()],
        })
    }

    fn request(program: &str, writes: &[&str]) -> SandboxRequest {
        SandboxRequest {
            program: program.into(),
            args: vec!["--version".into()],
            cwd: Some("C:/work/project".into()),
            write_paths: writes.iter().map(|path| path.to_string()).collect(),
        }
    }

    #[test]
    fn an_allow_listed_program_runs_and_a_path_program_does_not() {
        let resolver = resolver();
        assert!(resolver.confine("s1", &request("cargo", &[])).is_ok());
        assert!(matches!(
            resolver.confine("s1", &request("rm", &[])),
            Err(SandboxError::ProgramDenied(_))
        ));
        assert!(matches!(
            resolver.confine("s1", &request("C:/Windows/cmd.exe", &[])),
            Err(SandboxError::InvalidProgram(_))
        ));
    }

    #[test]
    fn writes_inside_the_root_pass_and_outside_fail() {
        let resolver = resolver();
        assert!(resolver
            .confine("s1", &request("cargo", &["C:/work/project/src/main.rs"]))
            .is_ok());
        assert!(matches!(
            resolver.confine("s1", &request("cargo", &["C:/Windows/system32/x.dll"])),
            Err(SandboxError::WriteDenied(_))
        ));
        assert!(matches!(
            resolver.confine("s1", &request("cargo", &["C:/work/project/../secrets"])),
            Err(SandboxError::WriteDenied(_))
        ));
    }

    #[test]
    fn a_read_only_policy_refuses_every_write() {
        let resolver = SandboxResolver::new(SandboxPolicy {
            file_effects: FileEffectMode::ReadOnly,
            execution: ExecutionMode::Trusted,
            ..SandboxPolicy::default()
        });
        assert!(matches!(
            resolver.confine("s1", &request("cargo", &["target/x"])),
            Err(SandboxError::ReadOnlyDenied(_))
        ));
        assert!(resolver.confine("s1", &request("cargo", &[])).is_ok());
    }

    #[test]
    fn a_per_session_policy_overrides_the_default() {
        let resolver = resolver();
        resolver.set(
            "s2",
            SandboxPolicy {
                execution: ExecutionMode::Deny,
                ..SandboxPolicy::default()
            },
        );
        assert!(matches!(
            resolver.confine("s2", &request("cargo", &[])),
            Err(SandboxError::ExecutionDenied)
        ));
        assert!(resolver.confine("s1", &request("cargo", &[])).is_ok());
    }

    fn spec() -> PresetSpec {
        let mut read = BTreeSet::new();
        read.insert("fs.read".to_string());
        let mut write = read.clone();
        write.insert("fs.write".to_string());
        PresetSpec {
            name: "default".into(),
            options: vec![
                PresetOption {
                    id: "read_only".into(),
                    label: "Read only".into(),
                    grants: read,
                },
                PresetOption {
                    id: "workspace".into(),
                    label: "Workspace".into(),
                    grants: write,
                },
            ],
            default_option: "read_only".into(),
        }
    }

    #[test]
    fn a_selection_derives_grants_and_custom_state() {
        let spec = spec();
        let state = spec.state(None, &BTreeSet::new()).unwrap();
        assert_eq!(state.selected, "read_only");
        assert!(!state.custom);
        let mut extra = BTreeSet::new();
        extra.insert("net.egress".to_string());
        let state = spec.state(Some("workspace"), &extra).unwrap();
        assert!(state.custom);
        assert!(state.grants.contains("fs.write"));
        assert!(state.grants.contains("net.egress"));
    }

    #[test]
    fn an_unknown_or_invalid_preset_is_refused() {
        let spec = spec();
        assert!(matches!(
            spec.state(Some("nope"), &BTreeSet::new()),
            Err(PolicyError::UnknownOption(_))
        ));
        let mut broken = spec.clone();
        broken.default_option = "missing".into();
        assert!(broken.validate().is_err());
    }

    #[test]
    fn a_write_turn_checkpoints_and_a_quiet_turn_waits() {
        let scheduler = CheckpointScheduler::new(CheckpointPolicy {
            every_turns: 5,
            on_write: true,
            max_checkpoints: 20,
        });
        assert!(scheduler.observe(1, true).should_checkpoint);
        assert!(!scheduler.observe(1, false).should_checkpoint);
        assert!(scheduler.observe(5, false).should_checkpoint);
        assert_eq!(scheduler.observe(5, false).prune_to, 20);
    }

    #[tokio::test]
    async fn all_three_plugins_activate() {
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());

        let sandbox = SandboxPolicyPlugin::default();
        sandbox
            .activate(PluginContext::for_test(
                SandboxPolicyPlugin::ID,
                grants.clone(),
            ))
            .await
            .unwrap();

        let presets = PresetPlugin::new(spec());
        presets.validate_settings(&serde_json::json!({})).unwrap();
        presets
            .activate(PluginContext::for_test(PresetPlugin::ID, grants.clone()))
            .await
            .unwrap();

        let checkpoints = CheckpointPolicyPlugin::default();
        checkpoints
            .activate(PluginContext::for_test(CheckpointPolicyPlugin::ID, grants))
            .await
            .unwrap();
    }
}
