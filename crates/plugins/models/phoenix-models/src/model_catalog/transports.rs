use std::collections::HashSet;
use std::sync::LazyLock;

use crate::model_catalog::Model;

#[must_use]
pub fn compiled_models() -> &'static [Model] {
    static COMPILED: LazyLock<Vec<Model>> = LazyLock::new(|| {
        let mut models: Vec<Model> = phoenix_agent_ai::models_generated::get_providers()
            .into_iter()
            .flat_map(phoenix_agent_ai::models_generated::get_models)
            .cloned()
            .collect();
        models.shrink_to_fit();
        models
    });
    &COMPILED
}

#[must_use]
pub fn compiled_transport_tuples() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut tuples: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
    let mut seen: HashSet<(&str, &str, &str)> = HashSet::new();
    for model in compiled_models() {
        if model.provider == "phoenix-inference" {
            continue;
        }
        if seen.insert((
            model.provider.as_str(),
            model.api.as_str(),
            model.base_url.as_str(),
        )) {
            tuples.push((
                model.provider.as_str(),
                model.api.as_str(),
                model.base_url.as_str(),
            ));
        }
    }
    tuples
}

#[must_use]
pub fn phoenix_inference_offline_entries() -> Vec<Model> {
    compiled_models()
        .iter()
        .filter(|model| {
            model.provider == "phoenix-inference"
                && !crate::model_catalog::phoenix_inference::is_private_phoenix_inference_model_id(
                    &model.id,
                )
        })
        .cloned()
        .collect()
}
