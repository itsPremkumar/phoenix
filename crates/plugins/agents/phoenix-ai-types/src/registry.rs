use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use crate::event_stream::AssistantMessageEventStream;
use crate::types::{Context, Model, SimpleStreamOptions, StreamOptions};

pub trait Provider: Send + Sync {
    fn api(&self) -> &str;

    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&StreamOptions>,
    ) -> AssistantMessageEventStream;

    fn stream_simple(
        &self,
        model: &Model,
        context: &Context,
        options: Option<&SimpleStreamOptions>,
    ) -> AssistantMessageEventStream;
}

struct RegisteredProvider {
    provider: Arc<dyn Provider>,
    source_id: Option<String>,
}

fn registry() -> &'static RwLock<HashMap<String, RegisteredProvider>> {
    static REGISTRY: OnceLock<RwLock<HashMap<String, RegisteredProvider>>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn register_api_provider(provider: Arc<dyn Provider>, source_id: Option<&str>) {
    let mut registry = registry().write().unwrap();
    registry.insert(
        provider.api().to_string(),
        RegisteredProvider {
            provider,
            source_id: source_id.map(std::string::ToString::to_string),
        },
    );
}

#[must_use]
pub fn get_api_provider(api: &str) -> Option<Arc<dyn Provider>> {
    registry()
        .read()
        .unwrap()
        .get(api)
        .map(|entry| entry.provider.clone())
}

#[must_use]
pub fn get_api_providers() -> Vec<Arc<dyn Provider>> {
    registry()
        .read()
        .unwrap()
        .values()
        .map(|entry| entry.provider.clone())
        .collect()
}

pub fn unregister_api_providers(source_id: &str) {
    let mut registry = registry().write().unwrap();
    registry.retain(|_, entry| entry.source_id.as_deref() != Some(source_id));
}

pub fn clear_api_providers() {
    registry().write().unwrap().clear();
}
