#[cfg(feature = "server")]
pub mod routes;
#[cfg(feature = "server")]
pub mod server;

#[cfg(feature = "server")]
pub use routes::{plugin_router, router, SwarmApiState};

#[cfg(feature = "server")]
pub use routes::{parse_bearer, AuthenticatedWorker};
