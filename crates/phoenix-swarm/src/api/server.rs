//! Server bootstrap for the operator API (draft).
//!
//! [`serve`] builds the router from a [`SwarmApiState`], prints the route table, and
//! binds a TCP listener. The `axum::serve` binding is implemented minimally here; in
//! production this is where TLS, `tower-http` layers (CORS, trace, auth), and graceful
//! shutdown would be wired in.

#[cfg(feature = "server")]
use std::net::SocketAddr;

#[cfg(feature = "server")]
use crate::api::routes::{router, SwarmApiState};
#[cfg(feature = "server")]
use crate::error::Result;

/// Bind and serve the operator API.
///
/// Constructs the router, logs the route table, then binds `addr` and serves until the
/// process is terminated. Returns a [`SwarmError`] if binding or serving fails.
#[cfg(feature = "server")]
pub async fn serve(state: SwarmApiState, addr: SocketAddr) -> Result<()> {
    let app = router(state);
    println!("phoenix-swarm operator API route table:\n{}", route_table());

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| crate::error::SwarmError::Invalid(format!("bind {addr}: {e}")))?;

    axum::serve(listener, app)
        .await
        .map_err(|e| crate::error::SwarmError::Invalid(format!("serve: {e}")))?;

    Ok(())
}

/// Human-readable list of mounted routes (used for the startup banner).
#[cfg(feature = "server")]
fn route_table() -> String {
    let routes = [
        ("POST", "/api/swarms/:swarm_id/workers/register", "operator"),
        ("POST", "/api/swarms/:swarm_id/workers/:worker_id/heartbeat", "worker"),
        ("GET", "/api/swarms/:swarm_id/workers", "operator"),
        ("POST", "/api/swarms/:swarm_id/workers/:worker_id/drain", "operator"),
        ("POST", "/api/swarms/:swarm_id/credentials/revoke", "operator"),
        ("GET", "/api/swarms/:swarm_id/leases", "operator"),
        ("POST", "/api/swarms/:swarm_id/tasks/:task_id/reassign", "operator"),
        ("GET", "/api/swarms/:swarm_id/messages", "operator"),
        ("POST", "/api/swarms/:swarm_id/messages", "worker"),
        ("GET", "/api/swarms/:swarm_id/blackboard", "worker"),
        ("POST", "/api/swarms/:swarm_id/blackboard", "worker"),
        ("GET", "/api/swarms/:swarm_id/plans", "worker"),
        ("POST", "/api/swarms/:swarm_id/plans", "worker(propose)"),
        ("POST", "/api/swarms/:swarm_id/plans/:plan_id/activate", "operator"),
        ("GET", "/api/swarms/:swarm_id/telemetry", "operator"),
        ("GET", "/api/swarms/:swarm_id/events", "operator"),
    ];
    routes
        .iter()
        .map(|(m, p, who)| format!("  {m:6} {p:55} [{who}]"))
        .collect::<Vec<_>>()
        .join("\n")
}
