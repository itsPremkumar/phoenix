//! Deterministic provider registry.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::SpeechProvider;

/// One row describing what a registered provider can do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapability {
    pub id: String,
    pub tts: bool,
    pub stt: bool,
}

/// Kind of speech capability used to filter registry rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeechCapability {
    Tts,
    Stt,
}

/// Provider registry keyed by provider id.
///
/// Providers live in a `BTreeMap`, so lookups, iteration, and capability
/// listings are always ordered by id regardless of registration order.
#[derive(Default)]
pub struct SpeechRegistry {
    providers: BTreeMap<&'static str, Arc<dyn SpeechProvider>>,
}

impl std::fmt::Debug for SpeechRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechRegistry")
            .field("provider_ids", &self.providers.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl SpeechRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a provider under its own [`SpeechProvider::id`], returning the
    /// provider it replaced, if any.
    pub fn register(
        &mut self,
        provider: Arc<dyn SpeechProvider>,
    ) -> Option<Arc<dyn SpeechProvider>> {
        self.providers.insert(provider.id(), provider)
    }

    /// Looks a provider up by id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Arc<dyn SpeechProvider>> {
        self.providers.get(id).cloned()
    }

    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.providers.contains_key(id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// Returns every capability row, sorted by provider id.
    #[must_use]
    pub fn capabilities(&self) -> Vec<ProviderCapability> {
        self.providers
            .values()
            .map(|provider| ProviderCapability {
                id: provider.id().to_string(),
                tts: provider.supports_tts(),
                stt: provider.supports_stt(),
            })
            .collect()
    }

    /// Returns capability rows that support `capability`, sorted by id.
    #[must_use]
    pub fn capabilities_with(&self, capability: SpeechCapability) -> Vec<ProviderCapability> {
        self.capabilities()
            .into_iter()
            .filter(|row| match capability {
                SpeechCapability::Tts => row.tts,
                SpeechCapability::Stt => row.stt,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    use crate::{AudioClip, SpeechError, SttRequest, Transcript, TtsRequest};

    struct MockProvider {
        id: &'static str,
        tts: bool,
        stt: bool,
    }

    #[async_trait]
    impl SpeechProvider for MockProvider {
        fn id(&self) -> &'static str {
            self.id
        }

        fn supports_tts(&self) -> bool {
            self.tts
        }

        fn supports_stt(&self) -> bool {
            self.stt
        }

        async fn synthesize(&self, _request: TtsRequest) -> Result<AudioClip, SpeechError> {
            Err(SpeechError::Unsupported)
        }

        async fn transcribe(&self, _request: SttRequest) -> Result<Transcript, SpeechError> {
            Err(SpeechError::Unsupported)
        }
    }

    fn provider(id: &'static str, tts: bool, stt: bool) -> Arc<dyn SpeechProvider> {
        Arc::new(MockProvider { id, tts, stt })
    }

    #[test]
    fn empty_registry_has_no_capabilities() {
        let registry = SpeechRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert_eq!(registry.capabilities(), Vec::new());
        assert!(registry.get("missing").is_none());
    }

    #[test]
    fn register_and_lookup_by_id() {
        let mut registry = SpeechRegistry::new();
        assert!(registry.register(provider("alpha", true, false)).is_none());
        assert_eq!(registry.len(), 1);
        assert!(registry.contains("alpha"));
        assert_eq!(registry.get("alpha").unwrap().id(), "alpha");
        assert!(registry.get("beta").is_none());
    }

    #[test]
    fn register_replaces_same_id() {
        let mut registry = SpeechRegistry::new();
        registry.register(provider("alpha", true, false));
        let replaced = registry.register(provider("alpha", false, true)).unwrap();
        assert_eq!(replaced.id(), "alpha");
        assert_eq!(registry.len(), 1);
        let row = registry.capabilities().pop().unwrap();
        assert!(!row.tts);
        assert!(row.stt);
    }

    #[test]
    fn capabilities_are_sorted_by_id() {
        let mut registry = SpeechRegistry::new();
        registry.register(provider("zulu", true, false));
        registry.register(provider("alpha", true, true));
        registry.register(provider("mike", false, true));

        let rows = registry.capabilities();
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["alpha", "mike", "zulu"]);
        assert_eq!(
            rows,
            vec![
                ProviderCapability {
                    id: "alpha".into(),
                    tts: true,
                    stt: true,
                },
                ProviderCapability {
                    id: "mike".into(),
                    tts: false,
                    stt: true,
                },
                ProviderCapability {
                    id: "zulu".into(),
                    tts: true,
                    stt: false,
                },
            ]
        );
    }

    #[test]
    fn registration_order_does_not_change_capability_order() {
        let mut first = SpeechRegistry::new();
        first.register(provider("beta", true, false));
        first.register(provider("alpha", false, true));

        let mut second = SpeechRegistry::new();
        second.register(provider("alpha", false, true));
        second.register(provider("beta", true, false));

        assert_eq!(first.capabilities(), second.capabilities());
    }

    #[test]
    fn capabilities_with_filters_tts() {
        let mut registry = SpeechRegistry::new();
        registry.register(provider("speaker", true, false));
        registry.register(provider("listener", false, true));
        registry.register(provider("both", true, true));

        let ids: Vec<String> = registry
            .capabilities_with(SpeechCapability::Tts)
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids, ["both", "speaker"]);
    }

    #[test]
    fn capabilities_with_filters_stt() {
        let mut registry = SpeechRegistry::new();
        registry.register(provider("speaker", true, false));
        registry.register(provider("listener", false, true));
        registry.register(provider("both", true, true));

        let ids: Vec<String> = registry
            .capabilities_with(SpeechCapability::Stt)
            .into_iter()
            .map(|row| row.id)
            .collect();
        assert_eq!(ids, ["both", "listener"]);
    }
}
