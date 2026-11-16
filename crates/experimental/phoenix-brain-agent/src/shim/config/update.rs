use super::registry_client::Provider;
use anyhow::{Context, Result};
use std::time::{Duration, SystemTime};
use tokio::time;
use tracing::{debug, info, warn};

use super::provider_registry::ProviderRegistry;
use super::{Config, ProviderConfig};

pub struct ProviderUpdater {
    provider_registry: ProviderRegistry,
    last_update: Option<SystemTime>,
}

impl ProviderUpdater {
    pub fn new(provider_registry: ProviderRegistry) -> Self {
        Self {
            provider_registry,
            last_update: None,
        }
    }

    pub fn should_update(&self, config: &Config) -> bool {
        if !config.provider_registry.enabled || !config.provider_registry.auto_update {
            return false;
        }

        let interval = Duration::from_secs(config.provider_registry.update_interval_seconds);

        match self.last_update {
            None => true,
            Some(last) => {
                let elapsed = SystemTime::now()
                    .duration_since(last)
                    .unwrap_or(Duration::ZERO);
                elapsed >= interval
            }
        }
    }

    pub async fn update(&mut self, config: &mut Config) -> Result<UpdateResult> {
        info!("Starting provider update from provider registry registry");

        match self.provider_registry.health_check().await {
            Ok(healthy) if healthy => {
                debug!("provider registry health check passed");
            }
            Ok(_) => {
                warn!("provider registry server is unhealthy, skipping update");
                return Ok(UpdateResult {
                    success: false,
                    providers_updated: 0,
                    error: Some("provider registry server is unhealthy".to_string()),
                });
            }
            Err(e) => {
                warn!("Failed to connect to provider registry server: {}", e);
                return Ok(UpdateResult {
                    success: false,
                    providers_updated: 0,
                    error: Some(format!("Connection failed: {}", e)),
                });
            }
        }

        let providers = self
            .provider_registry
            .fetch_providers()
            .await
            .context("Failed to fetch providers from provider registry")?;

        info!(
            "Fetched {} providers from provider registry",
            providers.len()
        );

        let mut updated_count = 0;
        for provider in providers {
            if self.update_provider_config(config, &provider) {
                updated_count += 1;
            }
        }

        self.last_update = Some(SystemTime::now());

        info!(
            "Provider update completed: {} providers updated",
            updated_count
        );

        Ok(UpdateResult {
            success: true,
            providers_updated: updated_count,
            error: None,
        })
    }

    fn update_provider_config(&self, config: &mut Config, provider: &Provider) -> bool {
        debug!("Updating provider config for: {}", provider.id);

        if provider.id == "custom" {
            return self.update_custom_provider_config(config, provider);
        }

        let provider_config = match provider.id.as_str() {
            "anthropic" => &mut config.providers.anthropic,
            "openai" => &mut config.providers.openai,
            "openrouter" => &mut config.providers.openrouter,
            "minimax" => &mut config.providers.minimax,
            "gemini" | "google" => &mut config.providers.gemini,
            "bedrock" | "aws-bedrock" => &mut config.providers.bedrock,
            "vertex" | "vertexai" => &mut config.providers.vertex,
            _ => {
                debug!("Unknown provider: {}, skipping", provider.id);
                return false;
            }
        };

        Self::apply_provider_update(provider_config, provider)
    }

    fn update_custom_provider_config(&self, config: &mut Config, provider: &Provider) -> bool {
        let customs = config
            .providers
            .custom
            .get_or_insert_with(std::collections::BTreeMap::new);
        let entry = customs
            .entry("default".to_string())
            .or_insert_with(|| ProviderConfig {
                enabled: true,
                api_key: None,
                base_url: None,
                default_model: None,
                models: vec![],
                vision_model: None,
                ..Default::default()
            });
        let mut provider_opt = Some(entry.clone());
        let updated = Self::apply_provider_update(&mut provider_opt, provider);
        if let Some(cfg) = provider_opt {
            *entry = cfg;
        }
        updated
    }

    fn apply_provider_update(
        provider_config: &mut Option<ProviderConfig>,
        provider: &Provider,
    ) -> bool {
        let mut updated = false;
        let new_config = provider_config.get_or_insert_with(|| {
            updated = true;
            ProviderConfig {
                enabled: true,
                api_key: None,
                base_url: None,
                default_model: None,
                models: vec![],
                vision_model: None,
                ..Default::default()
            }
        });

        if let Some(api_endpoint) = &provider.api_endpoint
            && new_config.base_url.as_ref() != Some(api_endpoint)
        {
            new_config.base_url = Some(api_endpoint.clone());
            updated = true;
        }

        if new_config.default_model.is_none() && !provider.models.is_empty() {
            new_config.default_model = Some(provider.models[0].id.clone());
            updated = true;
        }

        updated
    }

    pub async fn start_auto_update_loop(mut self, mut config: Config) {
        info!("Starting provider auto-update loop");

        loop {
            if self.should_update(&config) {
                match self.update(&mut config).await {
                    Ok(result) => {
                        if result.success {
                            info!(
                                "Auto-update successful: {} providers updated",
                                result.providers_updated
                            );
                        } else {
                            warn!("Auto-update failed: {:?}", result.error);
                        }
                    }
                    Err(e) => {
                        warn!("Auto-update error: {}", e);
                    }
                }
            }

            time::sleep(Duration::from_secs(60)).await;
        }
    }

    pub async fn update_once(config: &mut Config) -> Result<UpdateResult> {
        let provider_registry = ProviderRegistry::new(config.provider_registry.clone())?;
        let mut updater = Self::new(provider_registry);
        updater.update(config).await
    }
}

#[derive(Debug, Clone)]
pub struct UpdateResult {
    pub success: bool,
    pub providers_updated: usize,
    pub error: Option<String>,
}

impl UpdateResult {
    pub fn success(providers_updated: usize) -> Self {
        Self {
            success: true,
            providers_updated,
            error: None,
        }
    }

    pub fn failure(error: String) -> Self {
        Self {
            success: false,
            providers_updated: 0,
            error: Some(error),
        }
    }
}
