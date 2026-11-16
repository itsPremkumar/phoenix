pub mod state;
pub mod voice_chain;

#[derive(Debug, Clone, Copy)]
pub struct ProviderEntry {
    pub id: &'static str,
    pub name: &'static str,
}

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
