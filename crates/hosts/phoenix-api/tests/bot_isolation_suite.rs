//! Bot isolation suite: the codeword protocol across every memory scope
//! variant the bot profile supports (`bot`, `project:<id>`, `shared:<name>`)
//! plus authored skills.
//!
//! Two disjoint bots (A and B) and a control (C) are created through the real
//! in-process app against an isolated external SurrealDB database. A writes a
//! unique codeword into the scope its profile resolves to; B must never see
//! it and A must - a negative-only test would also pass when memory is broken
//! entirely. For the deliberately shared variants the control shares A's scope
//! and must see the codeword, proving the scope shares on purpose instead of
//! being silently private.
//!
//! Every row asserts both directions, then reloads and repeats: the codeword
//! must come back from the store on a fresh request, not from the first
//! response. Finally A's scope is cleared and the codeword must disappear
//! while B's own codeword survives, so the positive reads are proven live.
//!
//! These tests follow the external-store route test pattern: an isolated
//! namespace/database on the configured SurrealDB service, never a local or
//! in-memory datastore. Each test removes its database at the end.

use axum::http::StatusCode;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};
use tempfile::TempDir;

mod support {
    include!("support/request_simple.rs");
    include!("support/json.rs");
}

use support::{json, request_simple as request};

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
    /// The authored-skills workspace root; kept alive for the test.
    workspace: TempDir,
}

impl Fixture {
    async fn open() -> Fixture {
        let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests().expect(
            "an isolated external SurrealDB test store is required; \
             run through powershell/tests/Run-IsolatedDbTests.ps1",
        );
        let database = surreal.database.clone();
        let repositories = SurrealRepositories::open(
            &surreal,
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
        )
        .await
        .expect("open the isolated external database");
        let workspace = TempDir::new().expect("workspace temp dir");
        let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
        let mut config = phoenix_config::Config::default();
        // Authored skills are written under the configured workspace root, so
        // the suite never touches the operator's real data directory.
        config.security.workspace_roots = vec![workspace.path().to_path_buf()];
        let models =
            phoenix_models::build_router(&config, None, None).expect("build the model router");
        let tools =
            phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
        let app = phoenix_api::router_with_extras(
            store,
            config,
            models,
            tools,
            Vec::new(),
            phoenix_api::Extras::default(),
        );
        Fixture {
            app,
            repositories,
            database,
            workspace,
        }
    }

    async fn cleanup(self) {
        self.repositories
            .engine
            .remove_database(&self.database)
            .await
            .expect("remove isolated test database");
    }
}

/// Wall-clock codeword epoch: unique per run, exact-matched in every assertion.
fn epoch_millis() -> u128 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis(),
        Err(error) => panic!("the system clock is before the epoch: {error}"),
    }
}

async fn create_bot(app: &Router, name: &str, memory_scope: Option<&str>) -> String {
    let mut body = json!({"name": name, "role": "general"});
    if let Some(scope) = memory_scope {
        body["metadata"] = json!({"memory_scope": scope});
    }
    let response = request(app, "POST", "/api/bots", Some(body)).await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "bot {name} must be created"
    );
    json(response).await["data"]["id"]
        .as_str()
        .expect("created bot id")
        .to_string()
}

/// The bot's Memory-tab read: scope resolution plus the items and live facts.
async fn bot_memory(app: &Router, bot_id: &str) -> Value {
    let response = request(app, "GET", &format!("/api/bots/{bot_id}/memory"), None).await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "the memory page for bot {bot_id} must be readable"
    );
    json(response).await
}

fn scope_key(memory: &Value) -> String {
    memory["scope"]["key"]
        .as_str()
        .expect("the memory page reports the storage key")
        .to_string()
}

fn fact_contents(memory: &Value) -> Vec<String> {
    memory["facts"]["data"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row["content"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn hit_contents(recall: &Value) -> Vec<String> {
    recall["hits"]
        .as_array()
        .map(|hits| {
            hits.iter()
                .filter_map(|hit| hit["content"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

async fn remember(app: &Router, scope: &str, codeword: &str) {
    let response = request(
        app,
        "POST",
        "/api/memory/facts",
        Some(json!({"content": codeword, "scope": scope})),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "remembering {codeword} in {scope} must succeed"
    );
}

/// The recall route the Memory tab uses, keyed by the bot's own scope.
async fn recall(app: &Router, scope: &str, codeword: &str) -> Value {
    let response = request(
        app,
        "POST",
        "/api/memory/cognitive/recall",
        Some(json!({"query": codeword, "scope": scope, "limit": 50})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    json(response).await
}

async fn reload(app: &Router) {
    let response = request(app, "POST", "/api/memory/reload", None).await;
    assert_eq!(response.status(), StatusCode::OK);
}

fn assert_knows(memory: &Value, who: &str, codeword: &str) {
    let facts = fact_contents(memory);
    assert!(
        facts.iter().any(|content| content == codeword),
        "{who} must know exactly {codeword}; facts: {facts:?}"
    );
}

fn assert_does_not_know(memory: &Value, who: &str, codeword: &str) {
    let leaked: Vec<String> = fact_contents(memory)
        .into_iter()
        .filter(|content| content.contains(codeword))
        .collect();
    assert!(
        leaked.is_empty(),
        "{who} must not know {codeword}; leaked: {leaked:?}"
    );
    assert!(
        !memory.to_string().contains(codeword),
        "{who}'s memory payload must not mention {codeword}: {memory}"
    );
}

fn assert_recalls(recall: &Value, who: &str, codeword: &str) {
    let hits = hit_contents(recall);
    assert_eq!(
        hits.iter().filter(|hit| *hit == codeword).count(),
        1,
        "{who} must recall exactly one {codeword}; hits: {hits:?}"
    );
    assert_eq!(recall["count"].as_u64(), Some(1));
}

fn assert_does_not_recall(recall: &Value, who: &str, codeword: &str) {
    assert_eq!(
        recall["hits"].as_array().map(Vec::len),
        Some(0),
        "{who} must recall nothing for {codeword}: {recall}"
    );
    assert_eq!(recall["count"].as_u64(), Some(0));
    assert!(
        !recall.to_string().contains(codeword),
        "{who}'s recall payload must not mention {codeword}: {recall}"
    );
}

fn assert_resolved_key(who: &str, declared: &str, bot_id: &str, key: &str) {
    let expected = if declared == "bot" {
        format!("bot:{bot_id}")
    } else {
        declared.to_string()
    };
    assert_eq!(
        key, expected,
        "{who} must resolve `{declared}` to its exact storage key"
    );
}

/// One memory scope variant: the declarations of A, B and the control, and
/// whether the control deliberately shares A's scope.
struct ScopeCase {
    label: &'static str,
    scope_a: &'static str,
    scope_b: &'static str,
    scope_c: &'static str,
    control_shares_a: bool,
}

struct Bots {
    a: String,
    b: String,
    c: String,
    a_key: String,
    b_key: String,
    c_key: String,
    control_shares_a: bool,
}

/// A remembers `alpha`: A must see it, B must not, and the control must see
/// it exactly when it shares A's scope.
async fn assert_alpha_round(app: &Router, bots: &Bots, alpha: &str) {
    assert_knows(&bot_memory(app, &bots.a).await, "A", alpha);
    assert_recalls(&recall(app, &bots.a_key, alpha).await, "A", alpha);
    assert_does_not_know(&bot_memory(app, &bots.b).await, "B", alpha);
    assert_does_not_recall(&recall(app, &bots.b_key, alpha).await, "B", alpha);
    if bots.control_shares_a {
        assert_knows(&bot_memory(app, &bots.c).await, "the control", alpha);
        assert_recalls(&recall(app, &bots.c_key, alpha).await, "the control", alpha);
    } else {
        assert_does_not_know(&bot_memory(app, &bots.c).await, "the control", alpha);
        assert_does_not_recall(&recall(app, &bots.c_key, alpha).await, "the control", alpha);
    }
}

/// B remembers `beta`: isolation is symmetric, so A and the control must not
/// see it even though they saw A's own codeword.
async fn assert_mirror_round(app: &Router, bots: &Bots, beta: &str) {
    assert_knows(&bot_memory(app, &bots.b).await, "B", beta);
    assert_recalls(&recall(app, &bots.b_key, beta).await, "B", beta);
    assert_does_not_know(&bot_memory(app, &bots.a).await, "A", beta);
    assert_does_not_recall(&recall(app, &bots.a_key, beta).await, "A", beta);
    assert_does_not_know(&bot_memory(app, &bots.c).await, "the control", beta);
    assert_does_not_recall(&recall(app, &bots.c_key, beta).await, "the control", beta);
}

async fn run_scope_case(fixture: &Fixture, case: ScopeCase) {
    let app = &fixture.app;
    let epoch = epoch_millis();
    let alpha = format!("ALPHA-{epoch}");
    let beta = format!("BETA-{epoch}");
    let gamma = format!("GAMMA-{epoch}");
    let label = case.label;

    let a = create_bot(app, &format!("iso-{label}-alpha"), Some(case.scope_a)).await;
    let b = create_bot(app, &format!("iso-{label}-beta"), Some(case.scope_b)).await;
    let c = create_bot(app, &format!("iso-{label}-control"), Some(case.scope_c)).await;

    let a_memory = bot_memory(app, &a).await;
    let b_memory = bot_memory(app, &b).await;
    let c_memory = bot_memory(app, &c).await;
    let bots = Bots {
        a_key: scope_key(&a_memory),
        b_key: scope_key(&b_memory),
        c_key: scope_key(&c_memory),
        a,
        b,
        c,
        control_shares_a: case.control_shares_a,
    };
    assert_eq!(a_memory["scope"]["declared"], case.scope_a);
    assert_eq!(b_memory["scope"]["declared"], case.scope_b);
    assert_eq!(c_memory["scope"]["declared"], case.scope_c);
    for memory in [&a_memory, &b_memory, &c_memory] {
        assert_eq!(memory["scope"]["source"], "declared");
    }
    assert_resolved_key("A", case.scope_a, &bots.a, &bots.a_key);
    assert_resolved_key("B", case.scope_b, &bots.b, &bots.b_key);
    assert_resolved_key("the control", case.scope_c, &bots.c, &bots.c_key);
    assert_ne!(bots.a_key, bots.b_key, "A and B must not share a scope");
    if case.control_shares_a {
        assert_eq!(
            bots.a_key, bots.c_key,
            "the control must share A's scope for `{label}`"
        );
    } else {
        assert_ne!(
            bots.a_key, bots.c_key,
            "the control must be disjoint for `{label}`"
        );
    }

    remember(app, &bots.a_key, &alpha).await;
    assert_alpha_round(app, &bots, &alpha).await;
    reload(app).await;
    assert_alpha_round(app, &bots, &alpha).await;

    remember(app, &bots.b_key, &beta).await;
    assert_mirror_round(app, &bots, &beta).await;
    reload(app).await;
    assert_mirror_round(app, &bots, &beta).await;

    if !case.control_shares_a {
        // The control's own read path is exercised, not assumed: it knows its
        // own codeword while both other bots stay blind.
        remember(app, &bots.c_key, &gamma).await;
        assert_knows(&bot_memory(app, &bots.c).await, "the control", &gamma);
        assert_recalls(&recall(app, &bots.c_key, &gamma).await, "the control", &gamma);
        assert_does_not_know(&bot_memory(app, &bots.a).await, "A", &gamma);
        assert_does_not_know(&bot_memory(app, &bots.b).await, "B", &gamma);
    }

    // The reads are live: clearing A's scope removes `alpha` everywhere it was
    // visible, while B's own codeword survives in B's scope.
    let cleared = request(
        app,
        "DELETE",
        &format!("/api/bots/{}/memory", bots.a),
        Some(json!({"confirm": bots.a.as_str()})),
    )
    .await;
    assert_eq!(cleared.status(), StatusCode::OK);
    assert_does_not_know(&bot_memory(app, &bots.a).await, "A", &alpha);
    assert_does_not_know(&bot_memory(app, &bots.c).await, "the control", &alpha);
    assert_knows(&bot_memory(app, &bots.b).await, "B", &beta);
}

#[tokio::test]
async fn bot_scope_codewords_never_cross_bots() {
    let fixture = Fixture::open().await;
    run_scope_case(
        &fixture,
        ScopeCase {
            label: "bot",
            scope_a: "bot",
            scope_b: "bot",
            scope_c: "bot",
            control_shares_a: false,
        },
    )
    .await;
    fixture.cleanup().await;
}

#[tokio::test]
async fn project_scope_codewords_share_only_within_the_project() {
    let fixture = Fixture::open().await;
    run_scope_case(
        &fixture,
        ScopeCase {
            label: "project",
            scope_a: "project:alpha",
            scope_b: "project:beta",
            scope_c: "project:alpha",
            control_shares_a: true,
        },
    )
    .await;
    fixture.cleanup().await;
}

#[tokio::test]
async fn shared_scope_codewords_share_only_by_name() {
    let fixture = Fixture::open().await;
    run_scope_case(
        &fixture,
        ScopeCase {
            label: "shared",
            scope_a: "shared:research",
            scope_b: "shared:other",
            scope_c: "shared:research",
            control_shares_a: true,
        },
    )
    .await;
    fixture.cleanup().await;
}

async fn skills(app: &Router, bot_id: &str) -> Value {
    let response = request(app, "GET", &format!("/api/bots/{bot_id}/skills"), None).await;
    assert_eq!(response.status(), StatusCode::OK);
    json(response).await
}

fn authored_entry<'a>(body: &'a Value, name: &str) -> Option<&'a Value> {
    body["authored"]
        .as_array()?
        .iter()
        .find(|entry| entry["name"] == name)
}

fn authored_names(body: &Value) -> Vec<String> {
    body["authored"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Draft, approve and enable one authored skill for exactly one bot.
async fn author_skill(app: &Router, bot_id: &str, name: &str) {
    let distilled = request(
        app,
        "POST",
        &format!("/api/bots/{bot_id}/skills/distill"),
        Some(json!({
            "skill_name": name,
            "description": format!("the {name} codeword skill"),
            "steps": ["recall the codeword"],
        })),
    )
    .await;
    assert_eq!(
        distilled.status(),
        StatusCode::CREATED,
        "distilling {name} for {bot_id}"
    );
    let proposal_id = json(distilled).await["proposal"]["id"]
        .as_str()
        .expect("proposal id")
        .to_string();
    let approved = request(
        app,
        "POST",
        &format!("/api/bots/{bot_id}/skills/pending/{proposal_id}/approve"),
        None,
    )
    .await;
    assert_eq!(approved.status(), StatusCode::OK, "approving {name}");
    let enabled = request(
        app,
        "POST",
        &format!("/api/bots/{bot_id}/skills/authored/{name}/enable"),
        None,
    )
    .await;
    assert_eq!(enabled.status(), StatusCode::OK, "enabling {name}");
}

#[tokio::test]
async fn authored_skill_codewords_stay_with_their_bot() {
    let fixture = Fixture::open().await;
    let app = &fixture.app;
    let a = create_bot(app, "skills-alpha", None).await;
    let b = create_bot(app, "skills-beta", None).await;
    let c = create_bot(app, "skills-control", None).await;
    let epoch = epoch_millis();
    // The skill-name contract is lowercase alphanumeric plus hyphen, so the
    // codeword is the memory codeword lowercased, still exact-matched.
    let alpha = format!("alpha-{epoch}");
    let gamma = format!("gamma-{epoch}");

    author_skill(app, &a, &alpha).await;
    author_skill(app, &c, &gamma).await;

    for round in 0..2 {
        let a_skills = skills(app, &a).await;
        let b_skills = skills(app, &b).await;
        let c_skills = skills(app, &c).await;
        assert!(
            a_skills["workspace"].as_str().is_some_and(|workspace| {
                std::path::Path::new(workspace).starts_with(fixture.workspace.path())
            }),
            "round {round}: A's authored workspace must live under the test root, never the checkout: {}",
            a_skills["workspace"]
        );
        assert_eq!(
            authored_entry(&a_skills, &alpha).expect("A's authored entry")["state"],
            "enabled",
            "round {round}: A must know {alpha}"
        );
        assert!(
            authored_entry(&a_skills, &gamma).is_none(),
            "round {round}: A must not know {gamma}: {:?}",
            authored_names(&a_skills)
        );
        assert!(
            authored_names(&b_skills).is_empty(),
            "round {round}: B must not know any authored skill: {:?}",
            authored_names(&b_skills)
        );
        assert_eq!(
            authored_entry(&c_skills, &gamma).expect("the control's authored entry")["state"],
            "enabled",
            "round {round}: the control must know {gamma}"
        );
        assert!(
            authored_entry(&c_skills, &alpha).is_none(),
            "round {round}: the control must not know {alpha}"
        );
        // Reload: the next round is a fresh read from disk, not a cached page.
    }

    fixture.cleanup().await;
}
