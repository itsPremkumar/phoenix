use axum::extract::Path;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::any;
use axum::Router;

use phoenix_api::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/gateway/enterprise/{*rest}", any(redirect_enterprise))
}

async fn redirect_enterprise(Path(rest): Path<String>) -> Response {
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        return Redirect::temporary("/api/enterprise").into_response();
    }
    Redirect::temporary(&format!("/api/enterprise/{rest}")).into_response()
}
