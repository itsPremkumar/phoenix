use std::collections::BTreeMap;

use phoenix_core::ProviderKind;
use phoenix_model_config::schema::{AuthType as AuthorityAuthType, WireProtocol};
use serde::{Deserialize, Serialize};

/// Legacy embedded profiles removed in Wave 3. Provider facts now come from
/// `config/providers.toml` at runtime.
pub const BUILTIN_PROFILES: &str = "";

/// Provider profile catalogue text: prefers `config/catalogs/profiles.toml`
/// (or `PHOENIX_PROFILE_CATALOG_FILE`) and falls back to [`BUILTIN_PROFILES`].
pub use crate::catalog_loader::provider_profiles_text;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    ApiKey,
    OAuthDeviceCode,
    OAuthExternal,
    Copilot,
    AwsSdk,
    None,
}

impl AuthType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AuthType::ApiKey => "api_key",
            AuthType::OAuthDeviceCode => "oauth_device_code",
            AuthType::OAuthExternal => "oauth_external",
            AuthType::Copilot => "copilot",
            AuthType::AwsSdk => "aws_sdk",
            AuthType::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileWireApi {
    ChatCompletions,
    Responses,
    AnthropicMessages,
    GeminiGenerateContent,
    OllamaChat,
}

impl ProfileWireApi {
    #[must_use]
    pub fn kind(self) -> ProviderKind {
        match self {
            ProfileWireApi::ChatCompletions | ProfileWireApi::Responses => {
                ProviderKind::OpenAiCompatible
            }
            ProfileWireApi::AnthropicMessages => ProviderKind::Anthropic,
            ProfileWireApi::GeminiGenerateContent => ProviderKind::Gemini,
            ProfileWireApi::OllamaChat => ProviderKind::Ollama,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileWireApi::ChatCompletions => "chat_completions",
            ProfileWireApi::Responses => "responses",
            ProfileWireApi::AnthropicMessages => "anthropic_messages",
            ProfileWireApi::GeminiGenerateContent => "gemini_generate_content",
            ProfileWireApi::OllamaChat => "ollama_chat",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "wire serde DTO: each bool is an independent TOML flag and grouping them would change the public config schema"
)]
pub struct ProviderProfile {
    pub name: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub models_url: Option<String>,
    #[serde(default = "default_auth_type")]
    pub auth_type: AuthType,
    #[serde(default)]
    pub env_vars: Vec<String>,
    #[serde(default = "default_wire_api")]
    pub wire_api: ProfileWireApi,
    #[serde(default)]
    pub signup_url: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub supports_health_check: bool,
    #[serde(default)]
    pub supports_model_listing: bool,
    #[serde(default)]
    pub supports_vision: bool,
    /// Import-only pointer into operator config (until Stage D removes the
    /// built-in catalogue). This is NOT a competing default: the single source
    /// is operator config and the single resolver is
    /// [`crate::Config::default_model_id()`], which accepts a model id or alias.
    /// Readers must resolve through `Config`, never through this field.
    #[serde(default)]
    pub default_model: Option<String>,
}

fn default_auth_type() -> AuthType {
    AuthType::ApiKey
}

fn default_wire_api() -> ProfileWireApi {
    ProfileWireApi::ChatCompletions
}

/// Bridge the authority's credential kind onto the legacy profile vocabulary.
fn profile_auth_type(auth: AuthorityAuthType) -> AuthType {
    match auth {
        AuthorityAuthType::ApiKey => AuthType::ApiKey,
        AuthorityAuthType::None => AuthType::None,
        AuthorityAuthType::OAuthDeviceCode => AuthType::OAuthDeviceCode,
        AuthorityAuthType::OAuthExternal => AuthType::OAuthExternal,
        AuthorityAuthType::AwsSdk => AuthType::AwsSdk,
    }
}

/// Bridge the authority's wire protocol onto the legacy profile vocabulary.
fn profile_wire_api(protocol: WireProtocol) -> ProfileWireApi {
    match protocol {
        WireProtocol::Anthropic => ProfileWireApi::AnthropicMessages,
        WireProtocol::Gemini => ProfileWireApi::GeminiGenerateContent,
        WireProtocol::Ollama => ProfileWireApi::OllamaChat,
        WireProtocol::Responses => ProfileWireApi::Responses,
        // The remaining authority variants are OpenAI-shaped at this boundary.
        WireProtocol::OpenAiCompatible | WireProtocol::Bedrock | WireProtocol::Vertex => {
            ProfileWireApi::ChatCompletions
        }
    }
}

impl ProviderProfile {
    #[must_use]
    pub fn label(&self) -> &str {
        if self.display_name.is_empty() {
            &self.name
        } else {
            &self.display_name
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProviderProfileRegistry {
    profiles: BTreeMap<String, ProviderProfile>,
}

impl ProviderProfileRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The built-in profiles are a compatibility view of the provider
    /// authority (`config/providers.toml`), read through the one model-config
    /// loader. Only when the authority is unavailable does the legacy
    /// `profiles.toml` rollback catalogue apply.
    #[must_use]
    pub fn builtin() -> Self {
        let mut registry = Self::new();
        if let Ok(snapshot) = crate::model_config::load() {
            for entry in snapshot.catalog.providers().values() {
                let mut env_vars = Vec::new();
                if let Some(name) = &entry.api_key_env {
                    env_vars.push(name.clone());
                }
                env_vars.extend(entry.extra_env.iter().cloned());
                registry.register(ProviderProfile {
                    name: entry.id.clone(),
                    display_name: entry.display_name.clone(),
                    description: String::new(),
                    aliases: entry.aliases.clone(),
                    base_url: (!entry.base_url.is_empty()).then(|| entry.base_url.clone()),
                    models_url: entry.models_url.clone(),
                    auth_type: profile_auth_type(entry.auth_type),
                    env_vars,
                    wire_api: profile_wire_api(entry.wire_protocol),
                    signup_url: None,
                    hidden: !entry.enabled,
                    supports_health_check: false,
                    supports_model_listing: entry.models_url.is_some(),
                    supports_vision: false,
                    default_model: None,
                });
            }
        }
        if registry.profiles.is_empty() {
            // A malformed external catalogue must not erase the built-in
            // profiles, so fall back to the packaged blob.
            if registry.load_toml(provider_profiles_text()).is_err() {
                registry = Self::new();
                if let Err(error) = registry.load_toml(BUILTIN_PROFILES) {
                    tracing::warn!(%error, "failed to load builtin provider profiles");
                }
            }
        }
        registry
    }

    pub fn register(&mut self, profile: ProviderProfile) {
        self.profiles.insert(profile.name.clone(), profile);
    }

    /// Merge every provider profile in a TOML `[[provider]]` document into the
    /// registry, returning how many were registered.
    ///
    /// # Errors
    ///
    /// Returns a description of the parse failure when `document` is not valid
    /// TOML or does not match the provider profile schema.
    pub fn load_toml(&mut self, document: &str) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Document {
            #[serde(default)]
            provider: Vec<ProviderProfile>,
        }
        let parsed: Document = toml::from_str(document)
            .map_err(|error| format!("the provider profile catalogue is invalid: {error}"))?;
        let count = parsed.provider.len();
        for profile in parsed.provider {
            self.register(profile);
        }
        Ok(count)
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ProviderProfile> {
        if let Some(profile) = self.profiles.get(name) {
            return Some(profile);
        }
        self.profiles
            .values()
            .find(|profile| profile.aliases.iter().any(|alias| alias == name))
    }

    #[must_use]
    pub fn all(&self) -> Vec<ProviderProfile> {
        self.profiles.values().cloned().collect()
    }

    #[must_use]
    pub fn visible(&self) -> Vec<ProviderProfile> {
        self.profiles
            .values()
            .filter(|profile| !profile.hidden)
            .cloned()
            .collect()
    }

    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }
}

#[must_use]
pub fn builtin_profiles() -> Vec<ProviderProfile> {
    ProviderProfileRegistry::builtin().all()
}

pub type ProviderProfileConfig = ProviderProfile;

/// Apply a profile's base URL, provider kind and wire API to `provider`.
///
/// The profile only fills fields the provider has not configured itself: an
/// existing base URL is kept, and kind/wire API are only adopted when the
/// provider is still on the OpenAI-compatible default and the profile is not.
pub fn apply_profile(provider: &mut crate::ProviderConfig, profile: &ProviderProfile) {
    if provider.base_url.trim().is_empty() {
        if let Some(base_url) = &profile.base_url {
            provider.base_url.clone_from(base_url);
        }
    }
    let profile_kind = profile.wire_api.kind();
    if provider.kind == ProviderKind::OpenAiCompatible
        && provider.wire_api == crate::WireApi::ChatCompletions
        && profile_kind != ProviderKind::OpenAiCompatible
    {
        provider.kind = profile_kind;
        provider.wire_api = match profile.wire_api {
            ProfileWireApi::Responses => crate::WireApi::Responses,
            ProfileWireApi::ChatCompletions
            | ProfileWireApi::AnthropicMessages
            | ProfileWireApi::GeminiGenerateContent
            | ProfileWireApi::OllamaChat => crate::WireApi::ChatCompletions,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_catalogue_covers_twenty_six_provider_profiles() {
        let registry = ProviderProfileRegistry::builtin();
        assert!(
            registry.visible().len() >= 26,
            "expected at least 26 profiles, found {}",
            registry.visible().len()
        );
        for profile in registry.visible() {
            assert!(
                profile.base_url.is_some(),
                "{} has no base URL",
                profile.name
            );
            assert_ne!(profile.name, "");
        }
    }

    #[test]
    fn the_builtin_catalogue_parses() {
        let registry = ProviderProfileRegistry::builtin();
        assert_ne!(registry.names(), Vec::<String>::new());
    }

    #[test]
    fn a_builtin_profile_carries_its_endpoints() {
        let registry = ProviderProfileRegistry::builtin();
        let openai = registry.get("openai").expect("openai should be profiled");
        assert!(openai.base_url.is_some());
        assert_eq!(openai.auth_type, AuthType::ApiKey);
        assert_ne!(openai.env_vars, Vec::<String>::new());
    }

    #[test]
    fn a_profile_is_found_by_its_alias() {
        let registry = ProviderProfileRegistry::builtin();
        // `gemini` is an alias declared by the `google` entry in the provider
        // authority; the deleted profiles.toml used to carry the alias.
        let by_alias = registry.get("gemini");
        assert!(by_alias.is_some());
    }

    #[test]
    fn a_registered_profile_replaces_a_builtin_one() {
        let mut registry = ProviderProfileRegistry::builtin();
        let replacement = ProviderProfile {
            name: "openai".into(),
            display_name: "My gateway".into(),
            description: String::new(),
            aliases: Vec::new(),
            base_url: Some("http://127.0.0.1:1234/v1".into()),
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
        };
        registry.register(replacement);
        let profile = registry.get("openai").unwrap();
        assert_eq!(profile.label(), "My gateway");
        assert_eq!(
            profile.base_url.as_deref(),
            Some("http://127.0.0.1:1234/v1")
        );
    }

    #[test]
    fn a_malformed_catalogue_is_reported() {
        let mut registry = ProviderProfileRegistry::new();
        let error = registry.load_toml("this is not toml = = =").unwrap_err();
        assert!(error.contains("catalogue"));
    }

    #[test]
    fn a_wire_protocol_implies_its_provider_kind() {
        assert_eq!(
            ProfileWireApi::ChatCompletions.kind(),
            ProviderKind::OpenAiCompatible
        );
        assert_eq!(
            ProfileWireApi::AnthropicMessages.kind(),
            ProviderKind::Anthropic
        );
        assert_eq!(ProfileWireApi::OllamaChat.kind(), ProviderKind::Ollama);
    }

    #[test]
    fn a_hidden_profile_is_not_offered_but_is_still_known() {
        let mut registry = ProviderProfileRegistry::new();
        registry.register(ProviderProfile {
            name: "internal".into(),
            display_name: "Internal".into(),
            description: String::new(),
            aliases: Vec::new(),
            base_url: None,
            models_url: None,
            auth_type: AuthType::ApiKey,
            env_vars: Vec::new(),
            wire_api: ProfileWireApi::ChatCompletions,
            signup_url: None,
            hidden: true,
            supports_health_check: false,
            supports_model_listing: false,
            supports_vision: false,
            default_model: None,
        });
        assert_eq!(registry.visible(), Vec::<ProviderProfile>::new());
        assert!(registry.get("internal").is_some());
    }
}
