use std::collections::HashMap;
use std::path::PathBuf;

use crate::config::opencrabs_home;

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct PricingConfig {
    #[serde(flatten)]
    models: HashMap<String, ModelRates>,
}

pub mod pricing {
    pub use super::{ModelRates, PricingConfig};
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct ModelRates {
    pub input: f64,
    pub output: f64,
}

impl PricingConfig {
    pub fn load() -> Option<Self> {
        let path = pricing_path();
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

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
