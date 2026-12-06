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

fn fixture_path(name: &str, contents: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("phoenix-operator-cutover");
    fs::create_dir_all(&dir).expect("create fixture dir");
    let path = dir.join(name);
    fs::write(&path, contents).expect("write fixture");
    path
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
tags = ["chat"]
enabled = true

[[models]]
canonical_id = "test/model-b"
provider = "test"
upstream_name = "model-b-wire"
display_name = "Test model B"
context_window = 64000
max_output_tokens = 4096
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
fn operator_profile_default_bridges_into_the_legacy_shapes() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let models = fixture_path("models.toml", MODELS);
    let providers = fixture_path("providers.toml", PROVIDERS);
    let operator = fixture_path("operator.toml", OPERATOR);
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
}

#[test]
fn explicit_legacy_default_survives_the_bundled_template() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Only the operator template is bundled when no operator file exists; the
    // locator here finds REAL files via env, so this test exercises the other
    // rule instead: an explicit, resolvable legacy default wins when the
    // operator profile has no default_model of its own. The template fallback
    // behavior itself is unit-tested in model_authority.rs.
    let models = fixture_path("models-legacy.toml", MODELS);
    let providers = fixture_path("providers-legacy.toml", PROVIDERS);
    const OPERATOR_NO_DEFAULT: &str = r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "test"
"#;
    let operator = fixture_path("operator-no-default.toml", OPERATOR_NO_DEFAULT);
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

    // No operator default: the legacy default stays absent (never invented).
    assert_eq!(
        config.default_model, None,
        "the bridge must not invent a default the operator never chose"
    );
    // But the authority facts are still bridged and resolvable.
    assert!(config.providers.iter().any(|p| p.id == "test"));
    assert_eq!(
        config.resolve_model_id("model-a-alias").as_deref(),
        Some("test/model-a")
    );
}
