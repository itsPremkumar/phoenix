//! Route-level proof for the evolution decision endpoints (F12).
//!
//! These tests go through the real Axum router, the auth middleware and the
//! RBAC policy, then read the persisted rows back from the isolated external
//! SurrealDB store: an unauthorized reviewer changes nothing, a stale baseline
//! is a 409, a body-supplied actor never reaches the audit row, concurrent
//! promotions admit one winner, a revert restores the baseline revision and a
//! rejection is audited.

use axum::body::to_bytes;
use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::{EvolutionCandidateSpec, SurrealRepositories};
use serde_json::{json, Value};

mod support {
    include!("support/origin.rs");
    include!("support/request.rs");
}

use support::request;

const PASSWORD: &str = "Isolated-Evolution-2026!";
const OWNER_EMAIL: &str = "owner@evolution.fixture";
const VIEWER_EMAIL: &str = "viewer@evolution.fixture";

async fn application() -> (Router, SurrealRepositories) {
    let repositories =
        SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.allow_registration = true;
    config.auth.secure_cookies = false;
    config.server.cors_origins = vec![support::ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            health_repository: Some(repositories.health.clone()),
            evolution_repository: Some(repositories.evolution.clone()),
            ..Default::default()
        },
    );
    (app, repositories)
}

async fn body_json(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 256 * 1024).await.unwrap()).unwrap()
}

async fn initialize_owner(app: &Router) -> (String, String) {
    let initialized = request(
        app,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email": OWNER_EMAIL, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(initialized.status(), StatusCode::OK);
    let (cookie, id) = login(app, OWNER_EMAIL).await;
    (cookie, id)
}

async fn register_and_login_viewer(app: &Router) -> String {
    let registered = request(
        app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email": VIEWER_EMAIL, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(registered.status(), StatusCode::OK);
    let (cookie, _id) = login(app, VIEWER_EMAIL).await;
    cookie
}

async fn login(app: &Router, email: &str) -> (String, String) {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(json!({"email": email, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let session = response.headers()[axum::http::header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let id = body_json(response).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    (session, id)
}

async fn seed_experiment(
    repositories: &SurrealRepositories,
    owner_id: &str,
    experiment_id: &str,
    target_name: &str,
) {
    let repository = repositories.evolution.scoped_to(owner_id);
    repository
        .create_evolution_experiment(experiment_id, "prompt", target_name, "{}", None, None)
        .await
        .unwrap();
    // The promotion gate refuses to compare against an absent baseline, so a
    // seeded experiment records the baseline its run would have stored.
    repository
        .finish_evolution_experiment(
            experiment_id,
            "completed",
            "completed",
            Some(0.5),
            Some(0.9),
            None,
        )
        .await
        .unwrap();
}

async fn seed_candidate(
    repositories: &SurrealRepositories,
    owner_id: &str,
    experiment_id: &str,
    target_name: &str,
    candidate_id: &str,
    state: &str,
) {
    let body = format!("the body of {candidate_id}");
    repositories
        .evolution
        .scoped_to(owner_id)
        .insert_evolution_candidate(EvolutionCandidateSpec {
            id: candidate_id,
            experiment_id,
            iteration: 1,
            target_kind: "prompt",
            target_name,
            body: &body,
            parent_id: None,
            state,
            score_json: None,
            composite: Some(0.9),
            constraints_json: "[]",
            rejection_reason: None,
            rationale: None,
        })
        .await
        .unwrap();
}

async fn seed_version(
    repositories: &SurrealRepositories,
    owner_id: &str,
    target_name: &str,
    version_id: &str,
    body: &str,
) {
    repositories
        .evolution
        .scoped_to(owner_id)
        .push_evolution_version(version_id, "prompt", target_name, body, None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn unauthorized_principals_cannot_decide_and_change_nothing() {
    let (app, repositories) = application().await;
    let (_owner_cookie, owner_id) = initialize_owner(&app).await;
    let viewer_cookie = register_and_login_viewer(&app).await;
    seed_experiment(&repositories, &owner_id, "exp-guarded", "guarded").await;
    seed_candidate(
        &repositories,
        &owner_id,
        "exp-guarded",
        "guarded",
        "cand-approve",
        "evaluated",
    )
    .await;
    seed_candidate(
        &repositories,
        &owner_id,
        "exp-guarded",
        "guarded",
        "cand-promote",
        "approved",
    )
    .await;
    seed_version(&repositories, &owner_id, "guarded", "ver-1", "one").await;

    for (path, body) in [
        (
            "/api/evolution/exp-guarded/approve",
            json!({"candidate_id": "cand-approve"}),
        ),
        (
            "/api/evolution/exp-guarded/promote",
            json!({"candidate_id": "cand-promote"}),
        ),
        (
            "/api/evolution/exp-guarded/reject",
            json!({"candidate_id": "cand-approve"}),
        ),
    ] {
        assert_eq!(
            request(&app, "POST", path, Some(body.clone()), None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "anonymous {path}"
        );
        assert_eq!(
            request(&app, "POST", path, Some(body), Some(&viewer_cookie))
                .await
                .status(),
            StatusCode::FORBIDDEN,
            "viewer {path}"
        );
    }

    let repository = repositories.evolution.scoped_to(&owner_id);
    let mut states: Vec<String> = repository
        .list_evolution_candidates("exp-guarded")
        .await
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.state)
        .collect();
    states.sort();
    assert_eq!(
        states,
        vec!["approved".to_string(), "evaluated".to_string()]
    );
    assert!(repository
        .list_evolution_decisions("exp-guarded")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        repository
            .list_evolution_versions("prompt", "guarded")
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_stale_baseline_conflicts_and_a_body_actor_is_ignored() {
    let (app, repositories) = application().await;
    let (owner_cookie, owner_id) = initialize_owner(&app).await;
    seed_experiment(&repositories, &owner_id, "exp-review", "review").await;
    seed_candidate(
        &repositories,
        &owner_id,
        "exp-review",
        "review",
        "cand-review",
        "approved",
    )
    .await;
    seed_version(&repositories, &owner_id, "review", "ver-1", "one").await;

    let stale = request(
        &app,
        "POST",
        "/api/evolution/exp-review/promote",
        Some(json!({"candidate_id": "cand-review", "expected_version": 0})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);

    let approved = request(
        &app,
        "POST",
        "/api/evolution/exp-review/approve",
        Some(json!({
            "candidate_id": "cand-review",
            "expected_version": 1,
            "decided_by": "attacker",
        })),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(approved.status(), StatusCode::OK);
    let payload = body_json(approved).await;
    assert_eq!(payload["decided_by"].as_str(), Some(owner_id.as_str()));

    let repository = repositories.evolution.scoped_to(&owner_id);
    assert_eq!(
        repository
            .list_evolution_versions("prompt", "review")
            .await
            .unwrap()
            .len(),
        1,
        "the stale promotion wrote no version"
    );
    let decisions = repository
        .list_evolution_decisions("exp-review")
        .await
        .unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].decision, "approved");
    assert_eq!(decisions[0].decided_by.as_deref(), Some(owner_id.as_str()));
    assert_ne!(decisions[0].decided_by.as_deref(), Some("attacker"));
    assert_eq!(decisions[0].baseline_version, Some(1));
}

#[tokio::test]
async fn concurrent_promotions_admit_one_winner() {
    let (app, repositories) = application().await;
    let (owner_cookie, owner_id) = initialize_owner(&app).await;
    seed_experiment(&repositories, &owner_id, "exp-race", "race").await;
    for candidate in ["cand-a", "cand-b"] {
        seed_candidate(
            &repositories,
            &owner_id,
            "exp-race",
            "race",
            candidate,
            "evaluated",
        )
        .await;
    }
    seed_version(&repositories, &owner_id, "race", "ver-1", "one").await;
    // Promotion requires the persisted approval (and its digest), so both
    // candidates are approved through the real endpoint before the race.
    for candidate in ["cand-a", "cand-b"] {
        let approved = request(
            &app,
            "POST",
            "/api/evolution/exp-race/approve",
            Some(json!({"candidate_id": candidate, "expected_version": 1})),
            Some(&owner_cookie),
        )
        .await;
        assert_eq!(approved.status(), StatusCode::OK, "approve {candidate}");
    }

    let promote = |candidate: &'static str| {
        let app = &app;
        let cookie = &owner_cookie;
        async move {
            request(
                app,
                "POST",
                "/api/evolution/exp-race/promote",
                Some(json!({"candidate_id": candidate, "expected_version": 1})),
                Some(cookie),
            )
            .await
        }
    };
    let (left, right) = tokio::join!(promote("cand-a"), promote("cand-b"));
    let statuses = [left.status(), right.status()];
    assert_eq!(
        statuses.iter().filter(|status| status.is_success()).count(),
        1,
        "{statuses:?}"
    );
    assert_eq!(
        statuses
            .iter()
            .filter(|status| **status == StatusCode::CONFLICT)
            .count(),
        1,
        "{statuses:?}"
    );

    let repository = repositories.evolution.scoped_to(&owner_id);
    let versions = repository
        .list_evolution_versions("prompt", "race")
        .await
        .unwrap();
    assert_eq!(versions.len(), 2, "exactly one version was published");
    assert_eq!(versions.iter().filter(|row| row.live).count(), 1);
    let decisions = repository
        .list_evolution_decisions("exp-race")
        .await
        .unwrap();
    assert_eq!(
        decisions
            .iter()
            .filter(|decision| decision.decision == "promoted")
            .count(),
        1
    );
    assert_eq!(
        repository
            .list_evolution_candidates("exp-race")
            .await
            .unwrap()
            .into_iter()
            .filter(|candidate| candidate.state == "promoted")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_promotion_without_a_matching_approval_is_rejected() {
    let (app, repositories) = application().await;
    let (owner_cookie, owner_id) = initialize_owner(&app).await;
    seed_experiment(&repositories, &owner_id, "exp-unapproved", "unapproved").await;
    seed_candidate(
        &repositories,
        &owner_id,
        "exp-unapproved",
        "unapproved",
        "cand-unapproved",
        "approved",
    )
    .await;
    seed_version(&repositories, &owner_id, "unapproved", "ver-1", "one").await;

    // An approved row with no approval decision cannot be promoted: there is
    // no reviewed digest to verify the stored content against.
    let unapproved = request(
        &app,
        "POST",
        "/api/evolution/exp-unapproved/promote",
        Some(json!({"candidate_id": "cand-unapproved", "expected_version": 1})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(unapproved.status(), StatusCode::CONFLICT);

    // Approving records the digest; changing the stored content afterwards
    // makes the promotion fail even when the request omits candidate_digest.
    let approved = request(
        &app,
        "POST",
        "/api/evolution/exp-unapproved/approve",
        Some(json!({"candidate_id": "cand-unapproved", "expected_version": 1})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(approved.status(), StatusCode::OK);
    repositories
        .evolution
        .scoped_to(&owner_id)
        .set_evolution_candidate_state("cand-unapproved", "approved", Some(0.85), None, None)
        .await
        .unwrap();
    let changed = request(
        &app,
        "POST",
        "/api/evolution/exp-unapproved/promote",
        Some(json!({"candidate_id": "cand-unapproved", "expected_version": 1})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(changed.status(), StatusCode::CONFLICT);

    let repository = repositories.evolution.scoped_to(&owner_id);
    let versions = repository
        .list_evolution_versions("prompt", "unapproved")
        .await
        .unwrap();
    assert_eq!(versions.len(), 1, "no promotion was published");
    assert_eq!(
        repository
            .list_evolution_candidates("exp-unapproved")
            .await
            .unwrap()[0]
            .state,
        "approved"
    );
    assert_eq!(
        repository
            .list_evolution_decisions("exp-unapproved")
            .await
            .unwrap()
            .len(),
        1,
        "only the approval was recorded"
    );
}

#[tokio::test]
async fn a_revert_restores_the_baseline_revision_and_a_rejection_is_audited() {
    let (app, repositories) = application().await;
    let (owner_cookie, owner_id) = initialize_owner(&app).await;
    seed_experiment(&repositories, &owner_id, "exp-revert", "revert").await;
    seed_candidate(
        &repositories,
        &owner_id,
        "exp-revert",
        "revert",
        "cand-revert",
        "evaluated",
    )
    .await;
    seed_version(&repositories, &owner_id, "revert", "ver-1", "one").await;
    seed_version(&repositories, &owner_id, "revert", "ver-2", "two").await;

    let rejected = request(
        &app,
        "POST",
        "/api/evolution/exp-revert/reject",
        Some(json!({"candidate_id": "cand-revert", "reason": "it regressed"})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(rejected.status(), StatusCode::OK);
    let payload = body_json(rejected).await;
    assert_eq!(payload["state"], "rejected");

    let reverted = request(
        &app,
        "POST",
        "/api/evolution/exp-revert/rollback",
        Some(json!({"version": 1, "reason": "restore the baseline"})),
        Some(&owner_cookie),
    )
    .await;
    assert_eq!(reverted.status(), StatusCode::OK);
    assert_eq!(body_json(reverted).await["version"].as_i64(), Some(1));

    let repository = repositories.evolution.scoped_to(&owner_id);
    let live = repository
        .list_evolution_versions("prompt", "revert")
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.live)
        .unwrap();
    assert_eq!(live.version, 1);
    assert_eq!(live.body, "one");

    let decisions = repository
        .list_evolution_decisions("exp-revert")
        .await
        .unwrap();
    let rejection = decisions
        .iter()
        .find(|decision| decision.decision == "rejected")
        .expect("the rejection is audited");
    assert_eq!(rejection.reason.as_deref(), Some("it regressed"));
    assert_eq!(rejection.decided_by.as_deref(), Some(owner_id.as_str()));
    assert_eq!(rejection.actor_role.as_deref(), Some("owner"));
    let revert = decisions
        .iter()
        .find(|decision| decision.decision == "rolled_back")
        .expect("the revert is audited");
    assert_eq!(revert.baseline_version, Some(2));
    assert_eq!(revert.result_version, Some(1));
    assert_eq!(revert.decided_by.as_deref(), Some(owner_id.as_str()));
}
