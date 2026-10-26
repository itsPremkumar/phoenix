use crate::core::{MemoryContext, Result};

use crate::backends::surrealdb::SurrealDbBackend;

/// Health probe: pings the backend and reports a simple status struct.
#[derive(Clone, Debug, serde::Serialize)]
pub struct HealthStatus {
    pub backend_ok: bool,
    pub note: String,
}

pub async fn check(backend: &SurrealDbBackend, ctx: &MemoryContext) -> Result<HealthStatus> {
    match backend.health(ctx).await {
        Ok(true) => Ok(HealthStatus {
            backend_ok: true,
            note: "surrealdb reachable".into(),
        }),
        Ok(false) => Ok(HealthStatus {
            backend_ok: false,
            note: "backend reports unhealthy".into(),
        }),
        Err(e) => Ok(HealthStatus {
            backend_ok: false,
            note: format!("health error: {}", e),
        }),
    }
}
