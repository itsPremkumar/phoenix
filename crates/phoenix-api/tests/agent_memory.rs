//! End-to-end tests for the typed agent-memory API.
//!
//! These exercise the surface an operator uses: the taxonomy, typed records, hybrid
//! recall, the knowledge graph, the preferences and their privacy controls, the
//! detected conflicts and the consolidation pipeline.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_plugins::{PluginCategory, PluginState, PluginStatus};
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

struct Client {
    app: axum::Router,
    cookie: String,
}

impl Client {
    async fn new() -> (Self, Store, tempfile::TempDir) {
        Self::new_with_memory_store(None).await
    }

    async fn new_with_memory_store(
        memory_store: Option<Store>,
    ) -> (Self, Store, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = match memory_store {
            Some(memory_store) => phoenix_api::router_with_extras(
                store.clone(),
                config,
                models,
                tools,
                Vec::new(),
                phoenix_api::Extras {
                    memory_repository: Some(std::sync::Arc::new(memory_store)),
                    ..phoenix_api::Extras::default()
                },
            ),
            None => phoenix_api::router(store.clone(), config, models, tools),
        };

        app.clone()
            .oneshot(
                Request::post("/api/v1/auth/initialize")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let login = app
            .clone()
            .oneshot(
                Request::post("/api/v1/auth/login/local")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        (Self { app, cookie }, store, directory)
    }

    async fn send(&self, request: Request<Body>) -> axum::response::Response {
        let (mut parts, body) = request.into_parts();
        parts.headers.insert(
            header::COOKIE,
            header::HeaderValue::from_str(&self.cookie).unwrap(),
        );
        self.app
            .clone()
            .oneshot(Request::from_parts(parts, body))
            .await
            .unwrap()
    }

    async fn get(&self, path: &str) -> axum::response::Response {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn post(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn delete(&self, path: &str) -> axum::response::Response {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }
}

#[tokio::test]
async fn memory_api_uses_the_injected_repository() {
    let memory_directory = tempdir().unwrap();
    let memory_store = Store::new(&memory_directory.path().join("memory.db")).unwrap();
    let (client, app_store, _dir) = Client::new_with_memory_store(Some(memory_store.clone())).await;

    let response = client
        .post(
            "/api/memory/records",
            json!({
                "content": "stored through the injected repository",
                "type": "semantic",
                "source": "injection test",
                "confidence": 0.9
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let data = body_json(response).await;
    assert_eq!(
        data["data"]["content"],
        "stored through the injected repository"
    );

    let filter = phoenix_storage::MemoryRecordFilter::default();
    assert_eq!(
        memory_store
            .list_memory_records(&filter, 10)
            .await
            .unwrap()
            .len(),
        1,
        "the API write must reach the injected memory repository"
    );
    assert!(app_store
        .list_memory_records(&filter, 10)
        .await
        .unwrap()
        .is_empty());
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn the_taxonomy_lists_every_memory_type() {
    let (client, _store, _dir) = Client::new().await;
    let response = client.get("/api/memory/types").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let types = body["data"].as_array().unwrap();
    assert!(types.len() >= 20);
    let names: Vec<&str> = types
        .iter()
        .filter_map(|entry| entry["type"].as_str())
        .collect();
    for expected in [
        "working",
        "episodic",
        "semantic",
        "procedural",
        "prospective",
        "short_term",
        "long_term",
        "preference",
        "knowledge",
        "temporal",
        "event",
        "sensory",
        "parametric",
        "reflective",
    ] {
        assert!(
            names.contains(&expected),
            "{expected} is missing from the taxonomy"
        );
    }
}

#[tokio::test]
async fn a_typed_record_is_written_read_and_invalidated() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({
                "content": "the deployment pipeline runs on GitHub Actions",
                "type": "semantic",
                "source": "the operator",
                "confidence": 0.9
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(body["data"]["memory_type"], "semantic");
    assert_eq!(body["data"]["state"], "active");
    assert_eq!(body["data"]["confidence"], 0.9);

    let response = client.get(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["data"]["id"], id.as_str());

    let response = client
        .post(
            &format!("/api/memory/records/{id}/invalidate"),
            json!({"state": "refuted"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client.get(&format!("/api/memory/records/{id}")).await;
    let body = body_json(response).await;
    assert_eq!(body["data"]["state"], "refuted");
}

#[tokio::test]
async fn a_fact_without_a_source_is_rejected() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({"content": "the sky is blue", "type": "semantic"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_unknown_memory_type_is_rejected() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({"content": "something", "type": "not-a-type"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn hybrid_recall_finds_a_record_and_returns_a_bounded_context() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({
                "content": "the integration test suite runs with cargo test",
                "type": "episodic",
            }),
        )
        .await;
    let response = client
        .post(
            "/api/memory/recall",
            json!({"query": "cargo test integration", "limit": 5}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let hits = body["data"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(hits[0]["content"].as_str().unwrap().contains("cargo test"));
    assert!(body["context"].as_str().unwrap().contains("untrusted"));
}

#[tokio::test]
async fn a_preference_is_recorded_and_its_sensitivity_is_reported() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/preferences",
            json!({
                "key": "response_style",
                "value": "concise",
                "sensitivity": "secret"
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    assert_eq!(body["data"]["sensitivity"], "secret");
    assert_eq!(body["data"]["consent"], "granted");
    assert_eq!(body["data"]["is_applicable"], true);
    // A secret preference may not be shared.
    assert_eq!(body["data"]["is_shareable"], false);
    let response = client.get("/api/memory/preferences").await;
    let body = body_json(response).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn two_records_can_be_linked_in_the_knowledge_graph() {
    let (client, _store, _dir) = Client::new().await;
    let first = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "the parent fact", "type": "episodic"}),
            )
            .await,
    )
    .await;
    let second = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "the child fact", "type": "episodic"}),
            )
            .await,
    )
    .await;
    let from = first["data"]["id"].as_str().unwrap();
    let to = second["data"]["id"].as_str().unwrap();
    let response = client
        .post(
            "/api/memory/relations",
            json!({"from_id": from, "to_id": to, "relation": "derived_from"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let response = client.get(&format!("/api/memory/relations/{from}")).await;
    let body = body_json(response).await;
    let links = body["data"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["relation"], "derived_from");
}

#[tokio::test]
async fn contradicting_facts_are_reported_and_can_be_resolved() {
    let (client, _store, _dir) = Client::new().await;
    let first = body_json(
        client
            .post(
                "/api/memory/records",
                json!({
                    "content": "the database engine is sqlite",
                    "type": "semantic",
                    "key": "database.engine",
                    "source": "the operator"
                }),
            )
            .await,
    )
    .await;
    let second = body_json(
        client
            .post(
                "/api/memory/records",
                json!({
                    "content": "the database engine is postgres",
                    "type": "semantic",
                    "key": "database.engine",
                    "source": "the operator"
                }),
            )
            .await,
    )
    .await;
    let keep = first["data"]["id"].as_str().unwrap().to_string();
    let refute = second["data"]["id"].as_str().unwrap().to_string();

    let response = client
        .post("/api/memory/consolidate", json!({"scope": "workspace"}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["conflicts"].as_u64().unwrap() >= 1);

    let response = client.get("/api/memory/conflicts").await;
    let body = body_json(response).await;
    let conflicts = body["data"].as_array().unwrap();
    assert!(!conflicts.is_empty());
    let conflict_id = conflicts[0]["id"].as_str().unwrap().to_string();

    let response = client
        .post(
            &format!("/api/memory/conflicts/{conflict_id}/resolve"),
            json!({"keep": keep, "refute": refute, "resolution": "the operator confirmed it"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client.get("/api/memory/conflicts").await;
    let body = body_json(response).await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_overview_counts_the_records_of_each_type() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "an observation", "type": "episodic"}),
        )
        .await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "another observation", "type": "episodic"}),
        )
        .await;
    let response = client.get("/api/memory/overview").await;
    let body = body_json(response).await;
    let data = body["data"].as_array().unwrap();
    let episodic = data
        .iter()
        .find(|entry| entry["type"] == "episodic")
        .unwrap();
    assert_eq!(episodic["count"], 2);
}

#[tokio::test]
async fn the_consensus_reports_where_two_agents_diverge() {
    let (client, _store, _dir) = Client::new().await;
    // Two agents write about the same subject and disagree.
    for (agent, content) in [
        ("agent-a", "the database engine is sqlite"),
        ("agent-b", "the database engine is postgres"),
    ] {
        let response = client
            .post(
                "/api/memory/records",
                json!({
                    "content": content,
                    "type": "semantic",
                    "key": "database.engine",
                    "agent_id": agent,
                    "source": "the operator"
                }),
            )
            .await;
        assert_eq!(response.status(), StatusCode::CREATED, "{:?}", response);
    }
    let response = client.get("/api/memory/consensus?scope=workspace").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    // Both records belong to the same subject, so the consensus reports the
    // divergence between them.
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["divergences"], 1);
}

#[tokio::test]
async fn a_belief_is_recorded_read_and_withdrawn() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/beliefs",
            json!({
                "proposition": "the project stores its state in SQLite",
                "subject": "storage.engine",
                "confidence": 0.8
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(body["data"]["status"], "held");
    assert_eq!(body["data"]["confidence"], 0.8);

    let response = client.get("/api/memory/beliefs").await;
    let body = body_json(response).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let response = client.delete(&format!("/api/memory/beliefs/{id}")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn an_experience_is_gated_on_its_evidence() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/experiences",
            json!({
                "situation": "the integration test fails on the windows runner",
                "action": "install the build tools",
                "outcome": "the test passes",
                "success": true,
                "min_evidence": 2
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    // One success is an anecdote, not a rule.
    assert_eq!(body["data"]["success_count"], 1);

    let response = client.get("/api/memory/experiences").await;
    let body = body_json(response).await;
    assert_eq!(body["data"][0]["usable"], false);

    // The second success opens the gate.
    let response = client
        .post(
            &format!("/api/memory/experiences/{id}/outcome"),
            json!({"success": true}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = client.get("/api/memory/experiences").await;
    let body = body_json(response).await;
    assert_eq!(body["data"][0]["usable"], true);
}

#[tokio::test]
async fn the_consequence_simulator_reports_what_an_action_would_touch() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({
                "content": "run the migration before the release deploy",
                "type": "procedural",
                "source": "the runbook"
            }),
        )
        .await;
    let response = client
        .post(
            "/api/memory/consequence",
            json!({"action": "run the migration before the release deploy"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(!body["data"]["procedures"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn disabled_memory_plugin_is_reported_instead_of_using_a_compatibility_instance() {
    let directory = tempdir().unwrap();
    let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
    let mut config = Config::default();
    config.auth.enabled = false;
    let models = build_router(&config, None, None).unwrap();
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let plugin_status = PluginStatus {
        id: "phoenix.memory.grounding".into(),
        version: "1".into(),
        category: Some(PluginCategory::new("memory", "evidence_grounding")),
        dependencies: vec!["phoenix.memory.core".into()],
        capabilities: vec!["memory.claim_grounding".into()],
        requested_permissions: vec!["services.register".into()],
        granted_permissions: vec!["services.register".into()],
        state: PluginState::Disabled,
        failure_reason: None,
    };
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        vec![plugin_status],
        phoenix_api::Extras::default(),
    );

    let response = app
        .oneshot(
            Request::post("/api/memory/ground")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"claim":"the build passed"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert!(body["error"].as_str().unwrap().contains("not active"));
}

#[tokio::test]
async fn the_failure_report_groups_the_failed_runs() {
    let (client, _store, _dir) = Client::new().await;
    let response = client.get("/api/memory/failures").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["data"].is_array());
}

#[tokio::test]
async fn a_claim_is_grounded_in_the_evidence() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/ground",
            json!({
                "claim": "the test suite passes",
                "evidence": [{
                    "kind": "test_output",
                    "content": "cargo test: 42 passed; 0 failed"
                }]
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["data"]["verdict"], "supported");
    assert!(body["summary"].as_str().unwrap().contains("supported"));
}

#[tokio::test]
async fn a_claim_the_evidence_contradicts_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/ground",
            json!({
                "claim": "the test suite passes",
                "evidence": [{
                    "kind": "test_output",
                    "content": "cargo test: 3 failed; 39 passed"
                }]
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["data"]["verdict"], "contradicted");
}

#[tokio::test]
async fn the_repair_pass_reports_whether_the_store_is_whole() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "a healthy observation"}),
        )
        .await;
    let response = client.post("/api/memory/repair", json!({})).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["data"].is_object());
    assert!(body["summary"].as_str().is_some());
}

#[tokio::test]
async fn a_record_can_be_forgotten() {
    let (client, _store, _dir) = Client::new().await;
    let body = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "a temporary note"}),
            )
            .await,
    )
    .await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    let response = client.delete(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = client.get(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_record_can_be_reinforced_and_its_outcome_recorded() {
    let (client, _store, _dir) = Client::new().await;
    let body = body_json(
        client
            .post(
                "/api/memory/records",
                json!({
                    "content": "run the migration before the deploy",
                    "type": "procedural",
                    "source": "the runbook"
                }),
            )
            .await,
    )
    .await;
    let id = body["data"]["id"].as_str().unwrap().to_string();

    let response = client
        .post(&format!("/api/memory/records/{id}/reinforce"), json!({}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client
        .post(
            &format!("/api/memory/records/{id}/outcome"),
            json!({"success": true}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["success"], true);

    let body = body_json(client.get(&format!("/api/memory/records/{id}")).await).await;
    assert_eq!(body["data"]["success_count"], 1);
    assert_eq!(body["data"]["failure_count"], 0);
}

#[tokio::test]
async fn the_decay_report_shows_how_much_of_each_record_has_faded() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "a short-lived observation", "type": "short_term"}),
        )
        .await;
    let response = client.get("/api/memory/decay").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert!(data[0]["decay_factor"].as_f64().unwrap() <= 1.0);
    assert!(data[0]["decayed_salience"].is_number());
}

#[tokio::test]
async fn a_scope_can_be_backed_up_and_restored() {
    let (client, store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({
                "content": "the project stores its state in SQLite",
                "type": "semantic",
                "source": "the operator"
            }),
        )
        .await;

    let response = client.post("/api/memory/backup", json!({})).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let backup = body["data"].clone();
    assert_eq!(backup["records"].as_array().unwrap().len(), 1);
    assert!(backup["checksum"].as_str().unwrap().len() == 64);

    // A tampered backup is refused.
    let mut tampered = backup.clone();
    tampered["records"][0]["content"] = json!("something else");
    let response = client
        .post("/api/memory/restore", json!({"backup": tampered}))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // The real one restores.
    let response = client
        .post("/api/memory/restore", json!({"backup": backup}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["data"]["records"].as_u64().unwrap() >= 1);
    let _ = store;
}

#[tokio::test]
async fn the_benchmark_measures_the_retrieval_quality() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/benchmark",
            json!({"records": 40, "topics": 4, "queries": 8, "top_k": 5}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let data = &body["data"];
    assert_eq!(data["records"], 40);
    assert_eq!(data["queries"], 8);
    assert!(data["recall_at_k"].as_f64().unwrap() > 0.0);
    assert!(data["mrr"].as_f64().unwrap() > 0.0);
    assert!(data["latency_p50_ms"].as_f64().is_some());
    assert!(data["corpus_bytes"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn a_thread_is_compressed_into_a_summary() {
    let (client, store, _dir) = Client::new().await;
    let thread = phoenix_core::ThreadId::new();
    store.create_thread(thread, None, None).await.unwrap();
    for text in [
        "the release pipeline is failing on the windows runner",
        "the windows runner is missing the build tools",
        "please fix the release pipeline",
    ] {
        store
            .insert_message(&phoenix_storage::MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: thread.to_string(),
                run_id: None,
                role: "user".into(),
                parts: text.into(),
                name: None,
                tool_call_id: None,
                tool_calls: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
            .unwrap();
    }
    let response = client
        .post(
            "/api/memory/summarize",
            json!({"thread_id": thread.to_string()}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["data"]["message_count"], 3);
    assert!(!body["data"]["content"].as_str().unwrap().is_empty());
}
