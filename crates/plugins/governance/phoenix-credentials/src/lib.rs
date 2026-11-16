use std::collections::BTreeMap;
use std::sync::Mutex;

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use thiserror::Error;

pub const CREDENTIALS_SERVICE: &str = "credentials.store";
pub const SCHEME_ENV: &str = "env";
pub const SCHEME_KEYRING: &str = "keyring";

const KNOWN_SCHEMES: &[&str] = &[SCHEME_ENV, SCHEME_KEYRING, "file"];

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct CredentialRef(String);

impl CredentialRef {
    pub fn parse(raw: &str) -> Result<Self, CredentialError> {
        let trimmed = raw.trim();
        let Some((scheme, target)) = trimmed.split_once(':') else {
            return Err(CredentialError::InvalidReference(format!(
                "{raw} is not a credential reference; use scheme:target, for example env:OPENAI_API_KEY"
            )));
        };
        if !KNOWN_SCHEMES.contains(&scheme) {
            return Err(CredentialError::InvalidReference(format!(
                "scheme {scheme} is not a credential reference; put the value in the secret store instead"
            )));
        }
        if target.trim().is_empty() {
            return Err(CredentialError::InvalidReference(format!(
                "reference {raw} has an empty target"
            )));
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn scheme(&self) -> &str {
        self.0
            .split_once(':')
            .map(|(scheme, _)| scheme)
            .unwrap_or("")
    }

    pub fn target(&self) -> &str {
        self.0
            .split_once(':')
            .map(|(_, target)| target)
            .unwrap_or("")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CredentialRef {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone)]
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SecretValue(<redacted>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CredentialInfo {
    pub reference: String,
    pub scheme: String,
    pub available: bool,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CredentialError {
    #[error("invalid credential reference: {0}")]
    InvalidReference(String),
    #[error("no resolver is registered for scheme {0}")]
    UnsupportedScheme(String),
    #[error("credential {0} is not set")]
    Missing(String),
    #[error("a resolver for scheme {0} is already registered")]
    DuplicateScheme(String),
}

pub trait CredentialResolver: Send + Sync {
    fn scheme(&self) -> &str;
    fn available(&self, target: &str) -> bool;
    fn resolve(&self, target: &str) -> Result<SecretValue, CredentialError>;
}

#[derive(Debug, Clone)]
pub struct MapResolver {
    scheme: String,
    values: BTreeMap<String, String>,
}

impl MapResolver {
    pub fn new(scheme: impl Into<String>, values: BTreeMap<String, String>) -> Self {
        Self {
            scheme: scheme.into(),
            values,
        }
    }
}

impl CredentialResolver for MapResolver {
    fn scheme(&self) -> &str {
        &self.scheme
    }

    fn available(&self, target: &str) -> bool {
        self.values.contains_key(target)
    }

    fn resolve(&self, target: &str) -> Result<SecretValue, CredentialError> {
        self.values
            .get(target)
            .map(SecretValue::new)
            .ok_or_else(|| CredentialError::Missing(format!("{}:{target}", self.scheme)))
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct EnvResolver;

impl CredentialResolver for EnvResolver {
    fn scheme(&self) -> &str {
        SCHEME_ENV
    }

    fn available(&self, target: &str) -> bool {
        std::env::var(target)
            .map(|value| !value.is_empty())
            .unwrap_or(false)
    }

    fn resolve(&self, target: &str) -> Result<SecretValue, CredentialError> {
        std::env::var(target)
            .map(SecretValue::new)
            .map_err(|_| CredentialError::Missing(format!("env:{target}")))
    }
}

#[derive(Default)]
pub struct CredentialStore {
    resolvers: Mutex<BTreeMap<String, std::sync::Arc<dyn CredentialResolver>>>,
}

impl std::fmt::Debug for CredentialStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CredentialStore")
    }
}

impl CredentialStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &self,
        resolver: std::sync::Arc<dyn CredentialResolver>,
    ) -> Result<(), CredentialError> {
        let scheme = resolver.scheme().to_string();
        let mut resolvers = self
            .resolvers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if resolvers.contains_key(&scheme) {
            return Err(CredentialError::DuplicateScheme(scheme));
        }
        resolvers.insert(scheme, resolver);
        Ok(())
    }

    pub fn resolve(&self, reference: &CredentialRef) -> Result<SecretValue, CredentialError> {
        let resolvers = self
            .resolvers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let resolver = resolvers
            .get(reference.scheme())
            .ok_or_else(|| CredentialError::UnsupportedScheme(reference.scheme().to_string()))?;
        resolver.resolve(reference.target())
    }

    pub fn info(&self, reference: &CredentialRef) -> Result<CredentialInfo, CredentialError> {
        let resolvers = self
            .resolvers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let resolver = resolvers
            .get(reference.scheme())
            .ok_or_else(|| CredentialError::UnsupportedScheme(reference.scheme().to_string()))?;
        Ok(CredentialInfo {
            reference: reference.to_string(),
            scheme: reference.scheme().to_string(),
            available: resolver.available(reference.target()),
        })
    }
}

pub struct CredentialsPlugin {
    manifest: PluginManifest,
    store: std::sync::Arc<CredentialStore>,
}

impl CredentialsPlugin {
    pub const ID: &'static str = "phoenix.credentials";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "credentials"));
        manifest.capabilities.extend([
            "credentials.reference".to_string(),
            "credentials.redacted_info".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        let store = CredentialStore::new();
        let _ = store.register(std::sync::Arc::new(EnvResolver));
        Self {
            manifest,
            store: std::sync::Arc::new(store),
        }
    }

    pub fn store(&self) -> std::sync::Arc<CredentialStore> {
        self.store.clone()
    }
}

impl Default for CredentialsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for CredentialsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(CREDENTIALS_SERVICE, self.store.clone())
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> CredentialStore {
        let store = CredentialStore::new();
        let mut values = BTreeMap::new();
        values.insert("TOKEN".to_string(), "super-secret".to_string());
        store
            .register(std::sync::Arc::new(MapResolver::new("env", values)))
            .unwrap();
        store
    }

    #[test]
    fn references_parse_into_scheme_and_target() {
        let reference = CredentialRef::parse("env:OPENAI_API_KEY").unwrap();
        assert_eq!(reference.scheme(), "env");
        assert_eq!(reference.target(), "OPENAI_API_KEY");
    }

    #[test]
    fn a_pasted_secret_is_refused_rather_than_stored() {
        assert!(matches!(
            CredentialRef::parse("sk-live-abc123"),
            Err(CredentialError::InvalidReference(_))
        ));
        assert!(matches!(
            CredentialRef::parse("literal:sk-live-abc123"),
            Err(CredentialError::InvalidReference(_))
        ));
        assert!(matches!(
            CredentialRef::parse("env:"),
            Err(CredentialError::InvalidReference(_))
        ));
    }

    #[test]
    fn a_registered_scheme_resolves_and_reports_availability() {
        let store = store();
        let reference = CredentialRef::parse("env:TOKEN").unwrap();
        assert_eq!(store.resolve(&reference).unwrap().expose(), "super-secret");
        assert!(store.info(&reference).unwrap().available);
        let missing = CredentialRef::parse("env:MISSING").unwrap();
        assert!(matches!(
            store.resolve(&missing),
            Err(CredentialError::Missing(_))
        ));
        assert!(!store.info(&missing).unwrap().available);
    }

    #[test]
    fn an_unregistered_scheme_is_reported() {
        let store = store();
        let reference = CredentialRef::parse("keyring:phoenix/openai").unwrap();
        assert!(matches!(
            store.resolve(&reference),
            Err(CredentialError::UnsupportedScheme(_))
        ));
    }

    #[test]
    fn duplicate_schemes_are_refused() {
        let store = store();
        assert!(matches!(
            store.register(std::sync::Arc::new(MapResolver::new(
                "env",
                BTreeMap::new()
            ))),
            Err(CredentialError::DuplicateScheme(_))
        ));
    }

    #[test]
    fn debug_output_never_contains_the_value() {
        let secret = SecretValue::new("super-secret");
        let rendered = format!("{secret:?}");
        assert!(!rendered.contains("super-secret"));
        assert_eq!(rendered, "SecretValue(<redacted>)");
        assert_eq!(secret.len(), "super-secret".len());
    }

    #[test]
    fn info_never_contains_the_value() {
        let store = store();
        let reference = CredentialRef::parse("env:TOKEN").unwrap();
        let rendered = serde_json::to_string(&store.info(&reference).unwrap()).unwrap();
        assert!(!rendered.contains("super-secret"));
        assert!(rendered.contains("TOKEN"));
    }

    #[tokio::test]
    async fn the_plugin_registers_the_store() {
        let plugin = CredentialsPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(CredentialsPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
        assert!(plugin
            .store()
            .info(&CredentialRef::parse("env:NOT_SET_ANYWHERE").unwrap())
            .unwrap()
            .available
            .eq(&false));
    }
}
