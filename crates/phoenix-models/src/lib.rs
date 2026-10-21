//! Provider-independent model layer: normalized request/response types, provider adapters, a
//! circuit breaker, a capability registry, and a resilient router.

pub mod adapters;
pub mod auxiliary;
pub mod capture;
pub mod circuit;
pub mod credentials;
pub mod embeddings;
pub mod images;
pub mod metadata;
pub mod mixture;
pub mod provider;
pub mod registry;
pub mod router;
pub mod selection;
pub mod smart_routing;
pub mod types;

pub use adapters::{AdapterConfig, ProviderAdapter};
pub use capture::{
    build_capture, build_event, coverage_report, CaptureEvent, CaptureSink, CoverageEntry,
    CoverageStatus, CoverageSummary, FileCaptureSink, MemoryCaptureSink, NoopCaptureSink,
    TeeCaptureSink,
};
pub use auxiliary::{AuxiliaryConfig, AuxiliaryRoute, AuxiliaryRouter};
pub use circuit::CircuitBreaker;
pub use credentials::{Credential, CredentialPool};
pub use images::{GeneratedImage, ImageRequest, ImageResponse, ImageSource};
pub use embeddings::{
    build_embedder, Embedder, EmbedderConfig, GeminiEmbedder, OllamaEmbedder,
    OpenAiCompatibleEmbedder,
};
pub use metadata::{estimate_chars, estimate_tokens, Lookup, ModelMetadata};
pub use mixture::{Mixture, MixtureEngine, Perspective};
pub use phoenix_config::{
    AuthType, ProfileWireApi, ProviderProfile, ProviderProfileRegistry, BUILTIN_PROFILES,
};
pub use provider::{ChatProvider, UsageRecord, UsageSink};
pub use registry::{adapter_configs, ModelRegistry};
pub use router::ModelRouter;
pub use selection::{ModelPreferences, ModelSelectionPolicy, SelectionError, UserModelPreference};
pub use smart_routing::{
    score as score_complexity, ComplexityScore, ComplexityTier, Dimension, DimensionScore,
    RequestShape, TierSelection,
};
pub use types::{
    ChatChunk, ChatRequest, ChatResponse, ChatStream, ReasoningEffort, ResponseFormat, ToolChoice,
    UpstreamModel,
};

/// Build a [`ModelRouter`] from configuration, wiring an optional usage sink and metrics.
pub fn build_router(
    config: &phoenix_config::Config,
    usage_sink: Option<std::sync::Arc<dyn UsageSink>>,
    metrics: Option<std::sync::Arc<phoenix_observability::Metrics>>,
) -> Result<ModelRouter, phoenix_core::PhoenixError> {
    ModelRouter::build(config, usage_sink, metrics)
}
