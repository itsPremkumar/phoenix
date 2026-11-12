//! TUI onboarding shim — first-run provisioning state and voice chains.

pub mod state;
pub mod voice_chain;

/// One selectable onboarding provider: its normalized id (`""` marks the
/// reserved custom slot the TUI fills dynamically at index 9+).
#[derive(Debug, Clone, Copy)]
pub struct ProviderEntry {
    pub id: &'static str,
    pub name: &'static str,
}

/// The fixed onboarding provider table, in TUI order. Custom providers map
/// to index 9 and beyond, built dynamically from config.
pub const PROVIDERS: [ProviderEntry; 9] = [
    ProviderEntry { id: "", name: "Custom" },
    ProviderEntry { id: "openai", name: "OpenAI" },
    ProviderEntry { id: "anthropic", name: "Anthropic" },
    ProviderEntry { id: "google", name: "Google" },
    ProviderEntry { id: "groq", name: "Groq" },
    ProviderEntry { id: "mistral", name: "Mistral" },
    ProviderEntry { id: "deepseek", name: "DeepSeek" },
    ProviderEntry { id: "xai", name: "xAI" },
    ProviderEntry { id: "openrouter", name: "OpenRouter" },
];
