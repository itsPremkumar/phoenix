// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\doctor.rs
// original inline module name: tests

    use super::*;

    fn test_config(dir: &Path) -> Config {
        Config {
            providers: vec![phoenix_config::ProviderConfig {
                id: "local".into(),
                enabled: true,
                ..Default::default()
            }],
            models: vec![phoenix_config::ModelConfig {
                id: "test-model".into(),
                provider: "local".into(),
                model: "test-model".into(),
                ..Default::default()
            }],
            default_model: Some("test-model".into()),
            database: phoenix_config::DatabaseConfig {
                url: dir.join("phoenix.db").display().to_string(),
                ..Default::default()
            },
            server: phoenix_config::ServerConfig {
                bind: "127.0.0.1".into(),
                port: 8181,
                ..Default::default()
            },
            ..Config::default()
        }
