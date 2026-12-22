//! S4 cutover acceptance (docs/ARCHITECTURE.md §9): with the typed model
//! authority present, `Config::load` resolves the default model from the
//! operator profile, bridges the authority's provider/model facts into the
//! legacy runtime shapes, and never clobbers an explicit legacy default.
//!
//! The locator's env overrides are authoritative, which makes the fixture
//! hermetic. The workspace test gate runs `--test-threads=1`, so the
//! process-wide env mutations below are safe.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn fixture_path(name: &str, contents: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("phoenix-operator-cutover");
    fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    fs::write(&path, contents)?;
    Ok(path)
}

const MODELS: &str = r#"
schema_version = 1

[[models]]
canonical_id = "test/model-a"
provider = "test"
upstream_name = "model-a-wire"
display_name = "Test model A"
context_window = 128000
max_output_tokens = 8192
cost_per_million = { input = 0.0, output = 0.0 }
tags = ["chat"]
enabled = true

[[models]]
canonical_id = "test/model-b"
provider = "test"
upstream_name = "model-b-wire"
display_name = "Test model B"
context_window = 64000
max_output_tokens = 4096
cost_per_million = { input = 0.0, output = 0.0 }
tags = ["chat"]
enabled = true

[aliases]
model-a-alias = "test/model-a"
"#;

const PROVIDERS: &str = r#"
schema_version = 1

[[providers]]
id = "test"
display_name = "Test provider"
wire_protocol = "openai_compatible"
base_url = "https://test.example/v1"
api_key_env = "TEST_API_KEY"
auth_type = "api_key"
enabled = true
"#;

const OPERATOR: &str = r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "test"

[profiles.default]
default_model = "model-a-alias"
"#;

fn set_env(name: &str, value: &str) {
    // Edition 2021: env mutation is safe; the workspace test gate runs
    // single-threaded so the process-wide mutations cannot race.
    std::env::set_var(name, value);
}

#[test]
fn operator_profile_default_bridges_into_the_legacy_shapes(
) -> Result<(), Box<dyn std::error::Error>> {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let models = fixture_path("models.toml", MODELS)?;
    let providers = fixture_path("providers.toml", PROVIDERS)?;
    let operator = fixture_path("operator.toml", OPERATOR)?;
    set_env("PHOENIX_MODELS_CONFIG_FILE", models.to_str().unwrap());
    set_env("PHOENIX_PROVIDERS_CONFIG_FILE", providers.to_str().unwrap());
    set_env("PHOENIX_OPERATOR_CONFIG_FILE", operator.to_str().unwrap());

    let config = phoenix_config::Config::load_with_options(phoenix_config::ConfigLoadOptions {
        ignore_user_config: true,
        strict: false,
        profile: None,
        overrides: Vec::new(),
    })
    .expect("load with the authority present");

    // The operator alias resolves to the canonical id and becomes the default.
    assert_eq!(
        config.default_model.as_deref(),
        Some("test/model-a"),
        "the operator profile default must win and resolve to the canonical id"
    );

    // The authority's provider was bridged for construction.
    let provider = config
        .providers
        .iter()
        .find(|p| p.id == "test")
        .expect("the authority provider must be bridged");
    assert_eq!(provider.base_url, "https://test.example/v1");
    assert!(provider.enabled);

    // The authority's model was bridged so resolve/validate can see it.
    assert!(
        config
            .models
            .iter()
            .any(|m| m.id == "test/model-a" && m.provider == "test"),
        "the authority model must be bridged"
    );

    // A provider the operator made reachable exposes its whole authority
    // catalog, not only the model the default points at. `/api/models` and
    // the model router both read this table, so bridging one pointer leaves
    // the composer's model menu with a single row while the provider serves
    // hundreds.
    assert!(
        config.models.iter().any(|m| m.id == "test/model-b"),
        "an unreferenced model of a configured provider must be bridged"
    );

    // `/api/models/providers` reads this catalog; a configured provider that
    // is absent here is invisible to the settings page.
    let provider_catalog = config.model_catalog().expect("provider catalog");
    let test_entry = provider_catalog
        .iter()
        .find(|entry| entry.id == "test")
        .expect("the configured provider must appear in the provider catalog");
    assert_eq!(test_entry.key_env.as_deref(), Some("TEST_API_KEY"));
    assert_eq!(
        test_entry.base_url.as_deref(),
        Some("https://test.example/v1")
    );
    assert_eq!(
        config.resolve_model_id("model-a-alias").as_deref(),
        Some("test/model-a")
    );
    config
        .validate_model_id("test/model-a")
        .expect("the bridged model validates");
    Ok(())
}

#[test]
fn an_invalid_operator_authority_leaves_the_legacy_shapes_untouched(
) -> Result<(), Box<dyn std::error::Error>> {
    const OPERATOR_NO_DEFAULT: &str = r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "test"
"#;
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // The operator schema requires the active profile to exist and to declare
    // a default_model (phoenix-model-config validate.rs), so "a valid operator
    // profile with no default" is unreachable. What remains is the documented
    // last-good rule: an authority that cannot be loaded is ignored and the
    // legacy shapes stay exactly as they were - no invented default and no
    // half-bridged provider.
    let models = fixture_path("models-legacy.toml", MODELS)?;
    let providers = fixture_path("providers-legacy.toml", PROVIDERS)?;
    let operator = fixture_path("operator-no-default.toml", OPERATOR_NO_DEFAULT)?;
    set_env("PHOENIX_MODELS_CONFIG_FILE", models.to_str().unwrap());
    set_env("PHOENIX_PROVIDERS_CONFIG_FILE", providers.to_str().unwrap());
    set_env("PHOENIX_OPERATOR_CONFIG_FILE", operator.to_str().unwrap());

    let config = phoenix_config::Config::load_with_options(phoenix_config::ConfigLoadOptions {
        ignore_user_config: true,
        strict: false,
        profile: None,
        overrides: Vec::new(),
    })
    .expect("load");

    assert_eq!(
        config.default_model, None,
        "the bridge must not invent a default the operator never chose"
    );
    assert!(
        !config.providers.iter().any(|p| p.id == "test"),
        "an unloadable authority must not be half-bridged into the legacy shapes"
    );
    Ok(())
}
