//! Restored integration test for the core auth routes (originally inline in
//! `routes/core/auth.rs`, moved here when that module was extracted into
//! `phoenix-api-core`; `router_with_extras` lives in phoenix-api).
#[cfg(test)]
mod core_auth_integration {
    use axum::body::{to_bytes, Body};
    use axum::http::{header, StatusCode};
    use axum::response::Response;
    use axum::Router;
    use serde_json::{json, Value};
    use tower::ServiceExt;
    use axum::body::{to_bytes, Body};
    use tower::ServiceExt;

    const ORIGIN: &str = "http://127.0.0.1:3033";
    const PASSWORD: &str = "Isolated-Owner-2026!";

    async fn application() -> Router {
        let repositories =
            phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
                .await
                .unwrap();
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let mut config = phoenix_config::Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        config.server.cors_origins = vec![ORIGIN.into()];
        let models = phoenix_models::build_router(&config, None, None).unwrap();
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        phoenix_api::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            phoenix_api::Extras {
                identity_repository: Some(repositories.identity),
                ownership_repository: Some(repositories.ownership),
                health_repository: Some(repositories.health),
                ..Default::default()
            },
        )
    }

    async fn request(
        app: &Router,
        method: &str,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
        origin: Option<&str>,
    ) -> Response {
        let mut request = axum::http::Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let body = if let Some(body) = body {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        } else {
            Body::empty()
        };
        app.clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn value(response: Response) -> Value {
        serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn browser_cookie_login_origin_guards_revocation_and_stale_cookie_reauthentication() {
        let app = application().await;
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, None, None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            value(request(&app, "GET", "/api/v1/auth/setup-status", None, None, None).await).await
                ["needs_setup"],
            true
        );
        let credentials = json!({"email":"owner@phoenix.fixture", "password":PASSWORD});
        let initialize = request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(credentials.clone()),
            None,
            Some(ORIGIN),
        )
        .await;
        assert_eq!(initialize.status(), StatusCode::OK);
        assert_eq!(
            value(request(&app, "GET", "/api/v1/auth/setup-status", None, None, None).await).await
                ["needs_setup"],
            false
        );
        let login = request(
            &app,
            "POST",
            "/api/v1/auth/login/local",
            Some(credentials.clone()),
            None,
            Some(ORIGIN),
        )
        .await;
        assert_eq!(login.status(), StatusCode::OK);
        let set_cookie = login.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(set_cookie.contains("HttpOnly") && set_cookie.contains("SameSite=Lax"));
        assert!(
            !set_cookie.contains("; Secure"),
            "only the explicit HTTP fixture disables Secure"
        );
        let cookie = set_cookie.split(';').next().unwrap().to_owned();
        let me =
            value(request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None).await).await;
        assert_eq!(me["authenticated"], true);
        assert_eq!(me["kind"], "session");
        assert_eq!(me["email"], "owner@phoenix.fixture");
        assert!(me["roles"].as_array().unwrap().contains(&json!("owner")));

        for origin in [None, Some("null"), Some("http://attacker.example")] {
            assert_eq!(
                request(
                    &app,
                    "POST",
                    "/api/v1/auth/logout",
                    None,
                    Some(&cookie),
                    origin
                )
                .await
                .status(),
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None)
                .await
                .status(),
            StatusCode::OK
        );
        let logout = request(
            &app,
            "POST",
            "/api/v1/auth/logout",
            None,
            Some(&cookie),
            Some(ORIGIN),
        )
        .await;
        assert_eq!(logout.status(), StatusCode::OK);
        assert!(logout.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0"));
        assert_eq!(value(logout).await["revoked"], true);
        assert_eq!(
            request(&app, "GET", "/api/v1/auth/me", None, Some(&cookie), None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let reauthenticated = request(
            &app,
            "POST",
            "/api/v1/auth/login/local",
            Some(credentials),
            Some(&cookie),
            Some(ORIGIN),
        )
        .await;
        assert_eq!(reauthenticated.status(), StatusCode::OK);
        assert!(reauthenticated.headers().contains_key(header::SET_COOKIE));
    }
}
