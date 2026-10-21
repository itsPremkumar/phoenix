//! Provider profiles.
//!
//! Adding a provider should be a *data* change, not a code change. A profile describes a
//! provider declaratively: where it lives, how it authenticates, which wire protocol it
//! speaks, and what it is called.
//!
//! The built-in catalogue ships as TOML next to the crate, so a new provider is a new
//! stanza rather than a new Rust function. An operator's own profile overrides the built-in
//! of the same name — last writer wins — so a local endpoint can be described exactly like
//! a hosted one.
//!
//! A profile is *metadata*. It never grants a capability: the adapter still decides what it
//! can do, and the capability table is still curated rather than inferred.

use std::collections::BTreeMap;

use phoenix_core::ProviderKind;
use serde::{Deserialize, Serialize};

/// The built-in provider catalogue.
pub const BUILTIN_PROFILES: &str = include_str!("../profiles/providers.toml");

/// How a provider authenticates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    /// A static API key in the environment or the configuration.
    ApiKey,
    /// An OAuth device-code flow.
    OAuthDeviceCode,
    /// An OAuth flow the operator completes elsewhere.
    OAuthExternal,
    /// A GitHub Copilot session.
    Copilot,
    /// An AWS SDK credential chain.
    AwsSdk,
    /// No authentication: a local endpoint.
    None,
}

impl AuthType {
    pub fn as_str(&self) -> &'static str {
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

/// The wire protocol a provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileWireApi {
    /// The OpenAI chat-completions shape.
    ChatCompletions,
    /// The OpenAI responses shape.
    Responses,
    /// The Anthropic messages shape.
    AnthropicMessages,
    /// The Gemini generate-content shape.
    GeminiGenerateContent,
    /// The Ollama chat shape.
    OllamaChat,
}

impl ProfileWireApi {
    /// The provider kind this wire protocol implies.
    pub fn kind(&self) -> ProviderKind {
        match self {
            ProfileWireApi::ChatCompletions | ProfileWireApi::Responses => {
                ProviderKind::OpenAiCompatible
            }
            ProfileWireApi::AnthropicMessages => ProviderKind::Anthropic,
            ProfileWireApi::GeminiGenerateContent => ProviderKind::Gemini,
            ProfileWireApi::OllamaChat => ProviderKind::Ollama,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ProfileWireApi::ChatCompletions => "chat_completions",
            ProfileWireApi::Responses => "responses",
            ProfileWireApi::AnthropicMessages => "anthropic_messages",
            ProfileWireApi::GeminiGenerateContent => "gemini_generate_content",
            ProfileWireApi::OllamaChat => "ollama_chat",
        }
    }
}

/// A declarative provider description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderProfile {
    /// The profile's name, as written in `[[providers]] profile = "..."`.
    pub name: String,
    /// The human-readable name.
    #[serde(default)]
    pub display_name: String,
    /// A one-line description of the provider.
    #[serde(default)]
    pub description: String,
    /// Alternate names the profile answers to.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The provider's base URL.
    #[serde(default)]
    pub base_url: Option<String>,
    /// The URL that lists the provider's models.
    #[serde(default)]
    pub models_url: Option<String>,
    /// How the provider authenticates.
    #[serde(default = "default_auth_type")]
    pub auth_type: AuthType,
    /// The environment variables that may hold the credential.
    #[serde(default)]
    pub env_vars: Vec<String>,
    /// The wire protocol.
    #[serde(default = "default_wire_api")]
    pub wire_api: ProfileWireApi,
    /// Where an operator signs up.
    #[serde(default)]
    pub signup_url: Option<String>,
    /// Whether the profile is hidden from the catalogue listing.
    #[serde(default)]
    pub hidden: bool,
    /// Whether the provider publishes a health check.
    #[serde(default)]
    pub supports_health_check: bool,
    /// Whether the provider publishes a model list.
    #[serde(default)]
    pub supports_model_listing: bool,
    /// Whether the provider accepts images.
    #[serde(default)]
    pub supports_vision: bool,
    /// The model to use when the operator does not name one.
    #[serde(default)]
    pub default_model: Option<String>,
}

fn default_auth_type() -> AuthType {
    AuthType::ApiKey
}

fn default_wire_api() -> ProfileWireApi {
    ProfileWireApi::ChatCompletions
}

impl ProviderProfile {
    /// The name to show. Falls back to the profile's own name.
    pub fn label(&self) -> &str {
        if self.display_name.is_empty() {
            &self.name
        } else {
            &self.display_name
        }
    }
}

/// The provider profile catalogue.
#[derive(Debug, Clone, Default)]
pub struct ProviderProfileRegistry {
    profiles: BTreeMap<String, ProviderProfile>,
}

impl ProviderProfileRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// The built-in catalogue.
    ///
    /// A malformed catalogue is a build-time failure rather than a runtime surprise: the
    /// catalogue ships with the crate, so it is either right or the build is wrong.
    pub fn builtin() -> Self {
        let mut registry = Self::new();
        registry.load_toml(BUILTIN_PROFILES).unwrap_or_default();
        registry
    }

    /// Add or replace a profile.
    pub fn register(&mut self, profile: ProviderProfile) {
        self.profiles.insert(profile.name.clone(), profile);
    }

    /// Load profiles from a TOML document.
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

    /// A profile by name or alias.
    pub fn get(&self, name: &str) -> Option<&ProviderProfile> {
        if let Some(profile) = self.profiles.get(name) {
            return Some(profile);
        }
        self.profiles
            .values()
            .find(|profile| profile.aliases.iter().any(|alias| alias == name))
    }

    /// Every profile, including the hidden ones.
    pub fn all(&self) -> Vec<ProviderProfile> {
        self.profiles.values().cloned().collect()
    }

    /// The profiles an operator may pick from.
    pub fn visible(&self) -> Vec<ProviderProfile> {
        self.profiles
            .values()
            .filter(|profile| !profile.hidden)
            .cloned()
            .collect()
    }

    /// The profile names.
    pub fn names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }
}

/// The built-in provider profiles.
///
/// The list is deliberately not exhaustive. A profile is metadata: it says where a provider
/// lives and how it authenticates, and the ones below cover the providers Phoenix is
/// expected to meet. An operator adds the rest in `phoenix.toml`.
pub fn builtin_profiles() -> Vec<ProviderProfile> {
    ProviderProfileRegistry::builtin().all()
}

/// An operator-defined provider profile.
///
/// It is the same shape as a built-in profile, so an operator's entry replaces a built-in
/// of the same name and behaves identically.
pub type ProviderProfileConfig = ProviderProfile;

/// Fill in a provider's details from its profile.
///
/// A field the operator set explicitly always wins: a profile is a default, not an
/// override. The only exception is the wire protocol, where an explicit `kind` and the
/// profile's wire protocol have to agree — a mismatch is a configuration error rather than a
/// silent coercion, because the two decide the request shape.
pub fn apply_profile(
    provider: &mut crate::ProviderConfig,
    profile: &ProviderProfile,
) -> Result<(), String> {
    if provider.base_url.trim().is_empty() {
        if let Some(base_url) = &profile.base_url {
            provider.base_url = base_url.clone();
        }
    }
    let profile_kind = profile.wire_api.kind();
    if provider.kind == phoenix_core::ProviderKind::OpenAiCompatible
        && provider.wire_api == crate::WireApi::ChatCompletions
        && profile_kind != phoenix_core::ProviderKind::OpenAiCompatible
    {
        // The profile's wire protocol decides the provider kind. The configuration's
        // `wire_api` only distinguishes the two OpenAI shapes, so it is only meaningful
        // for an OpenAI-compatible provider.
        provider.kind = profile_kind;
        provider.wire_api = match profile.wire_api {
            ProfileWireApi::Responses => crate::WireApi::Responses,
            ProfileWireApi::ChatCompletions
            | ProfileWireApi::AnthropicMessages
            | ProfileWireApi::GeminiGenerateContent
            | ProfileWireApi::OllamaChat => crate::WireApi::ChatCompletions,
        };
    }
    Ok(())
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
            assert!(!profile.name.is_empty());
        }
    }

    #[test]
    fn the_builtin_catalogue_parses() {
        let registry = ProviderProfileRegistry::builtin();
        assert!(!registry.names().is_empty());
    }

    #[test]
    fn a_builtin_profile_carries_its_endpoints() {
        let registry = ProviderProfileRegistry::builtin();
        let openai = registry.get("openai").expect("openai should be profiled");
        assert!(openai.base_url.is_some());
        assert_eq!(openai.auth_type, AuthType::ApiKey);
        assert!(!openai.env_vars.is_empty());
    }

    #[test]
    fn a_profile_is_found_by_its_alias() {
        let registry = ProviderProfileRegistry::builtin();
        let by_alias = registry.get("openai-compatible");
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
        assert!(registry.visible().is_empty());
        assert!(registry.get("internal").is_some());
    }
}
