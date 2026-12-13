//! Regression: group rooms are tenant-scoped by `owner_id`. Handlers resolve
//! rooms by name only, so the auth layer must reject a room name belonging to
//! another principal before any handler (including the SSE stream) runs.

use axum::http::StatusCode;
use serde_json::{json, Value};

mod support {
    include!("support/origin.rs");
    include!("support/application.rs");
    include!("support/request.rs");
    include!("support/cookie.rs");
}

use support::{application, cookie, request};

const PASSWORD: &str = "Isolated-Group-2026!";

#[tokio::test]
async fn a_second_tenant_cannot_read_or_stream_another_tenants_room() {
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
        Some(json!({"email":"other@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    let owner = cookie(&app, "owner@fixture.test", PASSWORD).await;
    let created = request(
        &app,
        "POST",
        "/api/groups",
        Some(json!({"name":"private-room"})),
        Some(&owner),
    )
    .await;
    assert!(created.status().is_success(), "{:?}", created.status());

    let other = cookie(&app, "other@fixture.test", PASSWORD).await;
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/groups",
            Some(json!({"name":"viewer-created-room"})),
            Some(&other),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a viewer must not be able to create rooms"
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/groups/private-room/messages",
            Some(json!({"content":"hi"})),
            Some(&other),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a viewer must not be able to post into another owner's room"
    );
    for path in [
        "/api/groups/private-room",
        "/api/groups/private-room/messages",
        "/api/groups/private-room/stream",
    ] {
        assert_eq!(
            request(&app, "GET", path, None, Some(&other)).await.status(),
            StatusCode::NOT_FOUND,
            "{path} must not leak another owner's room"
        );
    }

    assert_eq!(
        request(
            &app,
            "GET",
            "/api/groups/private-room",
            None,
            Some(&owner)
        )
        .await
        .status(),
        StatusCode::OK
    );

    let listed = request(&app, "GET", "/api/groups", None, Some(&other)).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = axum::body::to_bytes(listed.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert!(
        body["data"]
            .as_array()
            .is_some_and(|rooms| rooms.iter().all(|room| room["name"] != "private-room")),
        "/api/groups must not list another owner's rooms"
    );
}
