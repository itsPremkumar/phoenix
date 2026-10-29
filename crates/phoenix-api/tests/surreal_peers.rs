use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{capability_ledger::CapabilityLedger, Store};
use phoenix_storage_surrealdb::{SurrealPeerRepository, SurrealRepositories};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::Arc;
use tempfile::tempdir;
use tower::ServiceExt;

#[tokio::test]
async fn peer_routes_use_surreal_repository_and_isolate_owners() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("bootstrap")
        .await
        .unwrap();
    let owner_a = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        "owner-a",
    ));
    let owner_b = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        "owner-b",
    ));
    let app_a = phoenix_api::router_with_extras(
        sqlite.clone(),
        config.clone(),
        models.clone(),
        tools.clone(),
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(owner_a),
            ..Default::default()
        },
    );
    let app_b = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(owner_b),
            ..Default::default()
        },
    );

    let response = app_a.clone().oneshot(Request::post("/api/peers").header("content-type", "application/json").body(Body::from(json!({"fingerprint":"peer-a","name":"Alpha","addresses":["tcp://127.0.0.1:4000"]}).to_string())).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let response = app_a
        .clone()
        .oneshot(
            Request::post("/api/peers/invites")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"suggested_name":"Beta","ttl_secs":3600}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert!(body["data"]["qr_payload"]
        .as_str()
        .unwrap()
        .starts_with("phx-peer-1:"));
    let response = app_b
        .oneshot(Request::get("/api/peers").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"]["peers"].as_array().unwrap().len(), 0);
    assert!(sqlite.list_peer_identities(100).await.unwrap().is_empty());
}

#[tokio::test]
async fn peer_http_ingress_requires_the_surrealdb_pairing_bearer() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("legacy.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("bootstrap")
        .await
        .unwrap();
    let peer_repository = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        "network-owner",
    ));
    peer_repository
        .upsert_peer_identity("remote-a", "Remote A", &[])
        .await
        .unwrap();
    let invite = peer_repository
        .create_peer_invite("Remote A", Some("test-owner"), 3600)
        .await
        .unwrap();
    peer_repository
        .accept_peer_invite(&invite.code, "remote-a", "Remote A")
        .await
        .unwrap();
    peer_repository
        .bind_peer_inbound_token("remote-a", &invite.code)
        .await
        .unwrap();

    let app = phoenix_api::router_with_extras(
        sqlite,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peer_repository.clone()),
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let envelope = json!({
        "id": "alpha-peer-message-1",
        "protocol": "alpha-a2a",
        "protocol_version": "1.0",
        "sender_id": "remote-a",
        "text": "hello Phoenix",
        "kind": "chat",
        "payload": {},
    });
    let unauthorized = app
        .clone()
        .oneshot(
            Request::post("/api/peer-network/inbound/messages")
                .header("content-type", "application/json")
                .body(Body::from(envelope.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let accepted = app
        .clone()
        .oneshot(
            Request::post("/api/peer-network/inbound/messages")
                .header("content-type", "application/json")
                .header("x-alpha-peer-token", invite.code.as_str())
                .body(Body::from(envelope.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(accepted.status(), StatusCode::CREATED);
    let result: Value =
        serde_json::from_slice(&to_bytes(accepted.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(result["message_id"], "alpha-peer-message-1");
    assert_eq!(
        repositories
            .capability_ledger
            .scoped_to("test-owner")
            .list("peer_message", None, 10)
            .await
            .unwrap()
            .len(),
        1
    );

    peer_repository.revoke_peer_pairing("remote-a").await.unwrap();
    let revoked = app
        .oneshot(
            Request::post("/api/peer-network/inbound/messages")
                .header("content-type", "application/json")
                .header("x-alpha-peer-token", invite.code.as_str())
                .body(Body::from(envelope.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);
}
