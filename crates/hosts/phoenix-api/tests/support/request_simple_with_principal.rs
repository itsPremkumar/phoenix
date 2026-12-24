// Plain request helper attaching an optional `Principal` extension so the
// host's authenticated routes see the intended caller. Passing `None` keeps
// the anonymous/no-principal shape.

use tower::ServiceExt as _;

pub async fn request_simple_with_principal(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
    principal: Option<phoenix_security::identity::Principal>,
) -> axum::response::Response {
    let mut builder = axum::http::Request::builder().method(method).uri(path);
    if let Some(principal) = principal {
        builder = builder.extension(principal);
    }
    let body = if let Some(body) = body {
        builder = builder.header(axum::http::header::CONTENT_TYPE, "application/json");
        axum::body::Body::from(body.to_string())
    } else {
        axum::body::Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).expect("valid request"))
        .await
        .expect("router responded")
}
