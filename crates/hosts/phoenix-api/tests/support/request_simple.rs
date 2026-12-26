// Plain request helper for the external-store route tests: no origin header
// and no session cookie.
//
// Not merged with `request.rs`, whose body differs (origin header, cookie).

include!("request_simple_with_principal.rs");

pub async fn request_simple(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response {
    request_simple_with_principal(app, method, path, body, None).await
}
