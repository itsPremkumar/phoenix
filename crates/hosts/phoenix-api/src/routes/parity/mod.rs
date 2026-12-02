pub use phoenix_api_shared_helpers::parity_helpers::*;
use phoenix_api_kernel::AppState;

pub use phoenix_api_parity_rest::agents_ext;
pub use phoenix_api_parity_ext::apex_tail;
pub use phoenix_api_parity_ext::arena_ext;
pub use phoenix_api_parity_ext::autonomy;
pub use phoenix_api_parity_rest::channels_ext;
pub use phoenix_api_parity_rest::company_ops;
pub use phoenix_api_parity_completion::completion;
pub use phoenix_api_parity_completion::completion_engine;
pub use phoenix_api_parity_ext::evolution_ext;
pub use phoenix_api_parity_rest::free_router;
pub use phoenix_api_parity_ext::gateway_aliases;
pub use phoenix_api_parity_ext::goals_ext;
pub use phoenix_api_parity_rest::harness;
pub use phoenix_api_parity_ext::integrations;
pub use phoenix_api_parity_rest::intelligence;
pub use phoenix_api_parity_ext::mcp_ext;
pub use phoenix_api_parity_ext::missions_ext;
pub use phoenix_api_parity_ext::mods_ext;
pub use phoenix_api_parity_rest::office;
pub use phoenix_api_parity_rest::ops_tail;
pub use phoenix_api_parity_peer::peer_delivery;
pub use phoenix_api_parity_peer_ext::peer_discovery;
pub use phoenix_api_parity_peer::peer_github;
pub use phoenix_api_parity_peer::peer_invite;
pub use phoenix_api_parity_peer_ext::peer_network;
pub use phoenix_api_parity_peer::peer_pairing_throttle;
pub use phoenix_api_parity_rest::projects;
pub use phoenix_api_parity_rest::scheduled;
pub use phoenix_api_parity_rest::surfaces;
pub mod tail;
pub use phoenix_api_parity_ext::workflows_ext;

use axum::Router;

pub fn router() -> Router<AppState> {
    use std::time::Instant;

    let mut router = Router::new();
    macro_rules! merge_route_group {
        ($name:literal, $route_builder:expr) => {{
            let started = Instant::now();
            let routes = $route_builder;
            let build_ms = started.elapsed().as_millis() as u64;
            let started = Instant::now();
            router = router.merge(routes);
            tracing::info!(
                route_group = $name,
                build_ms,
                merge_ms = started.elapsed().as_millis() as u64,
                "assembled parity API route group"
            );
        }};
    }

    merge_route_group!("agents", agents_ext::router());
    merge_route_group!("arena", arena_ext::router());
    merge_route_group!("apex", apex_tail::router());
    merge_route_group!("autonomy", autonomy::router());
    merge_route_group!("channels", channels_ext::router());
    merge_route_group!("company", company_ops::router());
    merge_route_group!("completion", completion::router());
    merge_route_group!("evolution", evolution_ext::router());
    merge_route_group!("free", free_router::router());
    merge_route_group!("gateway", gateway_aliases::router());
    merge_route_group!("goals", goals_ext::router());
    merge_route_group!("harness", harness::router());
    merge_route_group!("integrations", integrations::router());
    merge_route_group!("intelligence", intelligence::router());
    merge_route_group!("mcp", mcp_ext::router());
    merge_route_group!("missions", missions_ext::router());
    merge_route_group!("mods", mods_ext::router());
    merge_route_group!("office", office::router());
    merge_route_group!("ops", ops_tail::router());
    merge_route_group!("peer", peer_network::router());
    merge_route_group!("projects", projects::router());
    merge_route_group!("scheduled", scheduled::router());
    merge_route_group!("surfaces", surfaces::router());
    merge_route_group!("workflows", workflows_ext::router());
    merge_route_group!("tail", tail::router());
    router
}



