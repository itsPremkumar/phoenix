use std::sync::{Arc, OnceLock};

pub use phoenix_ai_types::registry::{
    clear_api_providers, get_api_provider, get_api_providers, register_api_provider,
    unregister_api_providers, Provider,
};

pub fn register_builtin_api_providers() {
    let builtins: Vec<Arc<dyn Provider>> = vec![
        Arc::new(crate::providers::anthropic::AnthropicMessagesProvider),
        Arc::new(crate::providers::openai_completions::OpenAICompletionsProvider),
        Arc::new(crate::providers::openai_responses::OpenAIResponsesProvider),
        Arc::new(crate::providers::azure_openai_responses::AzureOpenAIResponsesProvider),
        Arc::new(crate::providers::google::GoogleGenerativeAiProvider),
        Arc::new(crate::providers::google_vertex::GoogleVertexProvider),
        Arc::new(crate::providers::mistral::MistralConversationsProvider),
        Arc::new(crate::providers::bedrock::BedrockConverseStreamProvider),
        Arc::new(crate::providers::openai_codex_responses::OpenAICodexResponsesProvider),
    ];
    for provider in builtins {
        register_api_provider(provider, None);
    }
}

pub fn reset_api_providers() {
    clear_api_providers();
    register_builtin_api_providers();
}

pub fn ensure_builtins() {
    static ENSURED: OnceLock<()> = OnceLock::new();
    ENSURED.get_or_init(register_builtin_api_providers);
}

pub struct ProviderRegistry;

impl ProviderRegistry {
    pub fn register(&self, provider: Arc<dyn Provider>, source_id: Option<&str>) {
        register_api_provider(provider, source_id);
    }

    #[must_use]
    pub fn get(&self, api: &str) -> Option<Arc<dyn Provider>> {
        get_api_provider(api)
    }

    #[must_use]
    pub fn all(&self) -> Vec<Arc<dyn Provider>> {
        get_api_providers()
    }

    pub fn unregister(&self, source_id: &str) {
        unregister_api_providers(source_id);
    }

    pub fn clear(&self) {
        clear_api_providers();
    }

    pub fn reset(&self) {
        reset_api_providers();
    }
}
