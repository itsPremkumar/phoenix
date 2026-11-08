//! Lifecycle and HTTP isolation tests over the real shared SurrealDB engine.

use super::*;
use phoenix_plugins::{PluginActivation, PluginHost};
use std::collections::{BTreeMap, BTreeSet};

struct TestAuthorizer;

impl router::PanelAuthorizer for TestAuthorizer {
    fn authorize(
        &self,
        request: &axum::extract::Request,
        scope: &engine::runtime::RuntimeScope,
    ) -> Result<router::TrustedPanelActor, router::PanelAccessError> {
        let owner = request
            .headers()
            .get("x-test-owner")
            .and_then(|value| value.to_str().ok())
            .ok_or(router::PanelAccessError::Unauthenticated)?;
        if owner != scope.owner_id {
            return Err(router::PanelAccessError::Forbidden);
        }
        Ok(router::TrustedPanelActor {
            id: format!("test-{owner}"),
        })
    }
}

async fn fixture() -> (
    SuperagentPlugin,
    Vec<Arc<SuperagentCoordinator>>,
    tempfile::TempDir,
) {
    let engine = Arc::new(
        phoenix_storage_surrealdb::SurrealEngine::open_in_memory()
            .await
            .unwrap(),
    );
    let repo = SuperagentRepository::new(engine);
    let root = tempfile::tempdir().unwrap();
    let config = SuperagentConfig {
        repo_root: root.path().into(),
        worktree_base_dir: root.path().join("work"),
        ..Default::default()
    };
    let coordinator = Arc::new(SuperagentCoordinator::new(
        repo.clone(),
        root.path().join("work"),
        root.path(),
        Arc::new(engine::EvalEngine::default()),
    ));
    let mut coordinators = vec![coordinator.clone()];
    let mut plugin = SuperagentPlugin::new(config.clone(), coordinator)
        .with_panel_authorizer(Arc::new(TestAuthorizer));
    for (project, owner) in [("proj-alpha", "alice"), ("proj-beta", "bob")] {
        let repo = repo
            .for_scope(engine::runtime::RuntimeScope {
                owner_id: owner.into(),
                project: project.into(),
                ..Default::default()
            })
            .unwrap();
        let coordinator = Arc::new(SuperagentCoordinator::new(
            repo,
            root.path().join(project),
            root.path(),
            Arc::new(engine::EvalEngine::default()),
        ));
        plugin = plugin
            .with_project(project, config.clone(), coordinator.clone())
            .unwrap();
        coordinators.push(coordinator);
    }
    (plugin, coordinators, root)
}

fn activation(tasks: bool) -> BTreeMap<String, PluginActivation> {
    let mut grants: BTreeSet<String> = ["tools.register".into(), "routes.register".into()].into();
    if tasks {
        grants.insert("tasks.spawn".into());
    }
    BTreeMap::from([(
        SuperagentPlugin::ID.into(),
        PluginActivation {
            grants,
            ..Default::default()
        },
    )])
}

#[tokio::test]
async fn projects_register_one_tool_catalog_and_one_route_with_reverse_cleanup() {
    let (plugin, coordinators, _root) = fixture().await;
    let mut host = PluginHost::new();
    host.mount(vec![Arc::new(plugin)], &activation(true))
        .await
        .unwrap();
    let names: Vec<_> = host.tools().iter().map(|tool| tool.spec().name).collect();
    assert_eq!(names.len(), names.iter().collect::<BTreeSet<_>>().len());
    assert!(names.contains(&"superagent_eval".into()));
    assert_eq!(host.route_contributions().len(), 1);
    for coordinator in &coordinators {
        assert!(coordinator.effects().is_some());
    }
    host.shutdown().await.unwrap();
    assert!(host.tools().is_empty());
    assert!(host.route_contributions().is_empty());
    for coordinator in coordinators {
        assert!(!coordinator.runtime_ready());
    }
}

#[tokio::test]
async fn a_failed_project_activation_unwinds_every_registration_and_scope() {
    let (plugin, coordinators, _root) = fixture().await;
    let mut host = PluginHost::new();
    assert!(host
        .mount(vec![Arc::new(plugin)], &activation(false))
        .await
        .is_err());
    assert!(host.tools().is_empty());
    assert!(host.route_contributions().is_empty());
    for coordinator in coordinators {
        assert!(!coordinator.runtime_ready());
    }
}

#[tokio::test]
async fn authenticated_project_http_routes_do_not_leak_other_owners() {
    let (plugin, _, _root) = fixture().await;
    let mut host = PluginHost::new();
    host.mount(vec![Arc::new(plugin)], &activation(true))
        .await
        .unwrap();
    let contribution = host.route_contributions().remove(0);
    let surface = (*contribution.downcast_router::<axum::Router>().unwrap()).clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let cancellation = tokio_util::sync::CancellationToken::new();
    let shutdown = cancellation.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, surface)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
            .unwrap();
    });
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let list = client
        .get(format!("http://{address}/projects"))
        .header("x-test-owner", "alice")
        .send()
        .await
        .unwrap();
    assert_eq!(list.status(), reqwest::StatusCode::OK);
    let list: serde_json::Value = list.json().await.unwrap();
    assert_eq!(list["projects"].as_array().unwrap().len(), 1);
    assert_eq!(list["projects"][0]["id"], "proj-alpha");
    for (path, owner, expected) in [
        (
            "/projects/proj-alpha/overview",
            Some("alice"),
            reqwest::StatusCode::OK,
        ),
        (
            "/projects/proj-beta/overview",
            Some("alice"),
            reqwest::StatusCode::FORBIDDEN,
        ),
        ("/overview", Some("alice"), reqwest::StatusCode::FORBIDDEN),
        (
            "/projects/proj-alpha/overview",
            None,
            reqwest::StatusCode::UNAUTHORIZED,
        ),
        ("/projects", None, reqwest::StatusCode::UNAUTHORIZED),
    ] {
        let mut request = client.get(format!("http://{address}{path}"));
        if let Some(owner) = owner {
            request = request.header("x-test-owner", owner);
        }
        assert_eq!(request.send().await.unwrap().status(), expected, "{path}");
    }
    cancellation.cancel();
    server.await.unwrap();
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn multi_project_activation_without_host_authorization_is_refused() {
    let (mut plugin, _, _root) = fixture().await;
    plugin.panel_authorizer = None;
    let mut host = PluginHost::new();
    assert!(host
        .mount(vec![Arc::new(plugin)], &activation(true))
        .await
        .is_err());
    assert!(host.route_contributions().is_empty());
    assert!(host.tools().is_empty());
}

// ---------------------------------------------------------------------------
// D3 data-level scoping (plan §5.D D3): the storage rows behind the
// Workspace → Projects → Sources → Threads spine. The plugin-level isolation
// above proves the composition; these tests prove the records.
// ---------------------------------------------------------------------------

/// `(local, proj-alpha, proj-beta)` repositories over one shared engine, all
/// applying the schema. `local` is the installation-default compatibility
/// scope (`SuperagentRepository::new`); alpha/beta are project-scoped.
async fn scoped_repo_trio() -> (
    SuperagentRepository,
    SuperagentRepository,
    SuperagentRepository,
) {
    let engine = Arc::new(
        phoenix_storage_surrealdb::SurrealEngine::open_in_memory()
            .await
            .unwrap(),
    );
    let local = SuperagentRepository::new(engine);
    local.initialize_schema().await.expect("superagent schema");
    let alpha = local
        .for_scope(engine::runtime::RuntimeScope {
            project: "proj-alpha".into(),
            ..Default::default()
        })
        .expect("alpha scope");
    let beta = local
        .for_scope(engine::runtime::RuntimeScope {
            project: "proj-beta".into(),
            ..Default::default()
        })
        .expect("beta scope");
    (local, alpha, beta)
}

fn d3_ticket(id: &str) -> crate::domain::model::Ticket {
    crate::domain::model::Ticket {
        id: id.into(),
        short_slug: format!("alice-{id}"),
        title: format!("D3 ticket {id}"),
        domain_kind: crate::domain::model::TicketDomain::Coding,
        stage: crate::domain::stage::TicketStage::Queued,
        mandate: crate::domain::policy::Mandate {
            policy_version: "v1".into(),
            strength: crate::domain::policy::AdmissionStrength::Explicit,
            authorized_scope: "explicit_request".into(),
            matched_rule_ids: vec![],
            requester_id: "alice".into(),
            source_id: "d3-source".into(),
        },
        origin_trigger_id: format!("trigger-{id}"),
        work_directory: format!("/tmp/{id}"),
        channels: vec![],
        active_attention: None,
        latest_report: None,
        ended_at: None,
        end_reason: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    }
}

fn d3_trigger(id: &str) -> crate::domain::model::Trigger {
    crate::domain::model::Trigger {
        id: id.into(),
        thread_id: format!("thread-{id}"),
        external_event_id: format!("event-{id}"),
        sender_id: "alice".into(),
        sender_name: "Alice".into(),
        is_bot: false,
        addresses_agent: true,
        payload: serde_json::json!({"text": "please look at this"}),
        payload_hash: "hash".into(),
        received_at: chrono::Utc::now(),
    }
}

fn d3_retrospective(ticket_id: &str) -> crate::retrospective::RetrospectiveRecord {
    crate::retrospective::RetrospectiveRecord {
        id: crate::ids::key(&["retrospective", ticket_id]),
        ticket_id: ticket_id.into(),
        ..Default::default()
    }
}

/// The same logical ticket id is only visible to the project that owns it:
/// every existing read (point, list, retrospective) is scope-filtered, for
/// the owning project, a sibling project, and the installation-local
/// compatibility scope.
#[tokio::test]
async fn a_projects_ticket_retrospective_and_trigger_reads_are_invisible_to_other_projects() {
    let (local, alpha, beta) = scoped_repo_trio().await;
    alpha
        .create_ticket(&d3_ticket("shared-ticket"))
        .await
        .unwrap();
    alpha
        .insert_trigger(&d3_trigger("shared-trigger"))
        .await
        .unwrap();
    alpha
        .save_retrospective(&d3_retrospective("shared-ticket"))
        .await
        .unwrap();

    // proj-alpha sees exactly its own records, stamped with its project key.
    assert!(alpha.get_ticket("shared-ticket").await.unwrap().is_some());
    assert_eq!(alpha.list_open_tickets().await.unwrap().len(), 1);
    assert_eq!(alpha.list_triggers(10).await.unwrap().len(), 1);
    let retrospective = alpha
        .retrospective_for_ticket("shared-ticket")
        .await
        .unwrap()
        .expect("alpha retrospective");
    assert_eq!(retrospective.project, "proj-alpha");
    assert_eq!(retrospective.workspace, "local");
    assert_eq!(alpha.list_retrospectives(10, None).await.unwrap().len(), 1);

    // proj-beta — and the installation-local scope — see none of them, even
    // under the same logical ids.
    for other in [&beta, &local] {
        assert!(other.get_ticket("shared-ticket").await.unwrap().is_none());
        assert!(other.list_open_tickets().await.unwrap().is_empty());
        assert!(other.list_triggers(10).await.unwrap().is_empty());
        assert!(other
            .retrospective_for_ticket("shared-ticket")
            .await
            .unwrap()
            .is_none());
        assert!(other
            .list_retrospectives(10, None)
            .await
            .unwrap()
            .is_empty());
    }
}

/// Records written without an explicit project land in the `local`
/// compatibility scope: every `superagent_*` table's row carries
/// `workspace = "local"`, `project = "local"` (plus the derived `scope_id`),
/// and a project-scoped repository never reads them.
#[tokio::test]
async fn every_unscoped_record_lands_in_the_local_compatibility_scope() {
    use crate::durable_store::DurableStore;
    use crate::effects::Effects;
    use crate::storage::repository::{
        DecisionRecord, ShadowAuditRecord, TicketApproval, TicketAuthorityRecord, WorkerInputRecord,
    };
    let (local, _alpha, beta) = scoped_repo_trio().await;
    let now = chrono::Utc::now().to_rfc3339();

    // One probe row per superagent_* table, written through the repository
    // paths that exist (the unscoped `local` repo), plus the durability
    // spine's effect queue and receipt rows.
    local
        .upsert_source(&crate::domain::model::Source {
            id: "d3-source".into(),
            kind: crate::domain::model::SourceKind::Webhook,
            name: "D3 probe source".into(),
            enabled: true,
            config: serde_json::json!({}),
            bot_identities: Vec::new(),
            read_cursor: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    local
        .get_or_create_thread("d3-source", "external", Some("D3 thread".into()))
        .await
        .unwrap();
    local
        .insert_trigger(&d3_trigger("d3-trigger"))
        .await
        .unwrap();
    local
        .save_policy(&crate::domain::policy::Policy::default())
        .await
        .unwrap();
    local.create_ticket(&d3_ticket("d3-ticket")).await.unwrap();
    local
        .create_assignment(&crate::domain::model::Assignment {
            id: "d3-assignment".into(),
            ticket_id: "d3-ticket".into(),
            worker_session_id: "session".into(),
            worker_role: "worker".into(),
            status: crate::domain::model::AssignmentStatus::Pending,
            interrupted: false,
            started_at: chrono::Utc::now(),
            completed_at: None,
            latest_report: None,
        })
        .await
        .unwrap();
    local
        .add_subscription("d3-ticket", "d3-thread", false)
        .await
        .unwrap();
    local
        .enqueue_outbox(&crate::domain::model::OutboxItem {
            id: "d3-outbox".into(),
            ticket_id: Some("d3-ticket".into()),
            source_id: "d3-source".into(),
            channel_address: "#d3".into(),
            content: serde_json::json!({"text": "probe"}),
            attempts: 0,
            next_attempt_at: chrono::Utc::now(),
            delivered_at: None,
            receipt: None,
            last_error: None,
        })
        .await
        .unwrap();
    let store = DurableStore::new(local.engine().clone());
    // The receipt extension columns (`destination`, `receipt_id`, `purpose`,
    // `seq`) live in the spine DDL, not the base schema — apply it before the
    // spine writes, exactly like a deployment does.
    store.apply_schema().await.expect("spine schema");
    Effects::new(store.clone())
        .enqueue("d3-kind", "d3-effect", serde_json::json!({"probe": true}))
        .await
        .unwrap();
    let (receipt_row, created) = store
        .insert_receipt_first_wins(&crate::receipts::OutboxReceipt {
            id: "d3-receipt".into(),
            ticket_id: "d3-ticket".into(),
            destination: "#d3".into(),
            purpose: "ack".into(),
            status: crate::receipts::ReceiptStatus::Pending,
            seq: 0,
            attempts: 0,
            drop_reason: None,
        })
        .await
        .unwrap();
    assert!(created, "the probe receipt is the first writer");
    assert_eq!(receipt_row.id, "d3-receipt");
    local
        .save_retrospective(&d3_retrospective("d3-ticket"))
        .await
        .unwrap();
    local
        .save_shadow_audit(&ShadowAuditRecord {
            id: crate::ids::key(&["shadow-audit", "d3-decision", "d3-rule"]),
            decision_id: "d3-decision".into(),
            rule_id: "d3-rule".into(),
            would_accept: true,
            evaluated_at: now.clone(),
            ticket_title: None,
            scope_summary: None,
            precision_signals: crate::shadow::PrecisionSignals::default(),
        })
        .await
        .unwrap();
    local
        .save_ticket_approval(&TicketApproval {
            id: crate::ids::key(&["ticket-approval", "d3-ticket"]),
            ticket_id: "d3-ticket".into(),
            capability: "scm.merge".into(),
            requested_by: "worker".into(),
            reason: "probe".into(),
            requested_at: now.clone(),
            resolved: false,
            approval: None,
        })
        .await
        .unwrap();
    local
        .save_ticket_authority(&TicketAuthorityRecord {
            id: crate::ids::key(&["ticket-authority", "d3-ticket"]),
            ticket_id: "d3-ticket".into(),
            mandate: Default::default(),
            rule_instructions: vec![],
            at: now.clone(),
        })
        .await
        .unwrap();
    local
        .save_worker_input(&WorkerInputRecord {
            id: "d3-input".into(),
            ticket_id: "d3-ticket".into(),
            event: "note".into(),
            text: "hello".into(),
            is_human: true,
            at: now.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    local
        .save_decision(&DecisionRecord {
            id: "d3-decision".into(),
            trigger_id: "d3-trigger".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    // The runtime binding has no cheap repository path (it requires a sealed
    // authority and an active assignment); its probe row is written directly
    // and omits the scope columns on purpose, exercising the schema's
    // `DEFAULT 'local'` clause.
    local
        .engine()
        .execute_with(
            "CREATE superagent_runtime_binding:d3_binding CONTENT $record;",
            vec![(
                "record",
                phoenix_storage_surrealdb::engine::value(serde_json::json!({
                    "ticket_id": "d3-ticket",
                    "assignment_id": "d3-assignment",
                    "thread_id": "d3-thread",
                    "run_id": "d3-run",
                    "scope": {},
                    "policy_version": "v1",
                    "at": now,
                })),
            )],
        )
        .await
        .unwrap();

    // Every row carries the local compatibility keys on its physical columns.
    #[derive(serde::Deserialize)]
    struct D3Stamp {
        #[serde(default)]
        workspace: String,
        #[serde(default)]
        project: String,
        #[serde(default)]
        scope_id: String,
    }
    for table in [
        "superagent_source",
        "superagent_thread",
        "superagent_trigger",
        "superagent_policy",
        "superagent_ticket",
        "superagent_assignment",
        "superagent_outbox",
        "superagent_subscription",
        "superagent_effect",
        "superagent_retrospective",
        "superagent_shadow_audit",
        "superagent_ticket_approval",
        "superagent_ticket_authority",
        "superagent_worker_input",
        "superagent_decision",
        "superagent_runtime_binding",
    ] {
        let statement = format!("SELECT workspace, project, scope_id FROM {table};");
        let rows: Vec<surrealdb::types::Value> = local
            .engine()
            .query_with(&statement, vec![])
            .await
            .unwrap_or_else(|error| panic!("stamp read failed for {table}: {error}"));
        assert!(!rows.is_empty(), "{table} has no probe row");
        for row in rows {
            let stamp: D3Stamp = serde_json::from_value(row.into_json_value())
                .unwrap_or_else(|error| panic!("{table}: {error}"));
            assert_eq!(
                (
                    stamp.workspace.as_str(),
                    stamp.project.as_str(),
                    stamp.scope_id.as_str()
                ),
                ("local", "local", "local"),
                "{table} row is not stamped with the compatibility scope"
            );
        }
    }

    // And a project-scoped repository reads none of the unscoped records.
    assert!(beta.get_ticket("d3-ticket").await.unwrap().is_none());
    assert!(beta.list_open_tickets().await.unwrap().is_empty());
    assert!(beta
        .retrospective_for_ticket("d3-ticket")
        .await
        .unwrap()
        .is_none());
}

/// The schema is a migration, not a bootstrap: applying the superagent DDL
/// and the durability spine's DDL a second time is a no-op and the
/// twice-applied schema still serves scoped writes and reads.
#[tokio::test]
async fn superagent_schema_applies_twice_and_stays_idempotent() {
    let (_local, alpha, _beta) = scoped_repo_trio().await;
    alpha
        .initialize_schema()
        .await
        .expect("second application of the superagent schema");
    let store = crate::durable_store::DurableStore::new(alpha.engine().clone());
    store
        .apply_schema()
        .await
        .expect("first application of the spine schema");
    store
        .apply_schema()
        .await
        .expect("second application of the spine schema");

    // The twice-applied schema still serves project-scoped traffic.
    alpha
        .create_ticket(&d3_ticket("post-migration"))
        .await
        .unwrap();
    assert!(alpha.get_ticket("post-migration").await.unwrap().is_some());
    alpha
        .save_retrospective(&d3_retrospective("post-migration"))
        .await
        .unwrap();
    assert_eq!(
        alpha
            .retrospective_for_ticket("post-migration")
            .await
            .unwrap()
            .expect("post-migration retrospective")
            .project,
        "proj-alpha"
    );
    assert_eq!(alpha.list_open_tickets().await.unwrap().len(), 1);
}
