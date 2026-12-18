use std::path::Path;

use ui_core::config::{ConfigError, UiConfig};

fn workspace_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn embedded_config_loads_with_expected_shape() -> Result<(), ConfigError> {
    let config = UiConfig::defaults()?;
    assert_eq!(config.window.title, "Phoenix");
    assert!(
        !config.navigation.entries.is_empty(),
        "navigation must not be empty"
    );
    assert!(config.api.request_timeout_ms > 0);
    Ok(())
}

#[test]
fn unknown_field_is_rejected_with_its_name() -> Result<(), ConfigError> {
    let mut value: toml::Value =
        toml::from_str(include_str!("../../../config/ui.toml")).map_err(|source| {
            ConfigError::Parse {
                path: "embedded".into(),
                source,
            }
        })?;
    let window = value
        .get_mut("window")
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| ConfigError::Validation {
            field: "window".into(),
            message: "missing table".into(),
        })?;
    window.insert("mystery".into(), toml::Value::Integer(1));
    let rendered = value.to_string();
    let error = UiConfig::from_toml(&rendered);
    assert!(matches!(error, Err(ConfigError::Parse { .. })));
    if let Err(ConfigError::Parse { source, .. }) = error {
        assert!(source.to_string().contains("mystery"));
    }
    Ok(())
}

#[test]
fn missing_file_reports_the_path() {
    let missing = workspace_root().join("does/not/exist.toml");
    let error = UiConfig::load(&missing);
    assert!(matches!(error, Err(ConfigError::Read { ref path, .. }) if path == &missing));
}

#[test]
fn zero_timeout_is_a_validation_error() -> Result<(), ConfigError> {
    let mut config = UiConfig::defaults()?;
    config.api.request_timeout_ms = 0;
    let error = config.validate();
    assert!(
        matches!(error, Err(ConfigError::Validation { ref field, .. }) if field == "api.request_timeout_ms")
    );
    Ok(())
}
