// Plain request helper presenting the local operator principal.

include!("request_simple_with_principal.rs");

pub async fn request_operator(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response {
    request_simple_with_principal(
        app,
        method,
        path,
        body,
        Some(phoenix_security::identity::Principal::local_operator()),
    )
    .await
}
