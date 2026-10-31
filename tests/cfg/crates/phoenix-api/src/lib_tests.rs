// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\lib.rs
// original inline module name: plugin_api_route_tests

    use super::{Extras, PluginApiRoutes};
    use axum::Router;

    #[test]
    fn route_owner_ids_use_the_shared_plugin_identity_contract() {
        for id in [
            "phoenix.example",
            "phoenix.tools.v2",
            "phoenix.agent-worker",
            "Phoenix.Example",
            "phoenix..example",
            "phoenix/unsafe",
        ] {
            assert_eq!(
                PluginApiRoutes::new(id, "/api/plugins/example/v1", Router::new()).is_ok(),
                phoenix_plugins::is_valid_plugin_id(id),
                "route API and plugin host disagree about {id:?}"
            );
        }
