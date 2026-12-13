//! Regression: skill mutation routes must require `skills:write`. Previously
//! only identity was checked, so a `viewer` could install and modify skills.

use axum::http::StatusCode;
use serde_json::json;

mod support {
    include!("support/origin.rs");
    include!("support/application.rs");
    include!("support/request.rs");
    include!("support/cookie.rs");
}

use support::{application, cookie, request};

const PASSWORD: &str = "Isolated-Skills-2026!";

#[tokio::test]
async fn a_viewer_cannot_install_or_edit_skills_but_can_list_them() {
    let app = application().await;
    request(
        &app,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email":"owner@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    request(
        &app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email":"viewer@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    let viewer = cookie(&app, "viewer@fixture.test", PASSWORD).await;

    assert_eq!(
        request(
            &app,
            "POST",
            "/api/skills/install",
            Some(json!({"name":"viewer-skill"})),
            Some(&viewer),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            "/api/skills/custom/viewer-skill",
            Some(json!({"body":"content"})),
            Some(&viewer),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&app, "GET", "/api/skills", None, Some(&viewer))
            .await
            .status(),
        StatusCode::OK
    );
}
