//! The distributed local profile must deserialize against the actual configuration contract.

use phoenix_config::Config;

#[test]
fn production_reference_profile_requires_identity_and_preserves_local_tool_boundaries() {
    let source = include_str!("../../../config/phoenix.production.toml");
    assert!(source.contains("api_key = \"env:PHOENIX_API_KEY\""));
    // Exercise the real configuration shape with a synthetic credential. Do not
    // consult or overwrite the operator's environment or contact a provider.
    let fixture = source.replace("env:PHOENIX_API_KEY", "fixture-only-no-real-provider");
    let config: Config =
        toml::from_str(&fixture).expect("the distributed profile must be valid Phoenix TOML");

    assert!(config.auth.enabled);
    assert!(!config.auth.allow_registration);
    assert_eq!(config.server.bind, "127.0.0.1");
    assert!(config.security.read_only);
    assert!(!config.security.allow_shell);
    assert!(config.tools.shell_allowlist.is_empty());
    assert_eq!(
        config.database.surreal.path.as_deref(),
        Some("state/phoenix.surrealdb")
    );
    assert_eq!(config.providers.len(), 1);
    assert_eq!(config.models.len(), 1);
    assert_eq!(config.default_model.as_deref(), Some("default-chat"));
    assert!(config.server.api_token.is_none());
}
