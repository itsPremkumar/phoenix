use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::PeerRepository;
use phoenix_storage_surrealdb::{SurrealPeerRepository, SurrealRepositories};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::Arc;
use std::sync::Once;
use tower::ServiceExt;

fn ensure_peer_credential_key() {
    static SET_KEY: Once = Once::new();
    SET_KEY.call_once(|| {
        // Fixed test-only material: never use this key outside ephemeral test stores.
        std::env::set_var(
            "PHOENIX_CREDENTIAL_KEY",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        );
    });
}

#[tokio::test]
async fn peer_routes_use_surreal_repository_and_isolate_owners() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = Config::default();
    config.database.engine = phoenix_config::DatabaseEngine::Surreal;
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("bootstrap")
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
async fn peer_network_roster_returns_the_frontend_card_contract_from_surrealdb() {
    let mut config = Config::default();
    config.database.engine = phoenix_config::DatabaseEngine::Surreal;
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peers = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    peers
        .upsert_peer_identity(
            "alpha-discovered",
            "Alpha Discovered",
            &[
                "http://192.168.1.22:8080".into(),
                "ws://192.168.1.22:8080/api/peer-network/ws".into(),
            ],
        )
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peers),
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );

    let response = app
        .oneshot(
            Request::get("/api/peer-network/peers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    let peer = &body["peers"][0];
    assert_eq!(body["count"], 1);
    assert_eq!(peer["agent_id"], "alpha-discovered");
    assert_eq!(peer["name"], "Alpha Discovered");
    assert_eq!(peer["url"], "http://192.168.1.22:8080");
    assert_eq!(
        peer["websocket_url"],
        "ws://192.168.1.22:8080/api/peer-network/ws"
    );
    assert_eq!(peer["trust"], "discovered");
    assert!(peer["capabilities"].is_array());
    assert!(peer["card"].is_object());
}

#[tokio::test]
async fn peer_http_ingress_requires_the_surrealdb_pairing_bearer() {
    ensure_peer_credential_key();
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = Config::default();
    config.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config.peer_network.enabled = true;
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peer_repository = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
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
        {
            let mut config = config;
            config.peer_network.enabled = true;
            config.server.public_url = Some("https://phoenix.example.test".into());
            config
        },
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peer_repository.clone()),
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let card_response = app
        .clone()
        .oneshot(
            Request::get("/.well-known/agent-card.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(card_response.status(), StatusCode::OK);
    let card: Value = serde_json::from_slice(
        &to_bytes(card_response.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(card["protocol"], "alpha-a2a");
    assert_eq!(card["protocol_version"], "1.0");
    assert!(card["agent_id"].as_str().unwrap().starts_with("phoenix-"));
    assert_eq!(card["url"], "https://phoenix.example.test");
    assert_eq!(
        card["websocket_url"],
        "wss://phoenix.example.test/api/peer-network/ws"
    );

    let status_response = app
        .clone()
        .oneshot(
            Request::get("/api/peer-network/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_response.status(), StatusCode::OK);
    let status: Value = serde_json::from_slice(
        &to_bytes(status_response.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(status["identity"]["agent_id"], card["agent_id"]);
    assert_eq!(status["persistence"]["backend"], "surrealdb");
    // UDP discovery mirrors the peer-network switch (`peer_network.enabled`),
    // which this test turns on; `mdns_enabled` is a separate mDNS toggle.
    assert!(status["discovery"]["udp"]["enabled"] == true);

    let remote_invite = peer_repository
        .create_peer_invite("Remote B", Some("test-owner"), 3600)
        .await
        .unwrap();
    let remote_pair = app
        .clone()
        .oneshot(
            Request::post("/api/peer-network/remote/pair")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "card": {
                            "protocol": "alpha-a2a",
                            "protocol_version": "1.0",
                            "agent_id": "remote-b",
                            "name": "Remote B",
                            "url": "https://peer.example.test/",
                        },
                        "pairing_code": remote_invite.code,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(remote_pair.status(), StatusCode::OK);
    let pair_body: Value = serde_json::from_slice(
        &to_bytes(remote_pair.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(pair_body["accepted"], true);
    assert_eq!(
        peer_repository
            .peer_for_inbound_token(&remote_invite.code)
            .await
            .unwrap()
            .as_deref(),
        Some("remote-b")
    );
    assert_eq!(
        peer_repository
            .peer_outbound_token("remote-b")
            .await
            .unwrap()
            .as_deref(),
        Some(remote_invite.code.as_str())
    );
    assert_eq!(
        peer_repository
            .peer_conversation_owner("remote-b")
            .await
            .unwrap()
            .as_deref(),
        Some("test-owner")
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

    let peer_network_ledger = repositories
        .capability_ledger
        .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER);
    let blocked_trust = peer_network_ledger
        .put(
            "peer_trust",
            "remote-a",
            "blocked",
            json!({"peer_id": "remote-a", "trust": "blocked"}),
            Some(0),
        )
        .await
        .unwrap();
    let blocked = app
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
    assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
    assert!(peer_network_ledger
        .list("peer_message", None, 10)
        .await
        .unwrap()
        .is_empty());
    peer_network_ledger
        .put(
            "peer_trust",
            "remote-a",
            "discovered",
            json!({"peer_id": "remote-a", "trust": "discovered"}),
            Some(blocked_trust.version),
        )
        .await
        .unwrap();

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
            .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER)
            .list("peer_message", None, 10)
            .await
            .unwrap()
            .len(),
        1
    );

    peer_repository
        .revoke_peer_pairing("remote-a")
        .await
        .unwrap();
    let revoked = app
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
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);

    let rotated = app
        .oneshot(
            Request::post("/api/peer-network/pair/rotate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rotated.status(), StatusCode::OK);
    let result: Value =
        serde_json::from_slice(&to_bytes(rotated.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(result["status"], "rotated");
    assert!(result["pairing_code"].as_str().unwrap().len() >= 16);
}

#[tokio::test]
async fn outbound_pair_completes_alpha_handshake_between_surreal_installations() {
    ensure_peer_credential_key();
    let mut config_a = Config::default();
    config_a.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config_a.peer_network.enabled = true;
    let models_a = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config_a.models, &config_a.providers),
        None,
        None,
    );
    let tools_a = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories_a = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peers_a = Arc::new(SurrealPeerRepository::new(
        repositories_a.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    config_a.server.public_url = Some("http://127.0.0.1:8181".into());
    let app_a = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config_a,
        models_a,
        tools_a,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peers_a.clone()),
            capability_ledger: Some(repositories_a.capability_ledger.clone()),
            ..Default::default()
        },
    );

    let mut config_b = Config::default();
    config_b.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config_b.peer_network.enabled = true;
    let models_b = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config_b.models, &config_b.providers),
        None,
        None,
    );
    let tools_b = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories_b = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peers_b = Arc::new(SurrealPeerRepository::new(
        repositories_b.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    let invite_b = peers_b
        .create_peer_invite("Phoenix A", Some("owner-b"), 3600)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let local_b = peers_b
        .ensure_local_peer_identity(
            "Phoenix B",
            &[
                format!("http://{address}"),
                format!("ws://{address}/api/peer-network/ws"),
            ],
        )
        .await
        .unwrap();
    let local_b_agent_id = local_b.agent_id.unwrap();
    config_b.server.public_url = Some(format!("http://{address}"));
    let app_b = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config_b,
        models_b,
        tools_b,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peers_b.clone()),
            capability_ledger: Some(repositories_b.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let server = tokio::spawn(async move { axum::serve(listener, app_b).await.unwrap() });

    let response = app_a
        .clone()
        .oneshot(
            Request::post("/api/peer-network/pair")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "endpoint": format!("http://{address}"),
                        "pairing_code": invite_b.code.clone(),
                        "expected_agent_id": local_b_agent_id.clone(),
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let response: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(response["accepted"], true);

    let local_a = peers_a
        .peer_identity("__phoenix_local_installation__")
        .await
        .unwrap()
        .unwrap();
    let local_a_agent_id = local_a.agent_id.unwrap();
    let peer_a = peers_b
        .peer_pairing(&local_a_agent_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(peer_a.state, "paired");
    assert_eq!(
        peers_a
            .peer_conversation_owner(&local_b_agent_id)
            .await
            .unwrap(),
        Some("local-user".into())
    );
    assert_eq!(
        peers_b
            .peer_for_inbound_token(&invite_b.code)
            .await
            .unwrap(),
        Some(local_a_agent_id.clone())
    );
    assert_eq!(
        peers_b
            .peer_outbound_token(&local_a_agent_id)
            .await
            .unwrap(),
        Some(invite_b.code.clone())
    );
    assert_eq!(
        peers_a
            .peer_outbound_token(&local_b_agent_id)
            .await
            .unwrap(),
        Some(invite_b.code.clone())
    );
    assert_eq!(
        peers_a
            .peer_for_inbound_token(&invite_b.code)
            .await
            .unwrap(),
        Some(local_b_agent_id.clone())
    );

    let delivery = app_a
        .clone()
        .oneshot(
            Request::post("/api/peer-network/messages")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "peer_id": local_b_agent_id.clone(),
                        "kind": "chat",
                        "text": "delivery integration probe",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(delivery.status(), StatusCode::CREATED);
    let delivery: Value =
        serde_json::from_slice(&to_bytes(delivery.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(delivery["delivery"]["state"], "delivered");

    // Keep both transport paths exercised in one two-installation scenario:
    // the first delivery uses HTTP, then the remote identity advertises an
    // unreachable HTTP endpoint and the same valid WebSocket endpoint.
    peers_a
        .upsert_peer_identity(
            &local_b_agent_id,
            "Phoenix B",
            &[
                "http://127.0.0.1:1".to_owned(),
                format!("ws://{address}/api/peer-network/ws"),
            ],
        )
        .await
        .unwrap();
    let websocket_delivery = app_a
        .oneshot(
            Request::post("/api/peer-network/messages")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "peer_id": local_b_agent_id,
                        "kind": "chat",
                        "text": "websocket fallback integration probe",
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(websocket_delivery.status(), StatusCode::CREATED);
    let websocket_delivery: Value = serde_json::from_slice(
        &to_bytes(websocket_delivery.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(websocket_delivery["delivery"]["state"], "delivered");
    let inbound = repositories_b
        .capability_ledger
        .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER)
        .list("peer_message", None, 20)
        .await
        .unwrap();
    assert_eq!(inbound.len(), 2);
    server.abort();
}

#[tokio::test]
async fn connection_invites_match_frontend_contract_and_persist_monotonic_epochs() {
    let mut config = Config::default();
    config.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config.peer_network.enabled = true;
    config.server.public_url = Some("http://127.0.0.1:8188".into());
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peer_repository = Arc::new(SurrealPeerRepository::new(
        repositories.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    let ledger = repositories
        .capability_ledger
        .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER);
    let app = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peer_repository),
            capability_ledger: Some(repositories.capability_ledger.clone()),
            ..Default::default()
        },
    );

    let full = app
        .clone()
        .oneshot(
            Request::get("/api/peer-network/invite?include_secret=true&ttl_seconds=300")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(full.status(), StatusCode::OK);
    let full: Value =
        serde_json::from_slice(&to_bytes(full.into_body(), 16 * 1024).await.unwrap()).unwrap();
    let uri = full["invite"].as_str().unwrap();
    assert!(uri.starts_with("alpha://connect?v=1&"));
    assert!(uri.contains("&ep=1&k="));
    assert_eq!(full["includes_pairing_code"], true);
    assert_eq!(full["single_use"], true);
    assert_eq!(full["summary"]["has_pairing_code"], true);
    assert!(full.get("pairing_code").is_none());

    let public = app
        .clone()
        .oneshot(
            Request::get("/api/peer-network/invite?include_secret=false&ttl_seconds=300")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(public.status(), StatusCode::OK);
    let public: Value =
        serde_json::from_slice(&to_bytes(public.into_body(), 16 * 1024).await.unwrap()).unwrap();
    let public_uri = public["invite"].as_str().unwrap();
    assert!(!public_uri.contains("&ep="));
    assert!(!public_uri.contains("&k="));
    assert_eq!(public["epoch"], Value::Null);
    assert_eq!(public["summary"]["has_pairing_code"], false);

    let next = app
        .oneshot(
            Request::get("/api/peer-network/invite?ttl_seconds=0")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(next.status(), StatusCode::BAD_REQUEST);
    let state = ledger
        .get("peer_invite_state", "issuer")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(state.body["minted_epoch"], 1);
    assert_eq!(state.body["consumed_epoch"], 0);
}

#[tokio::test]
async fn alpha_invite_redeem_pairs_two_surreal_installations_and_refuses_replay() {
    ensure_peer_credential_key();
    let mut config_a = Config::default();
    config_a.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config_a.peer_network.enabled = true;
    config_a.server.public_url = Some("http://127.0.0.1:8189".into());
    let models_a = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config_a.models, &config_a.providers),
        None,
        None,
    );
    let tools_a = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories_a = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peers_a = Arc::new(SurrealPeerRepository::new(
        repositories_a.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    let app_a = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config_a,
        models_a,
        tools_a,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peers_a),
            capability_ledger: Some(repositories_a.capability_ledger.clone()),
            ..Default::default()
        },
    );

    let mut config_b = Config::default();
    config_b.database.engine = phoenix_config::DatabaseEngine::Surreal;
    config_b.peer_network.enabled = true;
    let models_b = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config_b.models, &config_b.providers),
        None,
        None,
    );
    let tools_b = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories_b = SurrealRepositories::open_isolated("bootstrap")
        .await
        .unwrap();
    let peers_b = Arc::new(SurrealPeerRepository::new(
        repositories_b.core.clone(),
        phoenix_storage_surrealdb::peers::NETWORK_OWNER,
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    config_b.server.public_url = Some(format!("http://{address}"));
    let app_b = phoenix_api::router_with_extras(
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
            .await
            .unwrap()
            .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
        config_b,
        models_b,
        tools_b,
        Vec::new(),
        phoenix_api::Extras {
            peer_repository: Some(peers_b),
            capability_ledger: Some(repositories_b.capability_ledger.clone()),
            ..Default::default()
        },
    );
    let invite_response = app_b
        .clone()
        .oneshot(
            Request::get("/api/peer-network/invite?include_secret=true&ttl_seconds=300")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(invite_response.status(), StatusCode::OK);
    let invite_response: Value = serde_json::from_slice(
        &to_bytes(invite_response.into_body(), 16 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    let invite = invite_response["invite"].as_str().unwrap().to_owned();
    let server = tokio::spawn(async move { axum::serve(listener, app_b).await.unwrap() });

    let redeemed = app_a
        .clone()
        .oneshot(
            Request::post("/api/peer-network/invite/redeem")
                .header("content-type", "application/json")
                .body(Body::from(json!({"invite": invite}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(redeemed.status(), StatusCode::OK);
    let redeemed: Value =
        serde_json::from_slice(&to_bytes(redeemed.into_body(), 64 * 1024).await.unwrap()).unwrap();
    assert_eq!(redeemed["epoch"], 1);
    assert_eq!(redeemed["peer"]["protocol"], "alpha-a2a");

    let replay = app_a
        .oneshot(
            Request::post("/api/peer-network/invite/redeem")
                .header("content-type", "application/json")
                .body(Body::from(json!({"invite": invite}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::CONFLICT);
    let replay: Value =
        serde_json::from_slice(&to_bytes(replay.into_body(), 16 * 1024).await.unwrap()).unwrap();
    assert!(replay["error"].as_str().unwrap().contains("already used"));
    let epoch_state = repositories_b
        .capability_ledger
        .scoped_to(phoenix_storage_surrealdb::peers::NETWORK_OWNER)
        .get("peer_invite_state", "issuer")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(epoch_state.body["consumed_epoch"], 1);
    server.abort();
}
