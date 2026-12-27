use phoenix_config::Config;

#[test]
fn production_reference_profile_requires_identity_and_preserves_local_tool_boundaries() {
    let source = include_str!("../../../deploy/phoenix.production.toml");
    let config: Config = toml::from_str(source)
        .expect("the distributed profile must be valid Phoenix TOML");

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
    assert!(config.providers.is_empty());
    assert!(config.models.is_empty());
    assert!(config.default_model.is_none());
    assert!(!config.llm.enabled);
    assert!(config.server.api_token.is_none());
}
