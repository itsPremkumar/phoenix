//! General debounced file watcher for the runtime configuration.
//!
//! The watcher polls the resolved target paths (`(len, mtime)` signature, the
//! same primitive as [`crate::model_config::watch`]), debounces stable changes
//! (500 ms by default), then re-reads every target, resolves the precedence
//! chain and asks the [`ConfigCoordinator`] to validate and swap. A parse or
//! validation failure keeps the last good snapshot and emits
//! `config.reload.rejected`. An unreadable target (file replaced, directory
//! moved) is retried with exponential backoff and a warning - the watcher
//! never dies silently. An absent target is not an error: it contributes no
//! layer (the lower layer is kept) and is skipped, so an optional file that
//! was never installed cannot stall the watcher in a rejection/backoff loop.
//!
//! `notify` is not a workspace dependency, so this deliberately reuses the
//! existing poll-based infrastructure instead of adding a new crate.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, ProvidersConfig};
use phoenix_plugin_sdk::PluginActivation;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::model_config::watch::{signature, Signature};
use crate::model_config::{SourceSet, MAX_CONFIG_BYTES};

use super::coordinator::{ConfigCoordinator, ReloadSource};
use super::precedence::{resolve_layers, ConfigLayers, Layer, LayerError, LayerSource};
use super::snapshot::Section;

pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(500);
pub const DEFAULT_BACKOFF_BASE: Duration = Duration::from_millis(250);
pub const DEFAULT_BACKOFF_MAX: Duration = Duration::from_secs(30);

/// The canonical sources, used to repair targets whose configured path does
/// not exist: the serve wiring derives `models.toml`/`providers.toml` from the
/// configuration directory, which is empty when `phoenix.toml` itself was
/// discovered as a relative path.
fn locator_sources() -> Option<SourceSet> {
    match crate::model_config::discover() {
        Ok(sources) => Some(sources),
        Err(error) => {
            tracing::debug!(
                %error,
                "watch targets are incomplete and the model-config locator found no sources"
            );
            None
        }
    }
}

/// The files the watcher re-reads. Paths are injected (resolved by the
/// locator in production, tempdirs in tests); `WatchTargets::resolved`
/// repairs configured paths that do not exist before watching starts.
#[derive(Debug, Clone)]
pub struct WatchTargets {
    pub models: PathBuf,
    pub providers: PathBuf,
    pub operator: PathBuf,
    /// Optional plugin enablement file with `[plugins.<id>]` tables.
    pub plugin_enablement: Option<PathBuf>,
}

impl WatchTargets {
    /// Resolve the model-config sources, leaving plugin enablement unwatched.
    #[must_use]
    pub fn from_sources(sources: &SourceSet) -> Self {
        Self {
            models: sources.models.clone(),
            providers: sources.providers.clone(),
            operator: sources.operator.clone(),
            plugin_enablement: None,
        }
    }

    #[must_use]
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![
            self.models.clone(),
            self.providers.clone(),
            self.operator.clone(),
        ];
        if let Some(plugin_enablement) = &self.plugin_enablement {
            paths.push(plugin_enablement.clone());
        }
        paths
    }

    /// Repair targets that do not exist through the model-config locator.
    ///
    /// Existing paths are always kept, so injected targets (tests, explicit
    /// operator paths) are never second-guessed. An absent optional plugin
    /// overlay is dropped instead of being polled forever.
    #[must_use]
    pub fn resolved(&self) -> Self {
        if self.is_fully_present() {
            return self.clone();
        }
        match locator_sources() {
            Some(sources) => {
                let resolved = self.resolved_with(&sources);
                if resolved.models != self.models
                    || resolved.providers != self.providers
                    || resolved.operator != self.operator
                {
                    tracing::debug!(
                        models = %resolved.models.display(),
                        providers = %resolved.providers.display(),
                        operator = %resolved.operator.display(),
                        "resolved absent watch targets through the model-config locator"
                    );
                }
                resolved
            }
            None => self.clone(),
        }
    }

    fn is_fully_present(&self) -> bool {
        self.models.is_file()
            && self.providers.is_file()
            && self.operator.is_file()
            && self.plugin_enablement.as_deref().is_none_or(Path::is_file)
    }

    /// Pure resolution core: keep every configured path that exists and fall
    /// back to the locator's source for the ones that do not.
    fn resolved_with(&self, sources: &SourceSet) -> Self {
        let pick = |configured: &Path, canonical: &Path| {
            if configured.is_file() {
                configured.to_path_buf()
            } else {
                canonical.to_path_buf()
            }
        };
        Self {
            models: pick(&self.models, &sources.models),
            providers: pick(&self.providers, &sources.providers),
            operator: pick(&self.operator, &sources.operator),
            plugin_enablement: self.plugin_enablement.clone().filter(|path| path.is_file()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetErrorKind {
    /// The target does not exist: it contributes no layer and is not retried.
    Absent,
    /// The file could not be stat'ed/opened/read: retry with backoff.
    Io,
    /// The content is not valid: keep the last good snapshot until it changes.
    Parse,
}

/// One target that could not be turned into a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetError {
    pub path: PathBuf,
    pub layer: LayerSource,
    pub section: Section,
    pub kind: TargetErrorKind,
    pub reason: String,
}

impl std::fmt::Display for TargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} ({}, {}): {}",
            self.path.display(),
            self.layer,
            self.section,
            self.reason
        )
    }
}

/// Plugin enablement file shape: `[plugins.<id>] enabled = ...`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct PluginEnablementFile {
    #[serde(default)]
    plugins: BTreeMap<String, PluginActivation>,
}

fn read_bounded(path: &Path, layer: LayerSource, section: Section) -> Result<String, TargetError> {
    let error = |kind: TargetErrorKind, reason: String| TargetError {
        path: path.to_path_buf(),
        layer,
        section,
        kind,
        reason,
    };
    let metadata = std::fs::metadata(path).map_err(|source| {
        if source.kind() == ErrorKind::NotFound {
            error(
                TargetErrorKind::Absent,
                format!("target does not exist: {source}"),
            )
        } else {
            error(TargetErrorKind::Io, format!("cannot stat file: {source}"))
        }
    })?;
    if metadata.len() > MAX_CONFIG_BYTES {
        return Err(error(
            TargetErrorKind::Parse,
            format!("file exceeds the config size cap of {MAX_CONFIG_BYTES} bytes"),
        ));
    }
    let file = File::open(path).map_err(|source| {
        if source.kind() == ErrorKind::NotFound {
            error(
                TargetErrorKind::Absent,
                format!("target does not exist: {source}"),
            )
        } else {
            error(TargetErrorKind::Io, format!("cannot open file: {source}"))
        }
    })?;
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| error(TargetErrorKind::Io, format!("cannot read file: {source}")))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_CONFIG_BYTES {
        return Err(error(
            TargetErrorKind::Parse,
            format!("file exceeds the config size cap of {MAX_CONFIG_BYTES} bytes"),
        ));
    }
    String::from_utf8(bytes).map_err(|source| {
        error(
            TargetErrorKind::Parse,
            format!("file is not UTF-8: {source}"),
        )
    })
}

fn read_toml<T: serde::de::DeserializeOwned>(
    path: &Path,
    layer: LayerSource,
    section: Section,
) -> Result<T, TargetError> {
    let text = read_bounded(path, layer, section)?;
    toml::from_str(&text).map_err(|source| TargetError {
        path: path.to_path_buf(),
        layer,
        section,
        kind: TargetErrorKind::Parse,
        reason: format!("cannot parse TOML: {source}"),
    })
}

/// Fold one target read into the layers: an absent source is skipped (its
/// layer field keeps whatever the base carried), any other failure is
/// collected for the caller.
fn record_target<T>(
    result: Result<T, TargetError>,
    errors: &mut Vec<TargetError>,
    apply: impl FnOnce(T),
) {
    match result {
        Ok(value) => apply(value),
        Err(error) if error.kind == TargetErrorKind::Absent => {
            tracing::debug!(
                path = %error.path.display(),
                section = error.section.as_str(),
                "watched configuration target is absent; keeping the lower layer"
            );
        }
        Err(error) => errors.push(error),
    }
}

/// Read every target and fold it into `base` (which may already carry admin
/// or workspace layers). The environment layer is re-read separately on every
/// reload by [`reload_from_targets`].
///
/// # Errors
///
/// Returns one [`TargetError`] per target that cannot be read or parsed; the
/// remaining targets are still folded into the returned layers.
pub fn read_target_layers(
    targets: &WatchTargets,
    base: &ConfigLayers,
) -> Result<ConfigLayers, Vec<TargetError>> {
    let mut layers = base.clone();
    let mut errors = Vec::new();

    record_target(
        read_toml::<ModelsConfig>(
            &targets.models,
            LayerSource::RepoDefaults,
            Section::ModelCatalog,
        ),
        &mut errors,
        |models| layers.repo_defaults.models = Some(models),
    );
    record_target(
        read_toml::<ProvidersConfig>(
            &targets.providers,
            LayerSource::RepoDefaults,
            Section::ModelCatalog,
        ),
        &mut errors,
        |providers| layers.repo_defaults.providers = Some(providers),
    );
    record_target(
        read_toml::<OperatorConfig>(
            &targets.operator,
            LayerSource::OperatorConfig,
            Section::OperatorSelections,
        ),
        &mut errors,
        |operator| layers.operator.operator = Some(operator),
    );
    if let Some(path) = &targets.plugin_enablement {
        record_target(
            read_toml::<PluginEnablementFile>(
                path,
                LayerSource::WorkspaceConfig,
                Section::PluginEnablement,
            ),
            &mut errors,
            |file| layers.workspace.plugins.extend(file.plugins),
        );
    }

    if errors.is_empty() {
        Ok(layers)
    } else {
        Err(errors)
    }
}

/// What a reload attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadOutcome {
    Applied {
        version: u64,
    },
    /// Content was read but rejected; the last good snapshot stays live.
    Rejected {
        failures: Vec<LayerError>,
        kept_version: u64,
    },
    /// A target could not be read; retry with backoff.
    Unavailable {
        errors: Vec<TargetError>,
        kept_version: u64,
    },
}

impl ReloadOutcome {
    /// The version live after this attempt: the new one when applied, the
    /// last good one otherwise.
    #[must_use]
    pub fn current_version(&self) -> u64 {
        match self {
            ReloadOutcome::Applied { version } => *version,
            ReloadOutcome::Rejected { kept_version, .. }
            | ReloadOutcome::Unavailable { kept_version, .. } => *kept_version,
        }
    }
}

/// Best-effort layer attribution for a validation failure that lost its
/// originating layer inside the coordinator.
fn layer_for_section(section: Section) -> LayerSource {
    match section {
        Section::ModelCatalog => LayerSource::RepoDefaults,
        Section::OperatorSelections => LayerSource::OperatorConfig,
        Section::PluginEnablement | Section::WorkspaceSettings => LayerSource::WorkspaceConfig,
    }
}

/// Re-read the targets, resolve the chain and publish through the
/// coordinator. This is the whole read-validate-swap unit, testable without
/// spawning the watcher thread.
pub fn reload_from_targets(
    targets: &WatchTargets,
    base: &ConfigLayers,
    coordinator: &ConfigCoordinator,
) -> ReloadOutcome {
    reload_from_targets_with_source(targets, base, coordinator, ReloadSource::FileWatcher)
}

/// [`reload_from_targets`] with an explicit writer source.
///
/// The file watcher is one writer; the admin API is another and must be
/// attributed as such in the structured `config.*` events. Both share this
/// one read-validate-swap body so the two paths can never diverge.
pub fn reload_from_targets_with_source(
    targets: &WatchTargets,
    base: &ConfigLayers,
    coordinator: &ConfigCoordinator,
    source: ReloadSource,
) -> ReloadOutcome {
    let kept_version = coordinator.version();
    let mut layers = match read_target_layers(targets, base) {
        Ok(layers) => layers,
        Err(errors) => {
            for error in &errors {
                tracing::warn!(
                    event = "config.reload.rejected",
                    source = %source,
                    section = error.section.as_str(),
                    reason = %error,
                    kept_version,
                );
            }
            return if errors.iter().any(|error| error.kind == TargetErrorKind::Io) {
                ReloadOutcome::Unavailable {
                    errors,
                    kept_version,
                }
            } else {
                ReloadOutcome::Rejected {
                    failures: errors
                        .iter()
                        .map(|error| LayerError {
                            layer: error.layer,
                            section: error.section,
                            reason: error.to_string(),
                        })
                        .collect(),
                    kept_version,
                }
            };
        }
    };

    // Re-evaluate the environment layer on every reload: a changed
    // `PHOENIX_*` value applies on the next file event without a restart.
    layers.environment = Layer::from_env();

    match resolve_layers(&layers) {
        Ok(candidate) => match coordinator.apply(candidate, source) {
            Ok(applied) => ReloadOutcome::Applied {
                version: applied.version,
            },
            Err(rejected) => ReloadOutcome::Rejected {
                failures: rejected
                    .failures
                    .into_iter()
                    .map(|failure| LayerError {
                        layer: layer_for_section(failure.section),
                        section: failure.section,
                        reason: failure.reason,
                    })
                    .collect(),
                kept_version: rejected.kept_version,
            },
        },
        Err(failures) => {
            for failure in &failures {
                tracing::warn!(
                    event = "config.reload.rejected",
                    source = %source,
                    section = failure.section.as_str(),
                    reason = %failure.reason,
                    kept_version,
                );
            }
            ReloadOutcome::Rejected {
                failures,
                kept_version,
            }
        }
    }
}

/// Debounce decision for one poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebounceAction {
    Wait,
    Fire,
}

/// Pure debounce state machine: a change fires only after the signature has
/// been stable for the whole debounce window.
#[derive(Debug, Default)]
pub struct Debouncer {
    pending: Option<(Signature, Instant)>,
}

impl Debouncer {
    pub fn observe(
        &mut self,
        observed: Signature,
        now: Instant,
        debounce: Duration,
    ) -> DebounceAction {
        match self.pending.take() {
            None => {
                self.pending = Some((observed, now));
                DebounceAction::Wait
            }
            Some((previous, _)) if previous != observed => {
                // Metadata moved again: restart the window.
                self.pending = Some((observed, now));
                DebounceAction::Wait
            }
            Some((previous, since)) if now.saturating_duration_since(since) < debounce => {
                self.pending = Some((previous, since));
                DebounceAction::Wait
            }
            Some(_) => DebounceAction::Fire,
        }
    }

    pub fn reset(&mut self) {
        self.pending = None;
    }
}

/// Exponential backoff for retrying an unreadable target.
#[must_use]
pub fn backoff_delay(attempt: u32, base: Duration, max: Duration) -> Duration {
    let factor = 1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX);
    base.saturating_mul(factor).min(max)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchParams {
    pub poll_interval: Duration,
    pub debounce: Duration,
    pub backoff_base: Duration,
    pub backoff_max: Duration,
}

impl Default for WatchParams {
    fn default() -> Self {
        Self {
            poll_interval: DEFAULT_POLL_INTERVAL,
            debounce: DEFAULT_DEBOUNCE,
            backoff_base: DEFAULT_BACKOFF_BASE,
            backoff_max: DEFAULT_BACKOFF_MAX,
        }
    }
}

/// Owns the watcher thread. Dropping it cancels and joins.
#[derive(Debug)]
pub struct RuntimeWatchHandle {
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
}

impl RuntimeWatchHandle {
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }
}

impl Drop for RuntimeWatchHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(handle) = self.thread.take() {
            if handle.join().is_err() {
                tracing::warn!("runtime config watcher thread panicked");
            }
        }
    }
}

fn watch_loop(
    targets: &WatchTargets,
    base: &ConfigLayers,
    coordinator: &ConfigCoordinator,
    cancel: &CancellationToken,
    params: WatchParams,
    initial_baseline: Option<Signature>,
) {
    let paths = targets.paths();
    // A caller that already published these exact files (the boot snapshot)
    // passes their signature so startup does not re-read, re-parse and
    // re-validate the same content. Without one, start empty so the first
    // stable sample is applied, even when the files already existed.
    let mut baseline = initial_baseline.unwrap_or_default();
    let mut debouncer = Debouncer::default();
    let mut backoff_attempt = 0u32;
    let mut last_unavailable: Option<String> = None;

    while !cancel.is_cancelled() {
        thread::sleep(params.poll_interval);
        if cancel.is_cancelled() {
            break;
        }

        let observed = signature(&paths);
        if observed == baseline {
            debouncer.reset();
            continue;
        }
        if debouncer.observe(observed.clone(), Instant::now(), params.debounce)
            != DebounceAction::Fire
        {
            continue;
        }

        match reload_from_targets(targets, base, coordinator) {
            ReloadOutcome::Applied { .. } | ReloadOutcome::Rejected { .. } => {
                // Content is stable and was handled: wait for the next change
                // instead of retrying the same bytes.
                baseline = observed;
                backoff_attempt = 0;
                last_unavailable = None;
            }
            ReloadOutcome::Unavailable { errors, .. } => {
                let summary = errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ");
                if last_unavailable.as_deref() != Some(summary.as_str()) {
                    tracing::warn!(
                        event = "config.watch.unavailable",
                        attempts = backoff_attempt,
                        reason = %summary,
                        "runtime config watch target is unreadable; retrying with backoff"
                    );
                    last_unavailable = Some(summary);
                }
                let delay = backoff_delay(backoff_attempt, params.backoff_base, params.backoff_max);
                backoff_attempt = backoff_attempt.saturating_add(1);
                // Keep the baseline so the same change is retried, and reset
                // the debounce so the retry is not delayed twice.
                debouncer.reset();
                thread::sleep(delay);
            }
        }
    }
}

/// Start the watcher. The caller keeps the handle alive for as long as
/// watching is desired.
pub fn spawn_watcher(
    targets: WatchTargets,
    base: ConfigLayers,
    coordinator: Arc<ConfigCoordinator>,
    cancel: CancellationToken,
    params: WatchParams,
) -> RuntimeWatchHandle {
    spawn_watcher_with_baseline(targets, base, coordinator, cancel, params, None)
}

/// [`spawn_watcher`] with an initial metadata signature.
///
/// When the caller has already published a snapshot of these exact files, it
/// passes [`signature`] of them here: the watcher then only fires for real
/// changes instead of re-applying the boot content. A change that lands after
/// the signature was sampled is still observed (the poll compares against the
/// live files), and `None` keeps the historical "apply the first stable
/// sample" behavior.
#[expect(
    clippy::needless_pass_by_value,
    reason = "public API; by-reference change ripples across the workspace and is tracked as a follow-up"
)]
pub fn spawn_watcher_with_baseline(
    targets: WatchTargets,
    base: ConfigLayers,
    coordinator: Arc<ConfigCoordinator>,
    cancel: CancellationToken,
    params: WatchParams,
    baseline: Option<Signature>,
) -> RuntimeWatchHandle {
    let targets = targets.resolved();
    let thread_cancel = cancel.clone();
    let thread = match thread::Builder::new()
        .name("phoenix-runtime-config-watch".to_string())
        .spawn(move || {
            watch_loop(
                &targets,
                &base,
                &coordinator,
                &thread_cancel,
                params,
                baseline,
            );
        }) {
        Ok(handle) => Some(handle),
        Err(error) => {
            tracing::error!(%error, "failed to spawn runtime config watcher thread");
            None
        }
    };
    RuntimeWatchHandle { cancel, thread }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use super::*;
    use crate::runtime_config::RuntimeConfig;

    const MODELS: &str = r#"
schema_version = 1

[aliases]
a = "p/m"
b = "p/m"

[[models]]
canonical_id = "p/m"
provider = "p"
upstream_name = "m"
display_name = "M"
context_window = 1
max_output_tokens = 1

[models.cost_per_million]
input = 0.0
output = 0.0
"#;

    const PROVIDERS: &str = r#"
schema_version = 1

[[providers]]
id = "p"
base_url = "https://example.invalid/v1"
"#;

    fn operator(default_model: &str) -> String {
        format!(
            r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "p"

[profiles.default]
default_model = "{default_model}"
"#
        )
    }

    const PLUGINS: &str = r"
[plugins.alpha]
enabled = true
";

    fn seed(dir: &Path) -> WatchTargets {
        std::fs::create_dir_all(dir).expect("create temp dir");
        let targets = WatchTargets {
            models: dir.join("models.toml"),
            providers: dir.join("providers.toml"),
            operator: dir.join("operator.toml"),
            plugin_enablement: Some(dir.join("plugins.toml")),
        };
        std::fs::write(&targets.models, MODELS).expect("write models");
        std::fs::write(&targets.providers, PROVIDERS).expect("write providers");
        std::fs::write(&targets.operator, operator("p/m")).expect("write operator");
        std::fs::write(
            targets.plugin_enablement.as_ref().expect("plugin path"),
            PLUGINS,
        )
        .expect("write plugins");
        targets
    }

    fn params() -> WatchParams {
        WatchParams {
            poll_interval: Duration::from_millis(10),
            debounce: Duration::from_millis(20),
            backoff_base: Duration::from_millis(10),
            backoff_max: Duration::from_millis(50),
        }
    }

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        condition()
    }

    #[test]
    fn debouncer_waits_for_a_stable_window() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let paths = targets.paths();
        let observed = signature(&paths);
        let now = Instant::now();
        let debounce = Duration::from_millis(100);
        let mut debouncer = Debouncer::default();

        assert_eq!(
            debouncer.observe(observed.clone(), now, debounce),
            DebounceAction::Wait,
            "first sample only starts the window"
        );
        assert_eq!(
            debouncer.observe(observed.clone(), now + Duration::from_millis(50), debounce),
            DebounceAction::Wait,
            "the window has not elapsed yet"
        );
        assert_eq!(
            debouncer.observe(observed, now + Duration::from_millis(120), debounce),
            DebounceAction::Fire
        );
    }

    #[test]
    fn debouncer_restarts_when_the_signature_changes() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let paths = targets.paths();
        let first = signature(&paths);
        std::fs::write(&targets.models, format!("{MODELS}\n")).expect("touch models");
        let second = signature(&paths);
        assert_ne!(first, second);
        let now = Instant::now();
        let debounce = Duration::from_millis(100);
        let mut debouncer = Debouncer::default();

        assert_eq!(
            debouncer.observe(first, now, debounce),
            DebounceAction::Wait
        );
        assert_eq!(
            debouncer.observe(second.clone(), now + Duration::from_millis(80), debounce),
            DebounceAction::Wait,
            "a new signature restarts the window"
        );
        // The window restarted at t0+80ms, so t0+150ms is only 70ms of
        // stability: the documented contract is that a change fires only
        // after the signature has been stable for the whole window.
        assert_eq!(
            debouncer.observe(second.clone(), now + Duration::from_millis(150), debounce),
            DebounceAction::Wait,
            "the restarted window has not elapsed yet"
        );
        assert_eq!(
            debouncer.observe(second, now + Duration::from_millis(190), debounce),
            DebounceAction::Fire,
            "fires once the restarted window elapses"
        );
    }

    #[test]
    fn backoff_grows_exponentially_and_is_capped() {
        let base = Duration::from_millis(100);
        let max = Duration::from_millis(500);
        assert_eq!(backoff_delay(0, base, max), Duration::from_millis(100));
        assert_eq!(backoff_delay(1, base, max), Duration::from_millis(200));
        assert_eq!(backoff_delay(2, base, max), Duration::from_millis(400));
        assert_eq!(backoff_delay(3, base, max), Duration::from_millis(500));
        assert_eq!(backoff_delay(99, base, max), Duration::from_millis(500));
    }

    #[test]
    fn read_target_layers_fills_every_watched_section() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let layers = read_target_layers(&targets, &ConfigLayers::default()).expect("read targets");
        assert!(layers.repo_defaults.models.is_some());
        assert!(layers.repo_defaults.providers.is_some());
        assert!(layers.operator.operator.is_some());
        assert!(layers.workspace.plugins.contains_key("alpha"));
    }

    #[test]
    fn reload_with_an_explicit_source_shares_the_read_validate_swap_body() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let coordinator = ConfigCoordinator::new(RuntimeConfig::default());

        let outcome = reload_from_targets_with_source(
            &targets,
            &ConfigLayers::default(),
            &coordinator,
            ReloadSource::AdminApi,
        );

        assert_eq!(outcome, ReloadOutcome::Applied { version: 1 });
        assert_eq!(coordinator.snapshot().operator.default_model(), Some("p/m"));
    }

    #[test]
    fn reload_applies_valid_files_and_keeps_last_good_on_parse_error() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let coordinator = ConfigCoordinator::new(RuntimeConfig::default());
        let base = ConfigLayers::default();

        let outcome = reload_from_targets(&targets, &base, &coordinator);
        assert_eq!(outcome, ReloadOutcome::Applied { version: 1 });
        let applied = coordinator.snapshot();

        std::fs::write(&targets.models, "schema_version = [broken").expect("corrupt models");
        let outcome = reload_from_targets(&targets, &base, &coordinator);
        match outcome {
            ReloadOutcome::Rejected {
                failures,
                kept_version,
            } => {
                assert_eq!(kept_version, 1);
                assert!(failures.iter().any(|failure| {
                    failure.section == Section::ModelCatalog
                        && failure.layer == LayerSource::RepoDefaults
                }));
            }
            other => panic!("expected rejection, got {other:?}"),
        }
        assert_eq!(coordinator.version(), 1);
        assert!(
            Arc::ptr_eq(&applied, &coordinator.snapshot()),
            "a malformed file must keep the last good snapshot"
        );
    }

    #[test]
    fn reload_rejects_an_invalid_candidate_but_keeps_the_snapshot() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let coordinator = ConfigCoordinator::new(RuntimeConfig::default());
        let base = ConfigLayers::default();
        reload_from_targets(&targets, &base, &coordinator);
        let applied = coordinator.snapshot();

        // Parses fine, but the operator now selects a model that does not
        // exist in the catalog: the whole candidate is invalid.
        std::fs::write(&targets.operator, operator("p/missing")).expect("write operator");
        let outcome = reload_from_targets(&targets, &base, &coordinator);
        assert!(matches!(
            outcome,
            ReloadOutcome::Rejected {
                kept_version: 1,
                ..
            }
        ));
        assert!(Arc::ptr_eq(&applied, &coordinator.snapshot()));
    }

    #[test]
    fn a_seeded_baseline_does_not_reapply_unchanged_targets() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let baseline = signature(&targets.paths());
        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::default()));
        let handle = spawn_watcher_with_baseline(
            targets.clone(),
            ConfigLayers::default(),
            Arc::clone(&coordinator),
            CancellationToken::new(),
            params(),
            Some(baseline),
        );

        thread::sleep(Duration::from_millis(300));
        assert_eq!(
            coordinator.version(),
            0,
            "a snapshot the caller already published must not be re-applied at startup"
        );

        std::fs::write(&targets.operator, operator("b")).expect("change operator");
        assert!(
            wait_until(Duration::from_secs(5), || coordinator.version() >= 1),
            "a real edit after the seeded baseline must still be applied"
        );
        assert_eq!(coordinator.snapshot().operator.default_model(), Some("b"));
        handle.cancel();
    }

    #[test]
    fn watcher_applies_changes_after_the_debounce() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::default()));
        let handle = spawn_watcher(
            targets.clone(),
            ConfigLayers::default(),
            Arc::clone(&coordinator),
            CancellationToken::new(),
            params(),
        );

        assert!(
            wait_until(Duration::from_secs(5), || coordinator.version() >= 1),
            "the watcher must apply the initial files"
        );

        std::fs::write(&targets.operator, operator("b")).expect("change operator");
        assert!(
            wait_until(Duration::from_secs(5), || coordinator.version() >= 2),
            "a stable change must be applied"
        );
        assert_eq!(coordinator.snapshot().operator.default_model(), Some("b"));
        handle.cancel();
    }

    #[test]
    fn watcher_survives_a_vanishing_target_and_recovers() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::default()));
        let handle = spawn_watcher(
            targets.clone(),
            ConfigLayers::default(),
            Arc::clone(&coordinator),
            CancellationToken::new(),
            params(),
        );
        assert!(wait_until(Duration::from_secs(5), || coordinator.version() >= 1));

        // An absent target is skipped, not retried; the watcher must stay
        // alive and apply the file again when it returns.
        std::fs::remove_file(&targets.operator).expect("remove operator");
        thread::sleep(Duration::from_millis(200));
        assert!(
            !handle.is_finished(),
            "a vanishing target must not kill the watcher"
        );
        std::fs::write(&targets.operator, operator("b")).expect("restore operator");

        assert!(
            wait_until(Duration::from_secs(5), || coordinator.version() >= 2),
            "the watcher must recover after the target returns"
        );
        assert_eq!(coordinator.snapshot().operator.default_model(), Some("b"));
        handle.cancel();
    }

    /// Regression for the live `config.reload.rejected` spam: the serve wiring
    /// derives `models.toml`/`providers.toml` from `phoenix.toml`'s parent,
    /// which is empty when the config was discovered as a relative path. The
    /// watcher then stat'ed a dangling `models.toml` and treated it as a
    /// retryable I/O failure on every backoff. Resolving through the locator
    /// must reach the existing authority files and apply them.
    #[test]
    fn dangling_target_base_resolves_to_the_locator_and_applies() {
        let temp = tempfile::tempdir().expect("temp dir");
        let real = temp.path().join("config");
        std::fs::create_dir_all(&real).expect("create config dir");
        let models = real.join("models.toml");
        let providers = real.join("providers.toml");
        let operator_path = real.join("operator.toml");
        std::fs::write(&models, MODELS).expect("write models");
        std::fs::write(&providers, PROVIDERS).expect("write providers");
        std::fs::write(&operator_path, operator("p/m")).expect("write operator");

        // Mirrors `base = ""`: every authority is joined onto a base that
        // does not exist.
        let stale = temp.path().join("deleted-install");
        let targets = WatchTargets {
            models: stale.join("models.toml"),
            providers: stale.join("providers.toml"),
            operator: stale.join("operator.toml"),
            plugin_enablement: Some(stale.join("plugins.toml")),
        };
        let sources = SourceSet {
            models: models.clone(),
            providers: providers.clone(),
            operator: operator_path.clone(),
            provenance: BTreeMap::new(),
        };

        let resolved = targets.resolved_with(&sources);
        assert_eq!(resolved.models, models);
        assert_eq!(resolved.providers, providers);
        assert_eq!(resolved.operator, operator_path);
        assert_eq!(
            resolved.plugin_enablement, None,
            "an absent optional overlay is dropped instead of polled forever"
        );

        let coordinator = ConfigCoordinator::new(RuntimeConfig::default());
        let outcome = reload_from_targets(&resolved, &ConfigLayers::default(), &coordinator);
        assert_eq!(outcome, ReloadOutcome::Applied { version: 1 });
    }

    #[test]
    fn a_complete_target_set_is_kept_verbatim() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());

        let resolved = targets.resolved();
        assert_eq!(resolved.models, targets.models);
        assert_eq!(resolved.providers, targets.providers);
        assert_eq!(resolved.operator, targets.operator);
        assert_eq!(resolved.plugin_enablement, targets.plugin_enablement);
    }

    #[test]
    fn absent_sources_are_skipped_not_reported_as_io_failures() {
        let temp = tempfile::tempdir().expect("temp dir");
        let mut targets = seed(temp.path());
        std::fs::remove_file(&targets.operator).expect("remove operator");
        targets.plugin_enablement = Some(temp.path().join("plugins-missing.toml"));

        let layers = read_target_layers(&targets, &ConfigLayers::default())
            .expect("absent sources are optional layers, not failures");
        assert!(layers.repo_defaults.models.is_some());
        assert!(layers.repo_defaults.providers.is_some());
        assert!(layers.operator.operator.is_none());
        assert!(layers.workspace.plugins.is_empty());
    }

    #[test]
    fn an_unreadable_target_is_still_a_retryable_io_error() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed(temp.path());
        std::fs::remove_file(&targets.models).expect("remove models");
        std::fs::create_dir(&targets.models).expect("replace models with a directory");

        let errors = read_target_layers(&targets, &ConfigLayers::default())
            .expect_err("a present but unreadable target must stay an error");
        assert!(errors
            .iter()
            .any(|error| { error.path == targets.models && error.kind == TargetErrorKind::Io }));
    }
}
