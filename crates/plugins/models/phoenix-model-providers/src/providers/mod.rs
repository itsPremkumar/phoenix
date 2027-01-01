#[cfg(all(
    feature = "live-websocket",
    not(any(feature = "rustls-tls", feature = "native-tls"))
))]
compile_error!("feature `live-websocket` requires either `rustls-tls` or `native-tls`");

pub mod anthropic;
pub mod api_client;
pub mod azure_foundry;
pub mod databricks;
pub mod databricks_auth;
pub mod databricks_v2;
pub mod decision;
pub mod google;
pub use phoenix_provider_types::{
    base, cache_semantics, canonical, context_limit, conversation, documents, errors, formats,
    images, json, model, permission, phoenix_mode, request_log, retry, thinking, utils,
};
pub mod browser_live_transport;
pub mod declarative;
pub mod http_status;
pub mod live;
pub mod live_frame;
#[cfg(feature = "live-websocket")]
pub mod live_transport_websocket;
pub mod live_voice_provider;
pub mod llama_cpp_omni;
pub mod ollama;
pub mod openai;
pub mod openai_compatible;
pub mod openai_live;
#[cfg(feature = "live-websocket")]
pub mod openai_live_voice_provider;
pub mod openai_realtime;
pub mod openrouter;
pub mod openrouter_format;
pub mod typesafe;

pub use declarative::declarative_providers::*;

pub mod snowflake;

async fn fetch_supported_model_info_with_custom(
    provider_name: &str,
    custom_models: Option<&[base::ModelInfo]>,
    supported_models: impl std::future::Future<Output = Result<Vec<String>, errors::ProviderError>>,
) -> Result<Vec<base::ModelInfo>, errors::ProviderError> {
    let model_names = supported_models.await?;
    Ok(base::merge_configured_model_info(
        provider_name,
        &model_names,
        custom_models.unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{base, fetch_supported_model_info_with_custom};

    #[tokio::test]
    async fn fetched_model_names_keep_configured_metadata() {
        let configured_models = vec![base::ModelInfo {
            reasoning: true,
            ..base::ModelInfo::new("static-model").with_context_limit(4096)
        }];
        let model_names =
            async { Ok::<_, super::errors::ProviderError>(vec!["static-model".into()]) };

        let models = fetch_supported_model_info_with_custom(
            "test-provider",
            Some(&configured_models),
            model_names,
        )
        .await;

        assert!(matches!(
            models,
            Ok(models)
                if matches!(
                    models.as_slice(),
                    [model] if model.name == "static-model"
                        && model.context_limit == Some(4096)
                        && model.reasoning
                )
        ));
    }
}
