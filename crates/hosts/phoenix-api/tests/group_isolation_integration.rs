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
            request(&app, "GET", path, None, Some(&other))
                .await
                .status(),
            StatusCode::NOT_FOUND,
            "{path} must not leak another owner's room"
        );
    }

    assert_eq!(
        request(&app, "GET", "/api/groups/private-room", None, Some(&owner))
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

/// Two rooms with the same display name, owned by different tenants, must not
/// share the process-global SSE hub. The room name is unique per test because
/// the hub (and therefore this test's events) is visible to every test in the
/// process; only the immutable room id may route an event.
#[tokio::test]
async fn two_rooms_with_the_same_name_do_not_cross_deliver_stream_events() {
    use futures_util::StreamExt as _;
    use std::time::Duration;
    use tokio::time::timeout;

    let app_a = application().await;
    let app_b = application().await;
    let room = format!("shared-room-{}", uuid::Uuid::now_v7().simple());

    // First user of each isolated database is its owner.
    let initialized_a = request(
        &app_a,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email":"alice@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    assert!(
        initialized_a.status().is_success(),
        "{:?}",
        initialized_a.status()
    );
    let alice = cookie(&app_a, "alice@fixture.test", PASSWORD).await;
    let created_a = request(
        &app_a,
        "POST",
        "/api/groups",
        Some(json!({"name":room})),
        Some(&alice),
    )
    .await;
    assert!(created_a.status().is_success(), "{:?}", created_a.status());

    let initialized_b = request(
        &app_b,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email":"bob@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    assert!(
        initialized_b.status().is_success(),
        "{:?}",
        initialized_b.status()
    );
    let bob = cookie(&app_b, "bob@fixture.test", PASSWORD).await;
    let created_b = request(
        &app_b,
        "POST",
        "/api/groups",
        Some(json!({"name":room})),
        Some(&bob),
    )
    .await;
    assert!(created_b.status().is_success(), "{:?}", created_b.status());

    let stream = request(
        &app_a,
        "GET",
        &format!("/api/groups/{room}/stream"),
        None,
        Some(&alice),
    )
    .await;
    assert_eq!(stream.status(), StatusCode::OK);
    // The handler subscribes while producing the response head, so reading the
    // body only after bob posts cannot miss the event.
    let mut frames = stream.into_body().into_data_stream();

    let posted = request(
        &app_b,
        "POST",
        &format!("/api/groups/{room}/messages"),
        Some(json!({"content":"bob-secret-marker"})),
        Some(&bob),
    )
    .await;
    assert!(posted.status().is_success(), "{:?}", posted.status());

    let saw_marker = timeout(Duration::from_secs(2), async {
        while let Some(Ok(chunk)) = frames.next().await {
            if String::from_utf8_lossy(&chunk).contains("bob-secret-marker") {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(
        !saw_marker,
        "alice's stream received an event from bob's same-named room"
    );

    // Positive control: the same read mechanism must deliver alice's own
    // room event, so a filter that drops everything cannot pass this test.
    let alice_marker = format!("alice-own-marker-{}", uuid::Uuid::now_v7().simple());
    let posted_own = request(
        &app_a,
        "POST",
        &format!("/api/groups/{room}/messages"),
        Some(json!({"content": alice_marker})),
        Some(&alice),
    )
    .await;
    assert!(
        posted_own.status().is_success(),
        "{:?}",
        posted_own.status()
    );

    let saw_own = timeout(Duration::from_secs(2), async {
        while let Some(Ok(chunk)) = frames.next().await {
            if String::from_utf8_lossy(&chunk).contains(&alice_marker) {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    assert!(
        saw_own,
        "alice's stream must deliver an event from her own room"
    );
}
