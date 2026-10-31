use std::any::TypeId;

#[test]
fn legacy_host_imports_are_the_same_sdk_contract_types() {
    assert_eq!(
        TypeId::of::<phoenix_plugins::PluginActivation>(),
        TypeId::of::<phoenix_plugin_sdk::PluginActivation>()
    );
    assert_eq!(
        TypeId::of::<phoenix_plugins::PluginContext>(),
        TypeId::of::<phoenix_plugin_sdk::PluginContext>()
    );
    assert_eq!(
        TypeId::of::<phoenix_plugins::PluginManifest>(),
        TypeId::of::<phoenix_plugin_sdk::PluginManifest>()
    );
    assert_eq!(
        TypeId::of::<phoenix_plugins::PhoenixToolContext>(),
        TypeId::of::<phoenix_plugin_sdk::PhoenixToolContext>()
    );
}

#[test]
fn sdk_has_no_concrete_host_database_or_network_dependencies() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("phoenix-plugin-sdk/Cargo.toml");
    let contents = std::fs::read_to_string(manifest).unwrap();
    let parsed: toml::Value = toml::from_str(&contents).unwrap();
    let dependencies = parsed["dependencies"].as_table().unwrap();
    let workspace_dependencies = dependencies
        .keys()
        .filter(|name| name.starts_with("phoenix-"))
        .collect::<Vec<_>>();
    assert_eq!(workspace_dependencies, ["phoenix-core"]);
    for forbidden in [
        "reqwest",
        "surrealdb",
        "rusqlite",
        "axum",
        "phoenix-plugins",
        "phoenix-cli",
    ] {
        assert!(!dependencies.contains_key(forbidden), "{forbidden}");
    }
}
