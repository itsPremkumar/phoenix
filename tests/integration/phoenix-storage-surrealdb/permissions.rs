//! Permission posture and cross-owner isolation of the boot schema.
//!
//! Phoenix has no SurrealDB record-access user: the application signs in as
//! root, which bypasses table permissions, and `$auth.owner` is never bound.
//! Isolation is enforced by the owner-scoped repositories, which bind the
//! configured owner in their queries. These tests assert both properties:
//!
//! 1. the schema metadata carries no implicit or explicit FULL default;
//! 2. a repository scoped to one owner never returns or mutates another
//!    owner's rows.
//!
//! Requires the isolated external store: `PHOENIX_TEST_SURREAL_ENDPOINT`
//! plus optional `PHOENIX_SURREAL_USERNAME`/`PHOENIX_SURREAL_PASSWORD`. Run it
//! through `powershell/tests/Run-IsolatedDbTests.ps1`; a missing endpoint is a
//! hard failure, never a skip.

use std::error::Error;

use phoenix_core::{GoalId, MessageId, RunId, RunState, TaskId, TaskState, ThreadId};
use phoenix_storage_surrealdb::{
    AgentMessageRepository, AgentMessageRow, MemoryRecordFilter, MemoryRecordPatch, MemoryRow,
    MessageRow, ProactiveCandidateDecision, ProactiveCandidateInput, ProjectRow, SessionMessageRow,
    SessionPeerRow, Store, SurrealConfig, SurrealEndpoint, SurrealEngine, SurrealRepositories,
    TaskRow,
};
use serde_json::{json, Value};

type TestResult = Result<(), Box<dyn Error>>;

const OWNER_SCOPED_GRANT: &str =
    "PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner";

/// Highest-risk tables from the permission inventory: pairing and invite
/// tokens, the auth signing key, credential hashes, capability grants and the
/// tables that were explicitly `PERMISSIONS FULL`.
const HIGHEST_RISK_TABLES: &[&str] = &[
    "phoenix_peer_pairing",
    "kv",
    "auth_user",
    "auth_session",
    "personal_access_token",
    "phoenix_peer_invite",
    "phoenix_meta",
    "scope_grant",
    "brain_file",
    "brain_proposal",
    "recipe_runs",
];

fn isolated_config() -> Result<SurrealConfig, String> {
    let url = std::env::var("PHOENIX_TEST_SURREAL_ENDPOINT").map_err(|_| {
        "set PHOENIX_TEST_SURREAL_ENDPOINT to the isolated external SurrealDB ws:// endpoint"
            .to_string()
    })?;
    Ok(SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url },
        // A unique namespace keeps parallel sessions on the shared test store
        // from reading or overwriting each other's schema.
        namespace: format!("phoenix_permissions_{}", uuid::Uuid::new_v4().simple()),
        database: "test".to_string(),
        username: std::env::var("PHOENIX_SURREAL_USERNAME").ok(),
        password: std::env::var("PHOENIX_SURREAL_PASSWORD").ok(),
        tuning: Default::default(),
    })
}

async fn query_one(engine: &SurrealEngine, statement: &str) -> Result<Value, Box<dyn Error>> {
    let value: surrealdb::types::Value = engine.db().query(statement).await?.check()?.take(0)?;
    Ok(value.into_json_value())
}

fn table_definition<'a>(
    tables: &'a serde_json::Map<String, Value>,
    table: &str,
) -> Result<&'a str, String> {
    tables
        .get(table)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("table `{table}` is missing from INFO FOR DB"))
}

/// No table may keep SurrealDB's implicit default or an explicit FULL grant:
/// each one is either deny-by-default or the reviewed owner predicate.
async fn assert_permission_posture(engine: &SurrealEngine) -> TestResult {
    let info = query_one(engine, "INFO FOR DB;").await?;
    let Some(tables) = info.get("tables").and_then(Value::as_object) else {
        return Err("INFO FOR DB returned no tables object".into());
    };
    assert!(!tables.is_empty(), "the boot schema defined no tables");

    let mut owner_scoped = 0usize;
    for (table, definition) in tables {
        let Some(definition) = definition.as_str() else {
            return Err(format!("table `{table}` has no textual definition").into());
        };
        assert!(
            !definition.contains("PERMISSIONS FULL"),
            "table `{table}` keeps FULL access: {definition}"
        );
        if definition.contains(OWNER_SCOPED_GRANT) {
            owner_scoped += 1;
        } else {
            assert!(
                definition.contains("PERMISSIONS NONE"),
                "table `{table}` has no explicit permission posture: {definition}"
            );
        }
    }
    assert_eq!(
        owner_scoped, 20,
        "exactly the reviewed owner predicates may stay owner scoped"
    );

    for table in HIGHEST_RISK_TABLES {
        let definition = table_definition(tables, table)?;
        assert!(
            definition.contains("PERMISSIONS NONE"),
            "highest-risk table `{table}` is not deny-by-default: {definition}"
        );
    }

    // 0099 silently changed two changefeeds; 0109 restores the pre-0099
    // values. The pinned SurrealDB normalizes durations (`1w` = 7d,
    // `4w2d` = 30d), so the assertions use the normalized spelling.
    let memory_item = table_definition(tables, "memory_item")?;
    assert!(
        memory_item.contains("CHANGEFEED 1w"),
        "memory_item must keep its original 7d changefeed, not 0099's 30d: {memory_item}"
    );
    let project = table_definition(tables, "project")?;
    assert!(
        project.contains("CHANGEFEED 4w2d"),
        "project must keep the 30d changefeed 0099 dropped: {project}"
    );
    Ok(())
}

#[tokio::test]
async fn no_table_keeps_an_implicit_or_explicit_full_default() -> TestResult {
    let config = isolated_config()?;
    let engine = SurrealEngine::open(&config).await?;
    assert_permission_posture(&engine).await?;
    engine.remove_database(&config.database).await?;
    Ok(())
}

fn message(thread: ThreadId, run: Option<RunId>, body: &str) -> MessageRow {
    MessageRow {
        id: MessageId::new().to_string(),
        thread_id: thread.to_string(),
        role: "user".into(),
        parts: body.into(),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        run_id: run.map(|run| run.to_string()),
    }
}

async fn assert_thread_run_message_isolation(alice: &Store, bob: &Store) -> TestResult {
    let thread = ThreadId::new();
    alice
        .create_thread(thread, Some("alice thread"), None)
        .await?;
    let run = RunId::new();
    alice.create_run(run, thread, "alice input").await?;
    alice
        .insert_message(&message(thread, Some(run), "alice message"))
        .await?;

    assert!(
        bob.list_threads(100)
            .await?
            .iter()
            .all(|row| row.id != thread.to_string()),
        "bob listed alice's thread"
    );
    assert!(
        bob.list_messages(thread, 100).await?.is_empty(),
        "bob read alice's messages"
    );
    assert!(bob.get_run(run).await?.is_none(), "bob read alice's run");
    assert!(
        bob.list_runs(100)
            .await?
            .iter()
            .all(|row| row.id != run.to_string()),
        "bob listed alice's run"
    );

    let forged = bob
        .insert_message(&message(thread, Some(run), "bob forged"))
        .await;
    assert!(
        forged.is_err(),
        "bob appended a message to alice's thread: {forged:?}"
    );
    assert_eq!(
        alice.list_messages(thread, 100).await?.len(),
        1,
        "alice's transcript changed"
    );

    let Some(before) = alice.get_run(run).await? else {
        return Err("alice's run disappeared".into());
    };
    let mutation = bob.update_run_state(run, RunState::Cancelled).await;
    let Some(after) = alice.get_run(run).await? else {
        return Err("alice's run disappeared after bob's update".into());
    };
    assert_eq!(
        after.state, before.state,
        "bob mutated alice's run ({mutation:?})"
    );
    assert!(
        !bob.delete_thread(thread).await?,
        "bob deleted alice's thread"
    );
    assert!(
        alice.get_thread(thread).await?.is_some(),
        "alice's thread disappeared"
    );

    // The same holds in the other direction.
    let bob_thread = ThreadId::new();
    bob.create_thread(bob_thread, Some("bob thread"), None)
        .await?;
    bob.insert_message(&message(bob_thread, None, "bob message"))
        .await?;
    assert!(
        alice.list_messages(bob_thread, 100).await?.is_empty(),
        "alice read bob's messages"
    );
    assert!(
        alice
            .list_threads(100)
            .await?
            .iter()
            .all(|row| row.id != bob_thread.to_string()),
        "alice listed bob's thread"
    );
    assert!(
        !alice.delete_thread(bob_thread).await?,
        "alice deleted bob's thread"
    );
    Ok(())
}

fn task(id: TaskId, title: &str) -> TaskRow {
    TaskRow {
        id: id.to_string(),
        goal_id: GoalId::new().to_string(),
        title: title.into(),
        state: TaskState::Pending.as_str().into(),
        max_attempts: 1,
        board_id: "default".into(),
        column_id: "todo".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        ..TaskRow::default()
    }
}

async fn assert_task_isolation(alice: &Store, bob: &Store) -> TestResult {
    let id = TaskId::new();
    alice.insert_task(&task(id, "alice task")).await?;
    assert!(
        bob.list_tasks(100)
            .await?
            .iter()
            .all(|row| row.id != id.to_string()),
        "bob listed alice's task"
    );
    assert!(bob.get_task(id).await?.is_none(), "bob read alice's task");

    let mutation = bob.update_task_state(id, TaskState::Ready).await;
    let Some(after) = alice.get_task(id).await? else {
        return Err("alice's task disappeared".into());
    };
    assert_eq!(
        after.state,
        TaskState::Pending.as_str(),
        "bob mutated alice's task ({mutation:?})"
    );

    let bob_id = TaskId::new();
    bob.insert_task(&task(bob_id, "bob task")).await?;
    assert!(
        alice
            .list_tasks(100)
            .await?
            .iter()
            .all(|row| row.id != bob_id.to_string()),
        "alice listed bob's task"
    );
    Ok(())
}

fn project(id: &str, name: &str) -> ProjectRow {
    ProjectRow {
        id: id.into(),
        name: name.into(),
        description: None,
        constitution: String::new(),
        phase: "discovery".into(),
        state: "active".into(),
        owner_id: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
        company_id: None,
        folder: None,
        presentation: None,
    }
}

async fn assert_project_isolation(alice: &Store, bob: &Store) -> TestResult {
    let id = format!("project-{}", uuid::Uuid::new_v4().simple());
    alice.insert_project(&project(&id, "alice project")).await?;
    assert!(
        bob.list_projects(100).await?.iter().all(|row| row.id != id),
        "bob listed alice's project"
    );
    assert!(
        bob.get_project(&id).await?.is_none(),
        "bob read alice's project"
    );
    assert!(
        !bob.update_project(&id, Some("bob was here"), None, None, None, None)
            .await?,
        "bob updated alice's project"
    );
    let Some(after) = alice.get_project(&id).await? else {
        return Err("alice's project disappeared".into());
    };
    assert_eq!(after.name, "alice project", "bob renamed alice's project");

    let bob_id = format!("project-{}", uuid::Uuid::new_v4().simple());
    bob.insert_project(&project(&bob_id, "bob project")).await?;
    assert!(
        alice
            .list_projects(100)
            .await?
            .iter()
            .all(|row| row.id != bob_id),
        "alice listed bob's project"
    );
    Ok(())
}

async fn assert_memory_record_isolation(alice: &Store, bob: &Store) -> TestResult {
    let filter = MemoryRecordFilter::default();
    let id = format!("mem-{}", uuid::Uuid::new_v4().simple());
    alice
        .insert_memory_record(
            &MemoryRow::new(&id, "semantic", "workspace", "alice memory"),
            "alice memory",
        )
        .await?;
    assert!(
        bob.list_memory_records(&filter, 100)
            .await?
            .iter()
            .all(|row| row.id != id),
        "bob listed alice's memory record"
    );
    assert!(
        alice
            .list_memory_records(&filter, 100)
            .await?
            .iter()
            .any(|row| row.id == id),
        "alice cannot read her own memory record"
    );

    let patch = MemoryRecordPatch {
        content: Some("bob was here".into()),
        ..Default::default()
    };
    assert!(
        !bob.update_memory_record(&id, &patch).await?,
        "bob updated alice's memory record"
    );
    let rows = alice.list_memory_records(&filter, 100).await?;
    let Some(row) = rows.iter().find(|row| row.id == id) else {
        return Err("alice's memory record disappeared".into());
    };
    assert_eq!(
        row.content, "alice memory",
        "bob changed alice's memory content"
    );

    let bob_id = format!("mem-{}", uuid::Uuid::new_v4().simple());
    bob.insert_memory_record(
        &MemoryRow::new(&bob_id, "semantic", "workspace", "bob memory"),
        "bob memory",
    )
    .await?;
    assert!(
        alice
            .list_memory_records(&filter, 100)
            .await?
            .iter()
            .all(|row| row.id != bob_id),
        "alice listed bob's memory record"
    );
    Ok(())
}

fn agent_message(content: &str) -> AgentMessageRow {
    AgentMessageRow {
        id: format!("agent-{}", uuid::Uuid::new_v4().simple()),
        swarm_id: None,
        topic: None,
        from_bot: "phoenix-bot".into(),
        to_bot: None,
        kind: "note".into(),
        content: content.into(),
        payload: "{}".into(),
        correlation_id: None,
        group_id: None,
        reply_to: None,
        pinned: false,
        status: "unread".into(),
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

async fn assert_agent_message_isolation(alice: &Store, bob: &Store) -> TestResult {
    let sent = alice.insert_owner_message(&agent_message("alice")).await?;
    assert!(
        alice
            .list_owner_messages(None, None, 100)
            .await?
            .iter()
            .any(|row| row.id == sent.id),
        "alice cannot read her own agent message"
    );
    assert!(
        bob.list_owner_messages(None, None, 100)
            .await?
            .iter()
            .all(|row| row.id != sent.id),
        "bob listed alice's agent message"
    );

    let bob_sent = bob.insert_owner_message(&agent_message("bob")).await?;
    assert!(
        alice
            .list_owner_messages(None, None, 100)
            .await?
            .iter()
            .all(|row| row.id != bob_sent.id),
        "alice listed bob's agent message"
    );

    // Mutations as the other owner: every one of them is owner-scoped, so
    // none may reach alice's message.
    assert!(
        bob.get_owner_message(&sent.id).await?.is_none(),
        "bob read alice's agent message by id"
    );
    let mut forged = sent.clone();
    forged.content = "bob was here".into();
    forged.status = "acked".into();
    assert!(
        !bob.replace_owner_message(&forged).await?,
        "bob replaced alice's agent message"
    );
    let read = bob.mark_agent_message_read(&sent.id, "phoenix-bot").await;
    assert!(
        read.is_err(),
        "bob marked alice's agent message read: {read:?}"
    );
    let acked = bob.ack_agent_message(&sent.id, "phoenix-bot").await;
    assert!(acked.is_err(), "bob acked alice's agent message: {acked:?}");
    assert!(
        !bob.delete_owner_message(&sent.id).await?,
        "bob deleted alice's agent message"
    );

    let Some(after) = alice.get_owner_message(&sent.id).await? else {
        return Err("alice's agent message disappeared".into());
    };
    assert_eq!(after.content, "alice", "bob changed alice's message");
    assert_eq!(after.status, "unread", "bob changed alice's message status");
    assert!(after.read_at.is_none(), "bob marked alice's message read");
    assert!(after.acked_at.is_none(), "bob acked alice's message");
    Ok(())
}

fn session_peer(id: &str, session: &str) -> SessionPeerRow {
    SessionPeerRow {
        id: id.into(),
        session_id: session.into(),
        name: id.into(),
        working_directory: None,
        machine_id: "test-machine".into(),
        mode: "default".into(),
        status: "idle".into(),
        inbox_bound: true,
        last_seen_at: String::new(),
        created_at: String::new(),
    }
}

fn session_message(id: &str, to: &str, body: &str) -> SessionMessageRow {
    SessionMessageRow {
        id: id.into(),
        from_session_id: "sender".into(),
        to_session_id: to.into(),
        from_name: "sender".into(),
        to_name: "recipient".into(),
        body: body.into(),
        status: "delivered".into(),
        reason: None,
        sender_machine: "test-machine".into(),
        created_at: chrono::Utc::now().to_rfc3339(),
        expires_at: None,
        read_at: None,
    }
}

/// `Store::scoped_to` goes through `SurrealRepositories::scoped_to`, so a
/// repository that is cloned instead of re-scoped keeps serving the original
/// owner. Cross-session is exercised directly on that exact path.
async fn assert_cross_session_isolation(repositories: &SurrealRepositories) -> TestResult {
    let alice = repositories.scoped_to("alice").cross_session.clone();
    let bob = repositories.scoped_to("bob").cross_session.clone();

    bob.register_session_peer(&session_peer("bob-peer", "bob-session"))
        .await?;
    assert!(
        alice
            .list_session_peers(false)
            .await?
            .iter()
            .all(|row| row.id != "bob-peer"),
        "alice sees bob's session peer"
    );
    assert!(
        bob.list_session_peers(false)
            .await?
            .iter()
            .any(|row| row.id == "bob-peer"),
        "bob cannot see his own session peer"
    );

    alice
        .register_session_peer(&session_peer("alice-peer", "alice-session"))
        .await?;
    assert!(
        bob.list_session_peers(false)
            .await?
            .iter()
            .all(|row| row.id != "alice-peer"),
        "bob sees alice's session peer"
    );

    bob.insert_session_message(&session_message("bob-message", "bob-inbox", "bob body"))
        .await?;
    assert!(
        alice
            .list_session_messages("bob-inbox", 50)
            .await?
            .is_empty(),
        "alice reads bob's session messages"
    );
    assert_eq!(
        bob.list_session_messages("bob-inbox", 50).await?.len(),
        1,
        "bob cannot read his own session message"
    );

    alice
        .insert_session_message(&session_message(
            "alice-message",
            "alice-inbox",
            "alice body",
        ))
        .await?;
    assert!(
        bob.list_session_messages("alice-inbox", 50)
            .await?
            .is_empty(),
        "bob reads alice's session messages"
    );
    Ok(())
}

async fn assert_proactive_candidate_isolation(repositories: &SurrealRepositories) -> TestResult {
    let input = ProactiveCandidateInput {
        owner_id: "alice".into(),
        project_id: None,
        dedup_key: format!("dedup-{}", uuid::Uuid::new_v4().simple()),
        source: "cross_owner_test".into(),
        source_event_id: None,
        title: "alice candidate".into(),
        summary: "cross-owner isolation".into(),
        evidence: json!([{"note": "cross-owner"}]),
        confidence: 0.9,
        urgency: 0.5,
        impact: 0.5,
        risk: 0.1,
        goal_id: None,
        expires_at: None,
    };
    let upsert = repositories.proactive_candidates.upsert(&input).await?;
    let Some(candidate) = upsert.candidate else {
        return Err("the proactive candidate was not stored".into());
    };
    assert!(
        repositories
            .proactive_candidates
            .list("bob", None, None, 100)
            .await?
            .iter()
            .all(|row| row.id != candidate.id),
        "bob listed alice's proactive candidate"
    );
    assert!(
        repositories
            .proactive_candidates
            .get("bob", &candidate.id)
            .await?
            .is_none(),
        "bob read alice's proactive candidate"
    );
    assert!(
        repositories
            .proactive_candidates
            .list("alice", None, None, 100)
            .await?
            .iter()
            .any(|row| row.id == candidate.id),
        "alice cannot list her own proactive candidate"
    );

    let decision = repositories
        .proactive_candidates
        .decide(
            "bob",
            &candidate.id,
            ProactiveCandidateDecision::Dismiss,
            Some("cross-owner"),
            None,
        )
        .await?;
    assert!(
        decision.is_none(),
        "bob decided alice's proactive candidate"
    );
    let still = repositories
        .proactive_candidates
        .get("alice", &candidate.id)
        .await?;
    assert!(
        still.is_some_and(|row| row.status != "dismissed"),
        "bob dismissed alice's proactive candidate"
    );
    Ok(())
}

/// Writes rows as two owners against one isolated store and proves that every
/// owner-scoped read, list and update stays inside the requesting owner.
#[tokio::test]
async fn owner_scoped_repositories_never_expose_another_owners_rows() -> TestResult {
    let config = isolated_config()?;
    let repositories = SurrealRepositories::open(&config, "alice").await?;
    let engine = repositories.engine.clone();
    let alice = repositories.store_for_owner("alice");
    let bob = repositories.store_for_owner("bob");

    assert_thread_run_message_isolation(&alice, &bob).await?;
    assert_task_isolation(&alice, &bob).await?;
    assert_project_isolation(&alice, &bob).await?;
    assert_memory_record_isolation(&alice, &bob).await?;
    assert_agent_message_isolation(&alice, &bob).await?;
    assert_cross_session_isolation(&repositories).await?;
    assert_proactive_candidate_isolation(&repositories).await?;

    // Task 6a's permission posture must stay clean in the same boot.
    assert_permission_posture(&engine).await?;

    engine.remove_database(&config.database).await?;
    Ok(())
}
