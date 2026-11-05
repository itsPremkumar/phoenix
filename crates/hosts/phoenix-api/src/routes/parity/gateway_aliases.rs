//! Alpha's `/api/gateway/*` double mounts.
//!
//! Alpha mounts some routers twice: once under `/api/...` and once under
//! `/api/gateway/...`. Those paths are the **same handlers**, so implementing them a
//! second time would create two code paths to keep in sync - the exact duplication this
//! work is trying to avoid.
//!
//! Two mechanisms answer them instead:
//!
//! * the command surface is answered by **nesting the real router** at `/api/gateway`
//!   (`lib.rs`), so `/api/gateway/api/commands/*` runs the same handlers as
//!   `/api/commands/*`;
//! * the enterprise surface (`/api/gateway/enterprise/*`, 24 paths) is answered by **one
//!   wildcard redirect** to the canonical `/api/enterprise/*` path. `307` preserves the
//!   method and body, so a POST stays a POST.
//!
//! A redirect is a deliberate choice over a silent proxy: it is visible in logs, it is
//! cacheable behaviour a client can see, and it cannot drift from the canonical route.
//! No frontend call site in either project uses these paths - they exist for external
//! callers that were written against Alpha's double mount.

use axum::extract::Path;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::any;
use axum::Router;

use crate::AppState;

/// The gateway compatibility routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/gateway/enterprise/{*rest}", any(redirect_enterprise))
}

/// Send a `/api/gateway/enterprise/...` request to its canonical path.
async fn redirect_enterprise(Path(rest): Path<String>) -> Response {
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        return Redirect::temporary("/api/enterprise").into_response();
    }
    // `307` keeps the method and body: a redirect must not turn a POST into a GET.
    Redirect::temporary(&format!("/api/enterprise/{rest}")).into_response()
}
