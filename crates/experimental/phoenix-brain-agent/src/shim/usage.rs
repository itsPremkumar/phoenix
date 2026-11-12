//! Usage accounting — token pricing.
//!
//! `PricingConfig::load` reads `pricing.json` from the profile home: a map
//! of model-name-or-prefix to `{ "input": per_million, "output":
//! per_million }`. Rates are USD per million tokens. A missing file or
//! unknown model yields `None` / 0.0 — cost is best-effort decoration on
//! the usage ledger, never a hard failure.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::config::opencrabs_home;

/// Per-model token pricing.
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct PricingConfig {
    #[serde(flatten)]
    models: HashMap<String, ModelRates>,
}

/// The pricing surface as the provider crates reach it
/// (`crate::usage::pricing::PricingConfig`).
pub mod pricing {
    pub use super::{ModelRates, PricingConfig};
}

/// One model's USD-per-million-token rates.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct ModelRates {
    pub input: f64,
    pub output: f64,
}

impl PricingConfig {
    /// Load the profile's pricing table, if the file exists and parses.
    pub fn load() -> Option<Self> {
        let path = pricing_path();
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The USD cost of one turn under this table. Unknown models cost 0.0.
    pub fn calculate_cost(&self, model: &str, input_tokens: u32, output_tokens: u32) -> f64 {
        let rates = self
            .models
            .get(model)
            .or_else(|| {
                self.models
                    .iter()
                    .find(|(key, _)| model.starts_with(key.as_str()))
                    .map(|(_, rates)| rates)
            })
            .map(|rates| rates.clone())
            .unwrap_or(ModelRates { input: 0.0, output: 0.0 });
        (input_tokens as f64 * rates.input + output_tokens as f64 * rates.output) / 1_000_000.0
    }
}

fn pricing_path() -> PathBuf {
    opencrabs_home().join("pricing.json")
}
