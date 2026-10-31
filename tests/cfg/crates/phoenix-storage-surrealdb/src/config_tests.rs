// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\config.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn default_phoenix_settings_resolve_to_a_separate_local_store() {
        let config =
            SurrealConfig::from_phoenix_database(&phoenix_config::DatabaseConfig::default())
                .expect("default settings resolve");

        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Local {
                path: PathBuf::from("phoenix.surrealdb")
            }
        );
        assert_eq!(config.namespace, "phoenix");
        assert_eq!(config.database, "phoenix");
    }

    #[test]
    fn phoenix_settings_reject_ambiguous_path_and_endpoint() {
        let mut database = phoenix_config::DatabaseConfig::default();
        database.surreal.path = Some("local.db".to_string());
        database.surreal.endpoint = Some("ws://127.0.0.1:8000".to_string());

        assert!(SurrealConfig::from_phoenix_database(&database).is_err());
    }
