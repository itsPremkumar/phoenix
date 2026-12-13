// Login helper: signs in and returns the session cookie value.
//
// The password is a parameter because each test binary keeps its own
// `PASSWORD` fixture constant.

pub async fn cookie(app: &axum::Router, email: &str, password: &str) -> String {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(serde_json::json!({"email": email, "password": password})),
        None,
    )
    .await;
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    response.headers()[axum::http::header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}
