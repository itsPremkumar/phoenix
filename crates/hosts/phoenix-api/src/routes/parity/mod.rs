pub use phoenix_api_shared_helpers::parity_helpers::*;
use phoenix_api_kernel::AppState;

pub mod agents_ext;
pub mod apex_tail;
pub mod arena_ext;
pub mod autonomy;
pub mod channels_ext;
pub mod company_ops;
pub use phoenix_api_parity_completion::completion;
pub use phoenix_api_parity_completion::completion_engine;
pub mod evolution_ext;
pub mod free_router;
pub mod gateway_aliases;
pub mod goals_ext;
pub mod harness;
pub mod integrations;
pub mod intelligence;
pub mod mcp_ext;
pub mod missions_ext;
pub mod mods_ext;
pub mod office;
pub mod ops_tail;
pub use phoenix_api_parity_peer::peer_delivery;
pub mod peer_discovery;
pub use phoenix_api_parity_peer::peer_github;
pub use phoenix_api_parity_peer::peer_invite;
pub mod peer_network;
pub use phoenix_api_parity_peer::peer_pairing_throttle;
pub mod projects;
pub mod scheduled;
pub mod surfaces;
pub mod tail;
pub mod workflows_ext;

use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(agents_ext::router())
        .merge(arena_ext::router())
        .merge(apex_tail::router())
        .merge(autonomy::router())
        .merge(channels_ext::router())
        .merge(company_ops::router())
        .merge(completion::router())
        .merge(evolution_ext::router())
        .merge(free_router::router())
        .merge(gateway_aliases::router())
        .merge(goals_ext::router())
        .merge(harness::router())
        .merge(integrations::router())
        .merge(intelligence::router())
        .merge(mcp_ext::router())
        .merge(missions_ext::router())
        .merge(mods_ext::router())
        .merge(office::router())
        .merge(ops_tail::router())
        .merge(peer_network::router())
        .merge(projects::router())
        .merge(scheduled::router())
        .merge(surfaces::router())
        .merge(workflows_ext::router())
        .merge(tail::router())
}

