//! Per-bot authored skills workspace route coverage.
//!
//! The isolation claim is tested negatively: a skill authored for bot A must
//! never appear for bot B, and enable/disable/remove must touch one bot only.
//! A recorded authored skill whose manifest disappeared is reported `missing`
//! and can never be enabled.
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
    include!("support/request_simple_with_principal.rs");
    include!("support/json.rs");
}

use support::{json, request_simple_with_principal};

fn test_principal() -> phoenix_security::identity::Principal {
    phoenix_security::identity::Principal::local_operator()
}

async fn request(
    app: &axum::Router,
    method: &str,
    path: &str,
    body: Option<serde_json::Value>,
) -> axum::response::Response {
    request_simple_with_principal(app, method, path, body, Some(test_principal())).await
}

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
    workspace: TempDir,
}

async fn fixture() -> Fixture {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let workspace = TempDir::new().expect("workspace temp dir");
    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("bot_skills_workspace_{}", uuid::Uuid::new_v4().simple()),
        ..Default::default()
    };
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value["host"].as_str().expect("endpoint host is configured");
                let port = value["surreal"]
                    .as_u64()
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let database = settings.database.clone();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
        .expect("configured external SurrealDB");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "bot skills workspace tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    // The authored workspace lives under the configured workspace root, so the
    // test never writes into the operator's real data directory.
    config.security.workspace_roots = vec![workspace.path().to_path_buf()];
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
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

impl Fixture {
    async fn cleanup(self) {
        self.repositories
            .engine
            .remove_database(&self.database)
            .await
            .expect("remove isolated test database");
    }

    fn bot_root(&self, bot_id: &str) -> std::path::PathBuf {
        self.workspace
            .path()
            .join(".phoenix")
            .join("skills")
            .join("bots")
            .join(bot_id)
    }

    fn write_authored_skill(&self, bot_id: &str, name: &str) {
        let dir = self.bot_root(bot_id).join(name);
        std::fs::create_dir_all(&dir).expect("authored skill dir");
        std::fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: the {name} skill\n---\n\n# {name}\n"),
        )
        .expect("authored skill manifest");
    }
}

async fn create_bot(app: &Router, name: &str) -> Value {
    let response = request(
        app,
        "POST",
        "/api/bots",
        Some(json!({"name": name, "role": "general"})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    json(response).await["data"].clone()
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

#[tokio::test]
async fn an_authored_skill_never_appears_for_another_bot() {
    let fixture = fixture().await;
    let alpha = create_bot(&fixture.app, "skills-alpha").await;
    let beta = create_bot(&fixture.app, "skills-beta").await;
    let alpha_id = alpha["id"].as_str().expect("alpha id");
    let beta_id = beta["id"].as_str().expect("beta id");

    fixture.write_authored_skill(alpha_id, "alpha-only");
    fixture.write_authored_skill(beta_id, "beta-only");

    let alpha_skills = skills(&fixture.app, alpha_id).await;
    let beta_skills = skills(&fixture.app, beta_id).await;
    assert_eq!(
        authored_names(&alpha_skills),
        vec!["alpha-only".to_string()]
    );
    assert_eq!(authored_names(&beta_skills), vec!["beta-only".to_string()]);
    assert!(authored_entry(&alpha_skills, "beta-only").is_none());
    assert!(authored_entry(&beta_skills, "alpha-only").is_none());
    // Authored but not selected yet: present, honest, and disabled.
    assert_eq!(
        authored_entry(&alpha_skills, "alpha-only").expect("entry")["state"],
        "disabled"
    );

    fixture.cleanup().await;
}

#[tokio::test]
async fn enable_disable_and_remove_are_scoped_to_one_bot() {
    let fixture = fixture().await;
    let alpha = create_bot(&fixture.app, "toggle-alpha").await;
    let beta = create_bot(&fixture.app, "toggle-beta").await;
    let alpha_id = alpha["id"].as_str().expect("alpha id");
    let beta_id = beta["id"].as_str().expect("beta id");
    fixture.write_authored_skill(alpha_id, "shared");
    fixture.write_authored_skill(beta_id, "shared");

    let enabled = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/authored/shared/enable"),
        None,
    )
    .await;
    assert_eq!(enabled.status(), StatusCode::OK);
    let alpha_skills = skills(&fixture.app, alpha_id).await;
    let beta_skills = skills(&fixture.app, beta_id).await;
    assert_eq!(
        authored_entry(&alpha_skills, "shared").expect("entry")["state"],
        "enabled"
    );
    assert_eq!(
        authored_entry(&beta_skills, "shared").expect("entry")["state"],
        "disabled"
    );

    let disabled = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/authored/shared/disable"),
        None,
    )
    .await;
    assert_eq!(disabled.status(), StatusCode::OK);
    let alpha_skills = skills(&fixture.app, alpha_id).await;
    assert_eq!(
        authored_entry(&alpha_skills, "shared").expect("entry")["state"],
        "disabled"
    );

    let removed = request(
        &fixture.app,
        "DELETE",
        &format!("/api/bots/{alpha_id}/skills/authored/shared"),
        None,
    )
    .await;
    assert_eq!(removed.status(), StatusCode::OK);
    let alpha_skills = skills(&fixture.app, alpha_id).await;
    let beta_skills = skills(&fixture.app, beta_id).await;
    assert!(authored_entry(&alpha_skills, "shared").is_none());
    assert!(!fixture.bot_root(alpha_id).join("shared").exists());
    // The other bot's copy and selection are untouched.
    assert!(authored_entry(&beta_skills, "shared").is_some());
    assert!(fixture
        .bot_root(beta_id)
        .join("shared")
        .join("SKILL.md")
        .exists());

    fixture.cleanup().await;
}

#[tokio::test]
async fn a_missing_authored_skill_is_reported_missing_and_never_enabled() {
    let fixture = fixture().await;
    let alpha = create_bot(&fixture.app, "missing-alpha").await;
    let alpha_id = alpha["id"].as_str().expect("alpha id");

    // Author it through the workshop so the bot's ledger records the name:
    // a manually dropped file has no record and would simply vanish.
    let distilled = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/distill"),
        Some(json!({
            "skill_name": "drafted",
            "description": "A drafted skill",
            "steps": ["do the thing"],
        })),
    )
    .await;
    assert_eq!(distilled.status(), StatusCode::CREATED);
    let proposal_id = json(distilled).await["proposal"]["id"]
        .as_str()
        .expect("proposal id")
        .to_string();
    let approved = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/pending/{proposal_id}/approve"),
        None,
    )
    .await;
    assert_eq!(approved.status(), StatusCode::OK);

    let enabled = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/authored/drafted/enable"),
        None,
    )
    .await;
    assert_eq!(enabled.status(), StatusCode::OK);

    std::fs::remove_dir_all(fixture.bot_root(alpha_id).join("drafted")).expect("lose the manifest");

    let listed = skills(&fixture.app, alpha_id).await;
    let entry = authored_entry(&listed, "drafted").expect("the ledger still knows it");
    assert_eq!(entry["state"], "missing");
    assert_eq!(entry["path"], Value::Null);

    let refused = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/authored/drafted/enable"),
        None,
    )
    .await;
    assert_eq!(
        refused.status(),
        StatusCode::NOT_FOUND,
        "a missing authored skill must never be reported enabled"
    );

    fixture.cleanup().await;
}

#[tokio::test]
async fn workshop_proposals_land_in_the_bots_own_workspace() {
    let fixture = fixture().await;
    let alpha = create_bot(&fixture.app, "workshop-alpha").await;
    let beta = create_bot(&fixture.app, "workshop-beta").await;
    let alpha_id = alpha["id"].as_str().expect("alpha id");
    let beta_id = beta["id"].as_str().expect("beta id");

    let distilled = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/distill"),
        Some(json!({
            "skill_name": "triage-prs",
            "description": "Triage open pull requests",
            "steps": ["Fetch open PRs", "Label by risk"],
            "evidence": "run-123 passed",
        })),
    )
    .await;
    assert_eq!(distilled.status(), StatusCode::CREATED);
    let distilled = json(distilled).await;
    let proposal_id = distilled["proposal"]["id"].as_str().expect("proposal id");
    assert_eq!(distilled["requires_review"], true);

    let alpha_skills = skills(&fixture.app, alpha_id).await;
    let beta_skills = skills(&fixture.app, beta_id).await;
    assert_eq!(alpha_skills["pending"].as_array().map(Vec::len), Some(1));
    assert_eq!(beta_skills["pending"].as_array().map(Vec::len), Some(0));
    // The proposal is a file in alpha's workspace, not a shared queue.
    assert!(fixture
        .bot_root(alpha_id)
        .join(".pending")
        .join(format!("{proposal_id}.json"))
        .is_file());
    assert!(!fixture.bot_root(beta_id).join(".pending").exists());
    assert!(authored_entry(&alpha_skills, "triage-prs").is_none());

    let approved = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{alpha_id}/skills/pending/{proposal_id}/approve"),
        None,
    )
    .await;
    assert_eq!(approved.status(), StatusCode::OK);
    let alpha_skills = skills(&fixture.app, alpha_id).await;
    let beta_skills = skills(&fixture.app, beta_id).await;
    assert_eq!(
        authored_entry(&alpha_skills, "triage-prs").expect("entry")["state"],
        "disabled"
    );
    assert!(authored_entry(&beta_skills, "triage-prs").is_none());

    fixture.cleanup().await;
}

#[tokio::test]
async fn another_owners_bot_is_not_reachable() {
    let fixture = fixture().await;
    let foreign = fixture
        .repositories
        .bots
        .scoped_to("another-owner")
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "foreign-bot",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: Some("engineering"),
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "another-owner",
        })
        .await
        .expect("create another owner's bot");

    let hidden = request(
        &fixture.app,
        "GET",
        &format!("/api/bots/{}/skills", foreign.id),
        None,
    )
    .await;
    assert_eq!(hidden.status(), StatusCode::NOT_FOUND);
    let hidden_write = request(
        &fixture.app,
        "POST",
        &format!("/api/bots/{}/skills/authored/anything/enable", foreign.id),
        None,
    )
    .await;
    assert_eq!(hidden_write.status(), StatusCode::NOT_FOUND);

    fixture.cleanup().await;
}
