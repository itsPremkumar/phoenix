#![no_main]

use libfuzzer_sys::fuzz_target;
use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, ProvidersConfig};

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = toml::from_str::<ModelsConfig>(text);
        let _ = toml::from_str::<ProvidersConfig>(text);
        let _ = toml::from_str::<OperatorConfig>(text);
    }
});
