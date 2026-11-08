//! Provider-independent model layer: normalized request/response types, provider adapters, a
//! circuit breaker, a capability registry, and a resilient router. The former
//! `phoenix-model-catalog` (live catalog, transport pinning, Prime Inference) and
//! `phoenix-providers` (the provider adapter suite) crates now live here as
//! [`model_catalog`] and [`providers`] (see `docs/CRATE_CONSOLIDATION_PLAN.md`,
//! Tier 2 #9); the old crate names remain as compatibility shims.
#![allow(unused_imports, unused_variables, dead_code)]

pub mod adapters;
pub mod auxiliary;
pub mod capabilities;
pub mod capture;
pub mod catalog_plugin;
pub mod circuit;
pub mod credentials;
pub mod diagnostics;
pub mod embeddings;
pub mod gauges;
pub mod images;
pub mod memo;
pub mod metadata;
pub mod mixture;
pub mod model_catalog;
pub mod provider;
pub mod providers;
pub mod registry;
pub mod retry;
pub mod router;
pub mod schema;
pub mod selection;
pub mod smart_routing;
pub mod structured;
pub mod types;
mod usage_plugin;

pub use adapters::{AdapterConfig, ProviderAdapter};
pub use auxiliary::{AuxiliaryConfig, AuxiliaryRoute, AuxiliaryRouter};
pub use capabilities::{
    enforce as enforce_capabilities, inspect as inspect_capabilities, CapabilityIssue,
    CapabilityIssueKind, CapabilityNeed, CapabilityReport,
};
pub use capture::{
    build_capture, build_event, coverage_report, CaptureEvent, CaptureSink, CoverageEntry,
    CoverageStatus, CoverageSummary, FileCaptureSink, MemoryCaptureSink, NoopCaptureSink,
    TeeCaptureSink,
};
pub use catalog_plugin::ModelCatalogPlugin;
pub use circuit::CircuitBreaker;
pub use credentials::{Credential, CredentialPool};
pub use diagnostics::PublicDiagnostic;
pub use embeddings::{
    build_embedder, Embedder, EmbedderConfig, GeminiEmbedder, OllamaEmbedder,
    OpenAiCompatibleEmbedder,
};
pub use images::{GeneratedImage, ImageRequest, ImageResponse, ImageSource};
pub use metadata::{estimate_chars, estimate_tokens, Lookup, ModelMetadata};
pub use mixture::{Mixture, MixtureEngine, Perspective};
pub use phoenix_config::{
    AuthType, ProfileWireApi, ProviderProfile, ProviderProfileRegistry, BUILTIN_PROFILES,
};
pub use provider::{ChatProvider, UsageRecord, UsageSink};
pub use registry::{adapter_configs, ModelRegistry};
pub use retry::RetryPolicy;
pub use router::{ModelRouter, ProviderModelDiscovery, RouterAttempt, RouterTrace};
pub use schema::{normalize as normalize_tool_schema, NormalizationReport};
pub use selection::{ModelPreferences, ModelSelectionPolicy, SelectionError, UserModelPreference};
pub use smart_routing::{
    score as score_complexity, ComplexityScore, ComplexityTier, Dimension, DimensionScore,
    RequestShape, TierSelection,
};
pub use structured::{
    extract_json_text, json_schema_format, parse_structured, parse_structured_response,
    with_json_schema,
};
pub use types::{
    ChatChunk, ChatRequest, ChatResponse, ChatStream, ReasoningEffort, ResponseFormat, ToolChoice,
    UpstreamModel,
};
pub use usage_plugin::{usage_response_json, UsagePlugin};

/// Build a [`ModelRouter`] from configuration, wiring an optional usage sink and metrics.
pub fn build_router(
    config: &phoenix_config::Config,
    usage_sink: Option<std::sync::Arc<dyn UsageSink>>,
    metrics: Option<std::sync::Arc<phoenix_observability::Metrics>>,
) -> Result<ModelRouter, phoenix_core::PhoenixError> {
    ModelRouter::build(config, usage_sink, metrics)
}
