use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    EffectKind, PhoenixPlugin, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const SPILL_SERVICE: &str = "spill.store";
pub const SPILL_POLICY_SERVICE: &str = "spill.policy";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpillOwner {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpillSource {
    Tool {
        tool_name: String,
        call_id: String,
        label: String,
    },
    SessionReference {
        session_id: String,
        label: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveTextSpill {
    pub owner: SpillOwner,
    pub source: SpillSource,
    pub suggested_name: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpillRef {
    pub locator: String,
    pub bytes: usize,
    pub retrieval_hint: String,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SpillError {
    #[error("spill storage is unavailable: {0}")]
    Storage(String),
    #[error("invalid spill request: {0}")]
    Invalid(String),
}

#[async_trait]
pub trait SpillStore: Send + Sync {
    async fn save_text(&self, input: SaveTextSpill) -> Result<SpillRef, SpillError>;
}

#[derive(Clone)]
pub struct SpillStoreHandle {
    store: Arc<dyn SpillStore>,
}

impl SpillStoreHandle {
    pub fn new(store: Arc<dyn SpillStore>) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &Arc<dyn SpillStore> {
        &self.store
    }
}

impl std::fmt::Debug for SpillStoreHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SpillStoreHandle")
    }
}

#[derive(Debug, Clone)]
pub struct LocalSpillStore {
    root: std::path::PathBuf,
}

impl LocalSpillStore {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub fn sanitize_name(suggested: &str) -> String {
        let cleaned: String = suggested
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric()
                    || character == '-'
                    || character == '_'
                    || character == '.'
                {
                    character
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = cleaned.trim_start_matches(['.', '_', '-']);
        let bounded: String = trimmed.chars().take(64).collect();
        if bounded.is_empty() {
            "spill.txt".to_string()
        } else {
            bounded
        }
    }

    fn session_directory(&self, session_id: &str) -> std::path::PathBuf {
        let digest = Sha256::digest(session_id.as_bytes());
        let hex = digest
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        self.root.join(format!("session-{hex}"))
    }
}

#[cfg(unix)]
fn create_exclusive(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_exclusive(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[async_trait]
impl SpillStore for LocalSpillStore {
    async fn save_text(&self, input: SaveTextSpill) -> Result<SpillRef, SpillError> {
        if input.content.is_empty() {
            return Err(SpillError::Invalid("content is empty".into()));
        }
        let bytes = input.content.len();
        let directory = self.session_directory(&input.owner.session_id);
        let file_name = format!(
            "{}-{}",
            uuid::Uuid::new_v4().simple(),
            Self::sanitize_name(&input.suggested_name)
        );
        let path = directory.join(file_name);
        let content = input.content;

        let written = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&directory)
                .map_err(|error| SpillError::Storage(error.to_string()))?;
            let mut file =
                create_exclusive(&path).map_err(|error| SpillError::Storage(error.to_string()))?;
            use std::io::Write;
            file.write_all(content.as_bytes())
                .map_err(|error| SpillError::Storage(error.to_string()))?;
            file.flush()
                .map_err(|error| SpillError::Storage(error.to_string()))?;
            Ok::<std::path::PathBuf, SpillError>(path)
        })
        .await
        .map_err(|error| SpillError::Storage(error.to_string()))??;

        Ok(SpillRef {
            locator: written.to_string_lossy().into_owned(),
            bytes,
            retrieval_hint: "Read the full artifact with the read tool (or grep it) at this path."
                .to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpillOutcome {
    Inline {
        content: String,
    },
    Spilled {
        content: String,
        reference: SpillRef,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpillPolicyConfig {
    pub max_inline_tokens: usize,
    pub head_tokens: usize,
    pub tail_tokens: usize,
}

impl Default for SpillPolicyConfig {
    fn default() -> Self {
        Self {
            max_inline_tokens: 4_000,
            head_tokens: 500,
            tail_tokens: 500,
        }
    }
}

#[derive(Clone)]
pub struct SpillPolicy {
    store: Option<Arc<dyn SpillStore>>,
    config: SpillPolicyConfig,
}

impl std::fmt::Debug for SpillPolicy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SpillPolicy")
    }
}

impl SpillPolicy {
    pub fn new(store: Option<Arc<dyn SpillStore>>, config: SpillPolicyConfig) -> Self {
        Self { store, config }
    }

    pub fn fits_inline(&self, content: &str) -> bool {
        approximate_tokens(content) <= self.config.max_inline_tokens
    }

    pub async fn apply(
        &self,
        owner: SpillOwner,
        source: SpillSource,
        suggested_name: &str,
        content: &str,
    ) -> SpillOutcome {
        if self.fits_inline(content) {
            return SpillOutcome::Inline {
                content: content.to_string(),
            };
        }
        let Some(store) = &self.store else {
            return SpillOutcome::Inline {
                content: content.to_string(),
            };
        };
        let request = SaveTextSpill {
            owner,
            source,
            suggested_name: suggested_name.to_string(),
            content: content.to_string(),
        };
        match store.save_text(request).await {
            Ok(reference) => {
                let window = self.window(content);
                let content = format!(
                    "{}\n\n[output truncated: {} bytes spilled to {}. {}]",
                    window, reference.bytes, reference.locator, reference.retrieval_hint
                );
                SpillOutcome::Spilled { content, reference }
            }
            Err(error) => {
                tracing::warn!(error = %error, "spill failed; keeping the inline result");
                SpillOutcome::Inline {
                    content: content.to_string(),
                }
            }
        }
    }

    fn window(&self, content: &str) -> String {
        let head_budget = bytes_for_tokens(self.config.head_tokens);
        let tail_budget = bytes_for_tokens(self.config.tail_tokens);
        let head: String = content.chars().take(head_budget).collect();
        let tail_chars: Vec<char> = content.chars().rev().take(tail_budget).collect();
        let tail: String = tail_chars.into_iter().rev().collect();
        format!("{head}\n...\n{tail}")
    }
}

/// The rough token estimate shared by every budgeted output path: four bytes
/// per token.
pub const BYTES_PER_TOKEN: usize = 4;

/// The byte budget for a token budget, using [`BYTES_PER_TOKEN`].
pub fn bytes_for_tokens(tokens: usize) -> usize {
    tokens.saturating_mul(BYTES_PER_TOKEN)
}

pub fn approximate_tokens(content: &str) -> usize {
    content.len().div_ceil(BYTES_PER_TOKEN)
}

pub struct SpillPlugin {
    manifest: PluginManifest,
    store: Arc<LocalSpillStore>,
}

impl SpillPlugin {
    pub const ID: &'static str = "phoenix.spill";

    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("tools", "spill"));
        manifest.capabilities.extend([
            "seam.spill.store".to_string(),
            "tool.output.spill".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            store: Arc::new(LocalSpillStore::new(root)),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SpillPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let handle = Arc::new(SpillStoreHandle::new(self.store.clone()));
        context
            .register_service(SPILL_SERVICE, handle)
            .map_err(|error| error.to_string())?;
        if context.kernel().is_some() {
            context
                .record_effect(EffectKind::SeamProvider, "spill.store", None)
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(plugin = Self::ID, root = %self.store.root().display(), "spill provider mounted");
        Ok(())
    }
}

pub struct SpillPolicyPlugin {
    manifest: PluginManifest,
    config: SpillPolicyConfig,
}

impl SpillPolicyPlugin {
    pub const ID: &'static str = "phoenix.spill.policy";

    pub fn new(config: SpillPolicyConfig) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("tools", "spill"));
        manifest.dependencies.push(SpillPlugin::ID.to_string());
        manifest
            .capabilities
            .extend(["seam.spill.consumer".to_string()]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, config }
    }
}

#[async_trait]
impl PhoenixPlugin for SpillPolicyPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let handle = context
            .service::<SpillStoreHandle>(SPILL_SERVICE)
            .map_err(|error| format!("spill policy requires the spill provider: {error}"))?;
        let policy = Arc::new(SpillPolicy::new(
            Some(handle.store().clone()),
            self.config.clone(),
        ));
        context
            .register_service(SPILL_POLICY_SERVICE, policy)
            .map_err(|error| error.to_string())?;
        if context.kernel().is_some() {
            context
                .record_effect(EffectKind::SeamConsumer, "spill.policy", None)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn owner() -> SpillOwner {
        SpillOwner {
            session_id: "session-1".into(),
        }
    }

    fn source() -> SpillSource {
        SpillSource::Tool {
            tool_name: "web_fetch".into(),
            call_id: "call-1".into(),
            label: "result".into(),
        }
    }

    #[test]
    fn names_are_reduced_to_one_safe_segment() {
        assert_eq!(
            LocalSpillStore::sanitize_name("../../etc/passwd"),
            "etc_passwd"
        );
        assert_eq!(LocalSpillStore::sanitize_name(""), "spill.txt");
        assert_eq!(LocalSpillStore::sanitize_name("a/b\\c"), "a_b_c");
        let long = "x".repeat(200);
        assert_eq!(LocalSpillStore::sanitize_name(&long).len(), 64);
    }

    #[tokio::test]
    async fn provider_persists_verbatim_into_a_session_directory() {
        let root = tempfile::tempdir().unwrap();
        let store = LocalSpillStore::new(root.path());
        let content = "hello spill".to_string();
        let reference = store
            .save_text(SaveTextSpill {
                owner: owner(),
                source: source(),
                suggested_name: "result.txt".into(),
                content: content.clone(),
            })
            .await
            .unwrap();
        assert_eq!(reference.bytes, content.len());
        let path = std::path::Path::new(&reference.locator);
        assert_eq!(std::fs::read_to_string(path).unwrap(), content);
        let parent = path
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert!(parent.starts_with("session-"));
        assert!(!parent.contains("session-1"));
    }

    #[tokio::test]
    async fn empty_content_is_rejected() {
        let root = tempfile::tempdir().unwrap();
        let store = LocalSpillStore::new(root.path());
        let error = store
            .save_text(SaveTextSpill {
                owner: owner(),
                source: source(),
                suggested_name: "x".into(),
                content: String::new(),
            })
            .await
            .unwrap_err();
        assert!(matches!(error, SpillError::Invalid(_)));
    }

    #[tokio::test]
    async fn policy_keeps_small_results_inline_and_spills_large_ones() {
        let root = tempfile::tempdir().unwrap();
        let store: Arc<dyn SpillStore> = Arc::new(LocalSpillStore::new(root.path()));
        let policy = SpillPolicy::new(Some(store), SpillPolicyConfig::default());
        let small = "a".repeat(100);
        assert!(matches!(
            policy.apply(owner(), source(), "small", &small).await,
            SpillOutcome::Inline { .. }
        ));
        let large = "b".repeat(40_000);
        match policy.apply(owner(), source(), "large", &large).await {
            SpillOutcome::Spilled { content, reference } => {
                assert!(content.contains(&reference.locator));
                assert!(content.len() < large.len());
            }
            other => panic!("expected a spill, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn policy_degrades_to_inline_when_storage_fails() {
        struct Broken;
        #[async_trait]
        impl SpillStore for Broken {
            async fn save_text(&self, _input: SaveTextSpill) -> Result<SpillRef, SpillError> {
                Err(SpillError::Storage("disk full".into()))
            }
        }
        let policy = SpillPolicy::new(Some(Arc::new(Broken)), SpillPolicyConfig::default());
        let large = "c".repeat(40_000);
        assert!(matches!(
            policy.apply(owner(), source(), "large", &large).await,
            SpillOutcome::Inline { content } if content.len() == large.len()
        ));
    }

    #[tokio::test]
    async fn provider_plugin_registers_the_seam_service() {
        let root = tempfile::tempdir().unwrap();
        let plugin = SpillPlugin::new(root.path());
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(SpillPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
    }

    #[tokio::test]
    async fn policy_plugin_fails_loudly_without_the_provider() {
        let plugin = SpillPolicyPlugin::new(SpillPolicyConfig::default());
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(SpillPolicyPlugin::ID, grants);
        let error = plugin.activate(context).await.unwrap_err();
        assert!(error.contains("requires the spill provider"), "{error}");
    }
}
