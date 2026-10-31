use phoenix_config::Config;
use phoenix_plugin_sdk::{PluginComposition, PluginPatch};

#[test]
fn absent_composition_preserves_existing_configuration() {
    let configuration: Config = toml::from_str("").unwrap();
    assert_eq!(
        configuration.plugin_composition,
        PluginComposition::default()
    );
}

#[test]
fn composition_profiles_are_loaded_as_typed_sdk_data() {
    let configuration: Config = toml::from_str(
        r#"
        [plugin_composition.profile]
        id = "coding"
        [[plugin_composition.profile.overrides]]
        operation = "disable"
        id = "phoenix.tools.filesystem"
    "#,
    )
    .unwrap();
    let profile = configuration.plugin_composition.profile.as_ref().unwrap();
    assert_eq!(profile.id, "coding");
    assert!(
        matches!(&profile.overrides[0], PluginPatch::Disable { id } if id == "phoenix.tools.filesystem")
    );
    assert!(!configuration
        .validate()
        .iter()
        .any(|error| error.path == "plugin_composition"));
}

#[test]
fn unsupported_composition_schema_is_reported_during_validation() {
    let configuration: Config = toml::from_str(
        r#"
        [plugin_composition.profile]
        schema_version = 99
        id = "coding"
    "#,
    )
    .unwrap();
    assert!(configuration.validate().iter().any(|error| {
        error.path == "plugin_composition" && error.message.contains("schema version")
    }));
}

#[test]
fn profile_patches_cannot_add_operator_grants() {
    let text = r#"
        [plugin_composition.profile]
        id = "coding"
        [[plugin_composition.profile.overrides]]
        operation = "enable"
        id = "phoenix.tools.filesystem"
        grants = ["filesystem.everything"]
    "#;
    assert!(toml::from_str::<Config>(text).is_err());
}
