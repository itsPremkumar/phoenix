//! Server bootstrap for the operator API (local-only).
//!
//! [`serve`] builds the router from a [`SwarmApiState`], prints the route table, and
//! binds a TCP listener. This standalone server has no TLS termination or trusted
//! reverse-proxy contract yet, so it refuses non-loopback bind addresses.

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
    validate_bind_address(addr)?;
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

#[cfg(feature = "server")]
fn validate_bind_address(addr: SocketAddr) -> Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(crate::error::SwarmError::PolicyDenied(format!(
            "the standalone swarm API has no TLS boundary and may only bind to loopback; refusing {addr}"
        )))
    }
}

/// Human-readable list of mounted routes (used for the startup banner).
#[cfg(feature = "server")]
fn route_table() -> String {
    let routes = [
        ("POST", "/api/swarms/:swarm_id/workers/register", "operator"),
        (
            "POST",
            "/api/swarms/:swarm_id/workers/:worker_id/heartbeat",
            "worker",
        ),
        ("GET", "/api/swarms/:swarm_id/workers", "operator"),
        (
            "POST",
            "/api/swarms/:swarm_id/workers/:worker_id/drain",
            "operator",
        ),
        (
            "POST",
            "/api/swarms/:swarm_id/credentials/revoke",
            "operator",
        ),
        ("GET", "/api/swarms/:swarm_id/leases", "operator"),
        (
            "POST",
            "/api/swarms/:swarm_id/tasks/:task_id/reassign",
            "operator",
        ),
        ("GET", "/api/swarms/:swarm_id/messages", "operator"),
        ("POST", "/api/swarms/:swarm_id/messages", "worker"),
        ("GET", "/api/swarms/:swarm_id/blackboard", "worker"),
        ("POST", "/api/swarms/:swarm_id/blackboard", "worker"),
        ("GET", "/api/swarms/:swarm_id/plans", "worker"),
        ("POST", "/api/swarms/:swarm_id/plans", "worker(propose)"),
        (
            "POST",
            "/api/swarms/:swarm_id/plans/:plan_id/activate",
            "operator",
        ),
        ("GET", "/api/swarms/:swarm_id/telemetry", "operator"),
        ("GET", "/api/swarms/:swarm_id/events", "operator"),
    ];
    routes
        .iter()
        .map(|(m, p, who)| format!("  {m:6} {p:55} [{who}]"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(all(test, feature = "server"))]
mod tests {
    use super::*;

    #[test]
    fn standalone_swarm_api_only_accepts_loopback_bind_addresses() {
        assert!(validate_bind_address("127.0.0.1:8182".parse().unwrap()).is_ok());
        assert!(validate_bind_address("[::1]:8182".parse().unwrap()).is_ok());
        assert!(validate_bind_address("0.0.0.0:8182".parse().unwrap()).is_err());
        assert!(validate_bind_address("192.0.2.10:8182".parse().unwrap()).is_err());
    }
}
