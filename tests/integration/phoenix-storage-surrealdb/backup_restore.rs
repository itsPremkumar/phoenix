//! Backup and restore rehearsal against the isolated external SurrealDB test
//! store.
//!
//! The original version of this file opened its own `surrealkv://` datastore
//! through `SurrealEndpoint::Local` and restored into a second local path.
//! Phoenix is external-server-only now: tests run against the store started by
//! `powershell/tests/Run-IsolatedDbTests.ps1`, and a restore must target the
//! same namespace/database identity recorded in the manifest. The rehearsal
//! therefore backs up one isolated database, drops it, and restores it in
//! place; assertions tied to the removed "separate target datastore" model are
//! re-expressed against the database identity on the shared server.

use std::collections::BTreeMap;
use std::io::Write;

use phoenix_core::{EventId, MessageId, RunId, RunState, ThreadId};
use phoenix_storage_surrealdb::backup::{
    restore_backup, verify_backup, write_backup, BackupManifest, MANIFEST_NAME, MANIFEST_VERSION,
    SNAPSHOT_NAME,
};
use phoenix_storage_surrealdb::{
    EventRow, MemoryRow, MessageRow, SurrealConfig, SurrealEngine, SurrealRepositories, UsageRecord,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn configuration() -> SurrealConfig {
    SurrealConfig::isolated_for_tests().expect("the isolated SurrealDB test store is configured")
}

/// Names of the databases that currently exist in the test namespace.
async fn database_names(engine: &SurrealEngine) -> Vec<String> {
    let info: surrealdb::types::Value = engine
        .db()
        .query("INFO FOR NS;")
        .await
        .unwrap()
        .check()
        .unwrap()
        .take(0)
        .unwrap();
    let json = info.into_json_value();
    json.get("databases")
        .and_then(Value::as_object)
        .map(|databases| databases.keys().cloned().collect())
        .unwrap_or_default()
}

fn canonical(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let ordered: BTreeMap<_, _> = object
                .into_iter()
                .map(|(key, value)| (key, canonical(value)))
                .collect();
            Value::Object(ordered.into_iter().collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical).collect()),
        other => other,
    }
}

async fn query_value(engine: &SurrealEngine, statement: &str) -> Value {
    let value: surrealdb::types::Value = engine
        .db()
        .query(statement)
        .await
        .unwrap()
        .check()
        .unwrap()
        .take(0)
        .unwrap();
    canonical(value.into_json_value())
}

async fn logical_snapshot(engine: &SurrealEngine) -> Value {
    // Engine bookkeeping is written when a database is opened, so a restore
    // target legitimately has a checkpoint row its source snapshot lacks.
    const INTERNAL_TABLES: &[&str] = &["engine_checkpoint"];
    let schema = query_value(engine, "INFO FOR DB;").await;
    let table_names = schema["tables"].as_object().unwrap();
    let mut tables = BTreeMap::new();
    for name in table_names
        .keys()
        .filter(|name| !INTERNAL_TABLES.contains(&name.as_str()))
    {
        let records: surrealdb::types::Value = engine
            .db()
            .query("SELECT * FROM type::table($table) ORDER BY id;")
            .bind(("table", name.clone()))
            .await
            .unwrap()
            .check()
            .unwrap()
            .take(0)
            .unwrap();
        tables.insert(name.clone(), canonical(records.into_json_value()));
    }
    let indexes = json!({
        "thread": query_value(engine, "INFO FOR TABLE thread;").await,
        "run_event": query_value(engine, "INFO FOR TABLE run_event;").await,
        "memory_item": query_value(engine, "INFO FOR TABLE memory_item;").await,
    });
    canonical(json!({ "schema": schema, "tables": tables, "table_details": indexes }))
}

fn digest(value: &Value) -> String {
    hex::encode(Sha256::digest(serde_json::to_vec(value).unwrap()))
}

/// Paths where two JSON documents differ, for an actionable assertion message.
fn differing_paths(left: &Value, right: &Value, path: &str, out: &mut Vec<String>) {
    if out.len() >= 10 {
        return;
    }
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            let keys: std::collections::BTreeSet<&String> =
                left.keys().chain(right.keys()).collect();
            for key in keys {
                let next = format!("{path}.{key}");
                match (left.get(key), right.get(key)) {
                    (Some(left), Some(right)) => differing_paths(left, right, &next, out),
                    (left, right) => out.push(format!("{next}: {left:?} vs {right:?}")),
                }
            }
        }
        (Value::Array(left), Value::Array(right)) if left.len() == right.len() => {
            for (index, (left, right)) in left.iter().zip(right).enumerate() {
                differing_paths(left, right, &format!("{path}[{index}]"), out);
            }
        }
        _ if left != right => out.push(format!("{path}: {left} vs {right}")),
        _ => {}
    }
}

struct Fixture {
    root: tempfile::TempDir,
    source_config: SurrealConfig,
    repositories: SurrealRepositories,
    thread: ThreadId,
    run: RunId,
    child: RunId,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("phoenix-restore-rehearsal-")
            .tempdir()
            .unwrap();
        let source_config = configuration();
        let repositories = SurrealRepositories::open(&source_config, "alice")
            .await
            .unwrap();
        let thread = ThreadId::new();
        repositories
            .conversations
            .create_thread(thread, Some("recovery: café / 中文"), Some("fixture"))
            .await
            .unwrap();
        let run = RunId::new();
        repositories
            .runs
            .create_run_with_parent(run, thread, "restore this exact input", None)
            .await
            .unwrap();
        repositories
            .runs
            .transition_state(run, RunState::Ready, None)
            .await
            .unwrap();
        repositories
            .runs
            .transition_state(run, RunState::Running, None)
            .await
            .unwrap();
        let child = RunId::new();
        repositories
            .runs
            .create_run_with_parent(child, thread, "child input", Some(run))
            .await
            .unwrap();
        repositories
            .runs
            .append_event(&event(run, "before export"))
            .await
            .unwrap();
        let usage = UsageRecord {
            id: "backup_fixture_usage".into(),
            ts: chrono::Utc::now().to_rfc3339(),
            provider: "fixture".into(),
            model: "scripted-no-network".into(),
            run_id: Some(run.to_string()),
            input_tokens: 120,
            output_tokens: 30,
            cached: Some(10),
            reasoning: None,
            cost_micros: Some(150),
            cost_unknown: false,
            latency_ms: 2,
            ok: true,
            error_kind: None,
        };
        repositories
            .usage
            .apply_provider_usage(&usage, 1)
            .await
            .unwrap();
        let alice = repositories.store_for_owner("alice");
        alice
            .insert_message(&MessageRow {
                id: MessageId::new().to_string(),
                thread_id: thread.to_string(),
                role: "user".into(),
                parts: json!([{ "type": "text", "text": "bytes survive: café, 中文, 🦁" }])
                    .to_string(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: Some(run.to_string()),
            })
            .await
            .unwrap();
        for owner in ["alice", "bob"] {
            let store = repositories.store_for_owner(owner);
            let memory = MemoryRow::new(
                format!("backup_{owner}_memory"),
                "semantic",
                "project",
                format!("private fixture for {owner}"),
            );
            store
                .insert_memory_record(&memory, &memory.content)
                .await
                .unwrap();
        }
        Self {
            root,
            source_config,
            repositories,
            thread,
            run,
            child,
        }
    }

    fn backup_directory(&self) -> std::path::PathBuf {
        self.root.path().join("verified backup")
    }
}

fn event(run: RunId, message: &str) -> EventRow {
    EventRow {
        id: EventId::new().to_string(),
        run_id: run.to_string(),
        seq: 0,
        kind: "recovery.fixture".into(),
        severity: "info".into(),
        message: message.into(),
        payload: json!({ "note": message }).to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

#[tokio::test]
async fn persistent_restore_preserves_all_tables_schema_lineage_usage_and_owner_fences() {
    let fixture = Fixture::new().await;
    let before = logical_snapshot(&fixture.repositories.engine).await;
    let cursor_before = fixture
        .repositories
        .runs
        .latest_event_seq(fixture.run)
        .await
        .unwrap();
    assert!(cursor_before > 0);
    let directory = fixture.backup_directory();
    let backup = write_backup(&fixture.repositories.engine, &directory)
        .await
        .unwrap();
    let verified = verify_backup(&directory).unwrap();
    assert_eq!(
        (backup.bytes, &backup.digest),
        (verified.bytes, &verified.digest)
    );
    let manifest: BackupManifest =
        serde_json::from_slice(&std::fs::read(&backup.manifest).unwrap()).unwrap();
    assert_eq!(manifest.namespace, fixture.source_config.namespace);
    assert_eq!(manifest.database, fixture.source_config.database);
    assert_eq!(
        manifest.schema_revision,
        phoenix_storage_surrealdb::schema::SCHEMA_REVISION
    );

    // A restore is only allowed into the manifest's own namespace/database
    // identity, and that database must not already exist, so the backed-up
    // source database is dropped first (the same sequence the wired
    // `backup_restore` test uses).
    fixture
        .repositories
        .engine
        .remove_database(&fixture.source_config.database)
        .await
        .unwrap();
    let restored_engine = restore_backup(&directory, &fixture.source_config)
        .await
        .unwrap();
    let after = logical_snapshot(&restored_engine).await;
    let mut differences = Vec::new();
    differing_paths(&before, &after, "$", &mut differences);
    assert_eq!(
        digest(&before),
        digest(&after),
        "the restored database differs from its source: {differences:?}"
    );
    assert_eq!(
        before, after,
        "the restored database differs from its source: {differences:?}"
    );

    let restored = SurrealRepositories::from_engine(restored_engine, "alice");
    let run = restored.runs.get_run(fixture.run).await.unwrap().unwrap();
    assert_eq!(
        (run.tokens_in, run.tokens_out, run.cost_micros),
        (120, 30, 150)
    );
    assert_eq!(run.model.as_deref(), Some("scripted-no-network"));
    let child = restored.runs.get_run(fixture.child).await.unwrap().unwrap();
    assert_eq!(
        child.parent_run_id.as_deref(),
        Some(fixture.run.to_string().as_str())
    );
    assert_eq!(child.thread_id, fixture.thread.to_string());
    let bob = restored.store_for_owner("bob");
    assert!(bob.get_thread(fixture.thread).await.unwrap().is_none());
    assert!(bob
        .get_memory("backup_alice_memory")
        .await
        .unwrap()
        .is_none());
    assert!(bob.get_memory("backup_bob_memory").await.unwrap().is_some());
    assert!(restored
        .store_for_owner("alice")
        .get_memory("backup_bob_memory")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        restored.runs.latest_event_seq(fixture.run).await.unwrap(),
        cursor_before
    );
    assert_eq!(
        restored
            .runs
            .append_event(&event(fixture.run, "after restore"))
            .await
            .unwrap(),
        cursor_before + 1
    );
    assert_eq!(
        restored.runs.latest_event_seq(fixture.run).await.unwrap(),
        cursor_before + 1
    );
}

#[tokio::test]
async fn a_corrupt_export_is_refused_before_creating_a_restore_target() {
    let fixture = Fixture::new().await;
    let directory = fixture.backup_directory();
    let backup = write_backup(&fixture.repositories.engine, &directory)
        .await
        .unwrap();
    let corrupt = fixture.root.path().join("corrupt copy");
    std::fs::create_dir(&corrupt).unwrap();
    std::fs::copy(&backup.snapshot, corrupt.join(SNAPSHOT_NAME)).unwrap();
    std::fs::copy(&backup.manifest, corrupt.join(MANIFEST_NAME)).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(corrupt.join(SNAPSHOT_NAME))
        .unwrap()
        .write_all(b"corruption")
        .unwrap();
    let target = configuration();
    assert!(restore_backup(&corrupt, &target).await.is_err());
    // The verification failure must happen before the target database is
    // reserved: the target identity is still absent from the namespace.
    assert!(!database_names(&fixture.repositories.engine)
        .await
        .contains(&target.database));
    assert_eq!(verify_backup(&directory).unwrap().digest, backup.digest);
    assert!(fixture
        .repositories
        .runs
        .get_run(fixture.run)
        .await
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn a_valid_backup_cannot_overwrite_the_source_or_an_existing_empty_target() {
    let fixture = Fixture::new().await;
    let directory = fixture.backup_directory();
    write_backup(&fixture.repositories.engine, &directory)
        .await
        .unwrap();
    let before = logical_snapshot(&fixture.repositories.engine).await;
    assert!(restore_backup(&directory, &fixture.source_config)
        .await
        .is_err());
    assert_eq!(before, logical_snapshot(&fixture.repositories.engine).await);

    // The equivalent of the old "existing empty directory" target: a database
    // with the right identity that already exists must be refused too.
    fixture
        .repositories
        .engine
        .remove_database(&fixture.source_config.database)
        .await
        .unwrap();
    let empty_target = SurrealEngine::create_restore_target(&fixture.source_config)
        .await
        .unwrap();
    assert!(restore_backup(&directory, &fixture.source_config)
        .await
        .is_err());
    // The target is opened without migrations, so `SELECT` from any table
    // fails on the schema-less database; an empty table listing proves the
    // refused restore wrote nothing.
    let info: Vec<serde_json::Value> = empty_target.query("INFO FOR DB;").await.unwrap();
    let tables = info
        .first()
        .and_then(|info| info.get("tables"))
        .and_then(serde_json::Value::as_object)
        .expect("the target database info lists its tables");
    assert!(tables.is_empty(), "the existing target must stay untouched");
}

#[tokio::test]
async fn a_checksummed_invalid_dump_leaves_an_isolated_non_reusable_destination() {
    let root = tempfile::Builder::new()
        .prefix("phoenix-invalid-restore-")
        .tempdir()
        .unwrap();
    let directory = root.path().join("invalid dump");
    std::fs::create_dir(&directory).unwrap();
    let data = b"this is not a SurrealDB export;";
    std::fs::write(directory.join(SNAPSHOT_NAME), data).unwrap();
    let target = configuration();
    let manifest = BackupManifest {
        version: MANIFEST_VERSION,
        snapshot: SNAPSHOT_NAME.into(),
        namespace: target.namespace.clone(),
        database: target.database.clone(),
        owner: phoenix_storage_surrealdb::engine::configured_owner(),
        schema_revision: phoenix_storage_surrealdb::schema::SCHEMA_REVISION,
        bytes: data.len() as u64,
        checksum: hex::encode(Sha256::digest(data)),
        created_at: chrono::Utc::now().to_rfc3339(),
        row_counts: Default::default(),
    };
    std::fs::write(
        directory.join(MANIFEST_NAME),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    verify_backup(&directory).unwrap();
    assert!(restore_backup(&directory, &target).await.is_err());
    let second = restore_backup(&directory, &target)
        .await
        .err()
        .unwrap()
        .to_string();
    assert!(
        second.contains("restore requires a new database name"),
        "{second}"
    );
}
