#![forbid(unsafe_code)]
//! Pure typed model-configuration contracts for Phoenix.
//!
//! This crate owns no IO, no embedding, and no environment access. It provides:
//!
//! - [`schema`]: typed, `deny_unknown_fields` structs shared by the TOML
//!   authority and the generated JSON cache.
//! - [`validate`]: pure semantic gates for foreign keys, aliases, env names,
//!   URLs, caps, secrets, and exact-id pricing.
//! - [`resolve`]: immutable alias/provider/model indices built from validated
//!   configs, ready to be wrapped in an `Arc` and atomically swapped.
//! - [`rules_generated`]: rule data generated from the invariant spec, never
//!   hand-edited.
//!
//! Model and provider counts are runtime facts: read them from the loaded
//! config or `ResolvedCatalog::len()`. The generator no longer emits compiled
//! count constants into Rust; the JS parity tooling keeps its own copies in
//! `scripts/lib/model-rules.generated.mjs`.
//!
//! The IO/lifecycle layer lives in `phoenix-config::model_config`.

pub mod resolve;
pub mod rules_generated;
pub mod schema;
pub mod validate;

pub use resolve::{ResolveError, ResolvedCatalog};
pub use schema::{
    AuthType, Budget, Cap, Capabilities, CapabilityLevel, CostPerMillion, Defaults, ModelEntry,
    ModelsConfig, OperatorConfig, PriceTier, Profile, ProviderEntry, ProvidersConfig, WireProtocol,
};
pub use validate::{
    validate_all, validate_models, validate_operator, validate_providers, ConfigIssue,
};

// `RuleCode` is emitted by `scripts/generate-model-rules.mjs` without a
// `Debug` derive, and the generated file is never hand-edited. The impl lives
// here until the generator emits one.
impl std::fmt::Debug for rules_generated::RuleCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleCode")
            .field("code", &self.code)
            .field("invariant", &self.invariant)
            .field("engines", &self.engines)
            .field("severity", &self.severity)
            .field("message", &self.message)
            .finish()
    }
}
