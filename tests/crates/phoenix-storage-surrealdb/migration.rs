//! Migration accounting against an actual SQLite source and SurrealDB engine.

use phoenix_storage_surrealdb::{
    migrate_sqlite, SurrealContextWindowRepository, SurrealCoreStore, SurrealEngine,
};
use surrealdb::types::SurrealValue;
use surrealdb::types::{Datetime, RecordId};

#[tokio::test]
async fn unmapped_sqlite_rows_are_archived_and_derived_indexes_are_skipped() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct ArchivedRow {
        source_table: String,
        source_digest: String,
        duplicate_ordinal: i64,
        column_order: Vec<String>,
        sqlite_types: Vec<String>,
        source_values: Vec<surrealdb::types::Value>,
    }

    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE custom_alpha_state (id TEXT PRIMARY KEY, attempt INTEGER, payload BLOB);
             INSERT INTO custom_alpha_state VALUES ('alpha-1', 7, X'00FF10');
             INSERT INTO custom_alpha_state VALUES ('alpha-2', 9, X'01FE20');",
        )
        .expect("create an unmapped application table");
    source
        .execute("CREATE TABLE memory_fts (content TEXT);", [])
        .expect("create a derived full-text table");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("migration inventory completes");

    assert_eq!(report.archived_rows.get("custom_alpha_state"), Some(&2));
    assert_eq!(report.total(), 2);
    assert!(!report
        .skipped
        .iter()
        .any(|(table, _)| table == "custom_alpha_state"));
    assert!(report.skipped.iter().any(|(table, reason)| {
        table == "memory_fts" && reason.contains("rebuilt as the SurrealDB full-text index")
    }));

    let archived: Vec<ArchivedRow> = engine
        .db()
        .select("legacy_row")
        .await
        .expect("read archived rows");
    assert_eq!(archived.len(), 2);
    assert!(archived.iter().all(|row| {
        row.source_table == "custom_alpha_state"
            && row.column_order == ["id", "attempt", "payload"]
            && row.sqlite_types == ["text", "integer", "blob"]
    }));
    assert_ne!(archived[0].source_digest, archived[1].source_digest);
    assert!(archived.iter().all(|row| row.duplicate_ordinal == 0));
    let blobs = archived
        .iter()
        .map(|row| {
            let value =
                serde_json::to_value(&row.source_values[2]).expect("serialized binary value");
            value["Array"]
                .as_array()
                .expect("binary bytes are stored as an array")
                .iter()
                .map(|byte| byte["Number"]["Int"].as_i64().expect("integer byte") as u8)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert!(blobs.contains(&vec![0, 255, 16]));
    assert!(blobs.contains(&vec![1, 254, 32]));
}

#[tokio::test]
async fn the_complete_phoenix_sqlite_schema_is_fully_accounted_for() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("complete-phoenix.sqlite");
    let source_store = phoenix_storage::Store::new(&source_path)
        .expect("create and upgrade the complete Phoenix SQLite schema");
    drop(source_store);

    let source = rusqlite::Connection::open(&source_path).expect("reopen source inventory");
    let source_tables = source
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .expect("prepare source table inventory")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("read source table inventory")
        .collect::<rusqlite::Result<std::collections::BTreeSet<_>>>()
        .expect("collect source table names");
    drop(source);
    assert!(source_tables.len() >= 170);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("migrate the complete Phoenix schema");
    let accounted = report
        .tables
        .iter()
        .cloned()
        .chain(report.skipped.iter().map(|(table, _)| table.clone()))
        .collect::<std::collections::BTreeSet<_>>();
    let unaccounted = source_tables
        .difference(&accounted)
        .cloned()
        .collect::<Vec<_>>();
    assert!(
        unaccounted.is_empty(),
        "unaccounted tables: {unaccounted:?}"
    );
    assert!(report.archived_rows.len() >= 100);

    let source = rusqlite::Connection::open(&source_path).expect("reopen source row counts");
    let mut expected_rows = 0usize;
    for table in &report.tables {
        let quoted = table.replace('"', "\"\"");
        let count = source
            .query_row(&format!("SELECT count(*) FROM \"{quoted}\""), [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("count source rows");
        expected_rows += count as usize;
    }
    assert_eq!(report.total(), expected_rows);
}

#[tokio::test]
async fn identity_records_migrate_as_native_surreal_records_and_links() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedUser {
        record_id: String,
        email_normalized: String,
        password_hash: String,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedSession {
        user_id: surrealdb::types::RecordId,
        token_hash: String,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedPat {
        user_id: surrealdb::types::RecordId,
        token_hash: String,
        scopes: String,
    }

    let directory = tempfile::tempdir().expect("temporary identity migration directory");
    let source_path = directory.path().join("identity.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE users (
                id TEXT PRIMARY KEY, email TEXT NOT NULL, email_normalized TEXT NOT NULL UNIQUE,
                display_name TEXT, password_hash TEXT NOT NULL, roles TEXT NOT NULL,
                status TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
                last_login_at TEXT
             );
             CREATE TABLE sessions (
                id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id),
                token_hash TEXT NOT NULL UNIQUE, created_at TEXT NOT NULL,
                expires_at TEXT NOT NULL, revoked_at TEXT, user_agent TEXT, ip TEXT
             );
             CREATE TABLE personal_access_tokens (
                id TEXT PRIMARY KEY, user_id TEXT NOT NULL REFERENCES users(id),
                name TEXT NOT NULL, token_hash TEXT NOT NULL UNIQUE, scopes TEXT NOT NULL,
                created_at TEXT NOT NULL, expires_at TEXT, last_used_at TEXT, revoked_at TEXT
             );
             INSERT INTO users VALUES ('user-1', 'User@Example.com', 'user@example.com',
                'User', '$argon2id$hash', 'owner', 'active',
                '2026-10-23T10:00:00Z', '2026-10-23T10:00:00Z', NULL);
             INSERT INTO sessions VALUES ('session-1', 'user-1', 'session-hash',
                '2026-10-23T10:01:00Z', '2026-10-24T10:01:00Z', NULL, 'test-agent', NULL);
             INSERT INTO personal_access_tokens VALUES ('pat-1', 'user-1', 'automation',
                'pat-hash', 'threads:read', '2026-10-23T10:02:00Z', NULL, NULL, NULL);",
        )
        .expect("create identity records");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("identity migration succeeds");
    assert_eq!(report.rows.get("users"), Some(&1));
    assert_eq!(report.rows.get("sessions"), Some(&1));
    assert_eq!(report.rows.get("personal_access_tokens"), Some(&1));
    assert!(!report.archived_rows.contains_key("users"));
    assert!(!report.archived_rows.contains_key("sessions"));
    assert!(!report.archived_rows.contains_key("personal_access_tokens"));

    let users: Vec<MigratedUser> = engine.db().select("auth_user").await.expect("read users");
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].record_id, "user-1");
    assert_eq!(users[0].email_normalized, "user@example.com");
    assert_eq!(users[0].password_hash, "$argon2id$hash");

    let sessions: Vec<MigratedSession> = engine
        .db()
        .select("auth_session")
        .await
        .expect("read sessions");
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        sessions[0].user_id,
        surrealdb::types::RecordId::new("auth_user", "user-1")
    );
    assert_eq!(sessions[0].token_hash, "session-hash");

    let tokens: Vec<MigratedPat> = engine
        .db()
        .select("personal_access_token")
        .await
        .expect("read personal access tokens");
    assert_eq!(tokens.len(), 1);
    assert_eq!(
        tokens[0].user_id,
        surrealdb::types::RecordId::new("auth_user", "user-1")
    );
    assert_eq!(tokens[0].token_hash, "pat-hash");
    assert_eq!(tokens[0].scopes, "threads:read");
}

#[tokio::test]
async fn automation_records_migrate_with_typed_booleans_and_job_links() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedAutomation {
        record_id: String,
        enabled: bool,
        keep_after_run: bool,
        spec_json: Option<String>,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedAutomationRun {
        job_id: surrealdb::types::RecordId,
        silent: bool,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedAutomationReceipt {
        job_id: surrealdb::types::RecordId,
        occurrence_at: surrealdb::types::Datetime,
        status: String,
    }

    let directory = tempfile::tempdir().expect("temporary automation migration directory");
    let source_path = directory.path().join("automation.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE automations (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, schedule_json TEXT NOT NULL,
                payload_json TEXT NOT NULL, session_target TEXT NOT NULL, thread_id TEXT,
                enabled INTEGER NOT NULL, keep_after_run INTEGER NOT NULL, tools TEXT NOT NULL,
                model TEXT, delivery TEXT NOT NULL, delivery_url TEXT, owner_id TEXT,
                state_json TEXT NOT NULL, pacing_json TEXT, next_run_at TEXT, last_run_at TEXT,
                last_status TEXT, consecutive_errors INTEGER NOT NULL, created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL, spec_json TEXT
             );
             CREATE TABLE automation_runs (
                id TEXT PRIMARY KEY, job_id TEXT NOT NULL REFERENCES automations(id),
                status TEXT NOT NULL, trigger TEXT NOT NULL, started_at TEXT NOT NULL,
                finished_at TEXT, duration_ms INTEGER, output TEXT, error TEXT,
                silent INTEGER NOT NULL
             );
             CREATE TABLE automation_receipts (
                id TEXT PRIMARY KEY, job_id TEXT NOT NULL REFERENCES automations(id),
                occurrence_at TEXT NOT NULL, status TEXT NOT NULL,
                created_at TEXT NOT NULL, updated_at TEXT NOT NULL
             );
             INSERT INTO automations VALUES ('job-1', 'nightly', '{}', '{\"prompt\":\"summarize\"}',
                'main', NULL, 1, 0, '', NULL, 'none', NULL, 'user-1', '{}', NULL,
                '2026-10-24T02:00:00Z', NULL, NULL, 0,
                '2026-10-23T10:00:00Z', '2026-10-23T10:00:00Z', '{\"version\":1}');
             INSERT INTO automation_runs VALUES ('run-1', 'job-1', 'ok', 'scheduled',
                '2026-10-23T10:01:00Z', NULL, NULL, 'done', NULL, 0);
             INSERT INTO automation_receipts VALUES ('receipt-1', 'job-1',
                '2026-10-24T02:00:00Z', 'completed',
                '2026-10-23T10:01:00Z', '2026-10-23T10:02:00Z');",
        )
        .expect("create automation records");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("automation migration succeeds");
    assert_eq!(report.rows.get("automations"), Some(&1));
    assert_eq!(report.rows.get("automation_runs"), Some(&1));
    assert_eq!(report.rows.get("automation_receipts"), Some(&1));

    let jobs: Vec<MigratedAutomation> = engine
        .db()
        .select("automation")
        .await
        .expect("read automation jobs");
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].record_id, "job-1");
    assert!(jobs[0].enabled);
    assert!(!jobs[0].keep_after_run);
    assert_eq!(jobs[0].spec_json.as_deref(), Some("{\"version\":1}"));

    let runs: Vec<MigratedAutomationRun> = engine
        .db()
        .select("automation_run")
        .await
        .expect("read automation run history");
    assert_eq!(runs.len(), 1);
    assert_eq!(
        runs[0].job_id,
        surrealdb::types::RecordId::new("automation", "job-1")
    );
    assert!(!runs[0].silent);

    let receipts: Vec<MigratedAutomationReceipt> = engine
        .db()
        .select("automation_receipt")
        .await
        .expect("read automation receipts");
    assert_eq!(receipts.len(), 1);
    assert_eq!(
        receipts[0].job_id,
        surrealdb::types::RecordId::new("automation", "job-1")
    );
    assert_eq!(receipts[0].status, "completed");
    assert!(receipts[0].occurrence_at.to_string().contains("2026-10-24"));
}

#[tokio::test]
async fn review_records_migrate_to_typed_owner_scoped_surreal_tables() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("review-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE memory_conflicts (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, subject TEXT NOT NULL,
                predicate TEXT, record_a TEXT NOT NULL, record_b TEXT NOT NULL,
                detail TEXT NOT NULL, status TEXT NOT NULL, resolution TEXT,
                created_at TEXT NOT NULL, resolved_at TEXT
            );
            CREATE TABLE memory_consolidation_proposals (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, plan TEXT NOT NULL,
                status TEXT NOT NULL, note TEXT, created_at TEXT NOT NULL,
                applied_at TEXT
            );
            INSERT INTO memory_conflicts VALUES
                ('conflict-1', 'workspace', 'language', NULL, 'memory-a', 'memory-b',
                 'source disagreement', 'open', NULL, '2026-01-02T03:04:05Z', NULL);
            INSERT INTO memory_consolidation_proposals VALUES
                ('proposal-1', 'workspace', '{\"actions\":[]}', 'pending', NULL,
                 '2026-01-02T03:04:05Z', NULL);",
        )
        .expect("create legacy review rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("review records migrate");
    assert_eq!(report.rows.get("memory_conflicts"), Some(&1));
    assert_eq!(report.rows.get("memory_consolidation_proposals"), Some(&1));

    let store = phoenix_storage_surrealdb::SurrealMemoryStore::new(engine);
    let conflicts = store
        .list_memory_conflicts("__legacy__", "workspace", Some("open"), 10)
        .await
        .expect("the conflict is owner-scoped and queryable");
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].record_a, "memory-a");
    assert_eq!(conflicts[0].record_b, "memory-b");
    let proposal = store
        .get_consolidation_proposal("__legacy__", "proposal-1")
        .await
        .expect("the proposal reads")
        .expect("the proposal migrated");
    assert_eq!(proposal.status, "pending");
    assert_eq!(proposal.plan, "{\"actions\":[]}");
}

#[tokio::test]
async fn memory_policy_and_reasoning_rows_migrate_to_typed_surreal_tables() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Preference {
        preference_id: String,
        owner_id: String,
        confidence: f64,
        expires_at: Option<surrealdb::types::Datetime>,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Summary {
        summary_id: String,
        source_ids: Vec<String>,
        covers_from: Option<String>,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Belief {
        belief_id: String,
        evidence: Vec<String>,
        contra_evidence: Vec<String>,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Experience {
        experience_id: String,
        enabled: bool,
        evidence: Vec<String>,
    }
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Lifecycle {
        policy_id: String,
        kind: String,
        retention_days: i64,
    }

    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("memory-policy-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE memory_preferences (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, subject TEXT NOT NULL,
                key TEXT NOT NULL, value TEXT NOT NULL, category TEXT NOT NULL,
                sensitivity TEXT NOT NULL, consent TEXT NOT NULL, confidence REAL NOT NULL,
                source_kind TEXT, source_ref TEXT, created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL, expires_at TEXT
            );
            CREATE TABLE memory_summaries (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, thread_id TEXT, kind TEXT NOT NULL,
                content TEXT NOT NULL, covers_from TEXT, covers_to TEXT,
                message_count INTEGER NOT NULL, source_ids TEXT NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE memory_beliefs (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, agent_id TEXT, proposition TEXT NOT NULL,
                subject TEXT, confidence REAL NOT NULL, status TEXT NOT NULL, evidence TEXT NOT NULL,
                contra_evidence TEXT NOT NULL, reason TEXT, created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL, revised_at TEXT
            );
            CREATE TABLE memory_experiences (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, situation TEXT NOT NULL,
                action TEXT NOT NULL, outcome TEXT NOT NULL, evidence TEXT NOT NULL,
                success_count INTEGER NOT NULL, failure_count INTEGER NOT NULL,
                min_evidence INTEGER NOT NULL, enabled INTEGER NOT NULL, created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL, last_used_at TEXT
            );
            CREATE TABLE memory_lifecycle (
                kind TEXT PRIMARY KEY, retention_days INTEGER NOT NULL, max_items INTEGER NOT NULL,
                decay REAL NOT NULL, updated_at TEXT NOT NULL
            );
            INSERT INTO memory_preferences VALUES
                ('pref-1', 'workspace', 'user', 'tone', 'concise', 'style', 'normal', 'granted',
                 0.9, 'conversation', 'thread-1', '2026-01-02T03:04:05Z',
                 '2026-01-03T03:04:05Z', '2026-02-03T03:04:05Z');
            INSERT INTO memory_summaries VALUES
                ('summary-1', 'workspace', 'thread-1', 'conversation', 'summary', 'msg-1',
                 'msg-4', 4, '[\"memory-1\",\"memory-2\"]', '2026-01-02T03:04:05Z');
            INSERT INTO memory_beliefs VALUES
                ('belief-1', 'workspace', NULL, 'user prefers concise answers', 'user', 0.8,
                 'held', '[\"source-1\"]', '[\"source-2\"]', 'two observations',
                 '2026-01-02T03:04:05Z', '2026-01-03T03:04:05Z', NULL);
            INSERT INTO memory_experiences VALUES
                ('experience-1', 'workspace', 'ambiguous request', 'ask a short question',
                 'user clarified', '[\"run-1\"]', 2, 0, 2, 1,
                 '2026-01-02T03:04:05Z', '2026-01-03T03:04:05Z', NULL);
            INSERT INTO memory_lifecycle VALUES
                ('episodic', 30, 500, 0.2, '2026-01-02T03:04:05Z');",
        )
        .expect("create and populate memory policy rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("typed memory policy migration succeeds");
    for table in [
        "memory_preferences",
        "memory_summaries",
        "memory_beliefs",
        "memory_experiences",
        "memory_lifecycle",
    ] {
        assert_eq!(
            report.rows.get(table),
            Some(&1),
            "mapped row count for {table}"
        );
        assert!(!report.archived_rows.contains_key(table));
    }

    let preferences: Vec<Preference> = engine
        .db()
        .select("memory_preference")
        .await
        .expect("read typed preference");
    assert_eq!(preferences[0].preference_id, "pref-1");
    assert_eq!(preferences[0].owner_id, "__legacy__");
    assert_eq!(preferences[0].confidence, 0.9);
    assert!(preferences[0].expires_at.is_some());

    let summaries: Vec<Summary> = engine
        .db()
        .select("memory_summary")
        .await
        .expect("read typed summary");
    assert_eq!(summaries[0].summary_id, "summary-1");
    assert_eq!(summaries[0].source_ids, ["memory-1", "memory-2"]);
    assert_eq!(summaries[0].covers_from.as_deref(), Some("msg-1"));

    let beliefs: Vec<Belief> = engine
        .db()
        .select("memory_belief")
        .await
        .expect("read typed belief");
    assert_eq!(beliefs[0].belief_id, "belief-1");
    assert_eq!(beliefs[0].evidence, ["source-1"]);
    assert_eq!(beliefs[0].contra_evidence, ["source-2"]);

    let experiences: Vec<Experience> = engine
        .db()
        .select("memory_experience")
        .await
        .expect("read typed experience");
    assert_eq!(experiences[0].experience_id, "experience-1");
    assert!(experiences[0].enabled);
    assert_eq!(experiences[0].evidence, ["run-1"]);

    let lifecycle: Vec<Lifecycle> = engine
        .db()
        .select("memory_lifecycle")
        .await
        .expect("read typed lifecycle policy");
    assert_eq!(lifecycle[0].policy_id, "episodic");
    assert_eq!(lifecycle[0].kind, "episodic");
    assert_eq!(lifecycle[0].retention_days, 30);
}

#[tokio::test]
async fn a_mapped_thread_migrates_with_native_datetime_fields() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("thread-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, title TEXT,
                workspace TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            INSERT INTO threads VALUES
                ('thread-1', 'owner-1', 'Migrated thread', 'workspace',
                 '2026-01-02T03:04:05Z', '2026-01-02T03:04:05Z');",
        )
        .expect("create a SQLite thread");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the typed thread row migrates");
    assert_eq!(report.rows.get("threads"), Some(&1));
    let store = SurrealCoreStore::new(engine);
    let migrated = store
        .get_thread("thread-1")
        .await
        .expect("the migrated thread reads")
        .expect("the thread was moved");
    assert_eq!(migrated.owner_id, "owner-1");
    assert_eq!(migrated.title.as_deref(), Some("Migrated thread"));
}

#[tokio::test]
async fn context_window_archive_rows_migrate_with_native_links_types_and_search() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("context-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source.execute_batch(
        "CREATE TABLE threads (id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, title TEXT, workspace TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
         INSERT INTO threads VALUES ('thread-1','owner-1','Thread',NULL,'2026-01-02T03:04:05Z','2026-01-02T03:04:05Z');
         CREATE TABLE context_windows (id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, run_id TEXT, seq INTEGER NOT NULL, reason TEXT NOT NULL, message_count INTEGER NOT NULL, truncated INTEGER NOT NULL, original_message_count INTEGER NOT NULL, thread_message_count INTEGER NOT NULL, bytes INTEGER NOT NULL, tokens INTEGER NOT NULL, prompt TEXT NOT NULL, summary TEXT NOT NULL, first_message_id TEXT NOT NULL, last_message_id TEXT NOT NULL, created_at TEXT NOT NULL);
         INSERT INTO context_windows VALUES ('window-1','thread-1',NULL,1,'compaction',1,1,2,8,99,24,'continue','summary','msg-1','msg-2','2026-01-02T03:04:05Z');
         CREATE TABLE context_window_messages (id TEXT PRIMARY KEY, window_id TEXT NOT NULL, window_seq INTEGER NOT NULL, thread_id TEXT NOT NULL, position INTEGER NOT NULL, message_id TEXT NOT NULL, role TEXT NOT NULL, name TEXT, content TEXT NOT NULL, bytes INTEGER NOT NULL, created_at TEXT NOT NULL);
         INSERT INTO context_window_messages VALUES ('archive-msg-1','window-1',1,'thread-1',0,'msg-1','assistant',NULL,'distinctive archived phrase',26,'2026-01-02T03:04:05Z');"
    ).expect("create context archive source records");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("migrate archive tables");
    assert_eq!(report.rows.get("context_windows"), Some(&1));
    assert_eq!(report.rows.get("context_window_messages"), Some(&1));

    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct Window {
        thread_id: RecordId,
        seq: i64,
        truncated: bool,
        created_at: Datetime,
    }
    let rows: Vec<Window> = engine
        .db()
        .select("context_window")
        .await
        .expect("read migrated window");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].thread_id, RecordId::new("thread", "thread-1"));
    assert_eq!(rows[0].seq, 1);
    assert!(rows[0].truncated);
    assert_eq!(rows[0].created_at.to_string(), "2026-01-02T03:04:05Z");

    let repo = phoenix_storage_surrealdb::SurrealContextWindowRepository::new(engine);
    let (hits, _) = phoenix_storage::ContextWindowRepository::search_context_window_messages(
        &repo,
        Some("thread-1"),
        "distinctive archived",
        10,
    )
    .await
    .expect("search migrated archive");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].message_id, "msg-1");
}

#[tokio::test]
async fn message_migration_preserves_thread_and_run_record_links() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("conversation-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE threads (
                id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, title TEXT,
                workspace TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            CREATE TABLE runs (
                id TEXT PRIMARY KEY, thread_id TEXT, state TEXT NOT NULL, error TEXT,
                started_at TEXT NOT NULL, finished_at TEXT
            );
            CREATE TABLE messages (
                id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, run_id TEXT, role TEXT NOT NULL,
                parts TEXT NOT NULL, name TEXT, tool_call_id TEXT, tool_calls TEXT,
                created_at TEXT NOT NULL
            );
            INSERT INTO threads VALUES
                ('thread-1', 'owner-1', 'Conversation', NULL,
                 '2026-01-02T03:04:05Z', '2026-01-02T03:04:05Z');
            INSERT INTO runs VALUES
                ('run-1', 'thread-1', 'completed', NULL,
                 '2026-01-02T03:04:05Z', '2026-01-02T03:05:05Z');
            INSERT INTO messages VALUES
                ('message-1', 'thread-1', 'run-1', 'assistant', 'Hello', NULL,
                 NULL, NULL, '2026-01-02T03:04:05Z');",
        )
        .expect("create linked SQLite conversation rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("linked conversation records migrate");
    assert_eq!(report.rows.get("threads"), Some(&1));
    assert_eq!(report.rows.get("runs"), Some(&1));
    assert_eq!(report.rows.get("messages"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let messages = store
        .list_messages("thread-1", 10)
        .await
        .expect("native thread link makes the message queryable");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].record_id, "message-1");
    assert_eq!(
        messages[0].run_id.as_ref(),
        Some(&surrealdb::types::RecordId::new("run", "run-1"))
    );
}

#[tokio::test]
async fn a_goal_from_the_phoenix_sqlite_schema_migrates_with_its_full_payload() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("goal-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE goals (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT,
                state TEXT NOT NULL DEFAULT 'draft', plan TEXT,
                created_at TEXT NOT NULL, updated_at TEXT, completed_at TEXT,
                budget TEXT, result TEXT
            );
            INSERT INTO goals VALUES (
                'goal-1', 'Ship alpha', 'Port the full workspace to SurrealDB',
                'active', '{"steps":["storage","api"]}',
                '2026-01-02T03:04:05Z', NULL, NULL, '{"tokens":5000}', NULL
            );"#,
        )
        .expect("create a SQLite goal with the Phoenix baseline columns");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the real Phoenix goal row migrates");
    assert_eq!(report.rows.get("goals"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let goal = store
        .get_goal("goal-1")
        .await
        .expect("the goal is queryable")
        .expect("the goal migrated");
    assert_eq!(goal.title, "Ship alpha");
    assert_eq!(goal.state, "active");
    assert_eq!(
        goal.description.as_deref(),
        Some("Port the full workspace to SurrealDB")
    );
    assert_eq!(
        goal.plan.as_deref(),
        Some("{\"steps\":[\"storage\",\"api\"]}")
    );
    assert_eq!(goal.budget.as_deref(), Some("{\"tokens\":5000}"));
}

#[tokio::test]
async fn a_run_from_the_phoenix_sqlite_schema_keeps_its_execution_state() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("run-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE threads (
                id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, title TEXT,
                workspace TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            CREATE TABLE runs (
                id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, goal_id TEXT,
                parent_run_id TEXT, agent_id TEXT, state TEXT NOT NULL,
                input TEXT NOT NULL, output TEXT, error TEXT, model TEXT,
                created_at TEXT NOT NULL, updated_at TEXT, started_at TEXT,
                ended_at TEXT, steps INTEGER NOT NULL, tokens_in INTEGER NOT NULL,
                tokens_out INTEGER NOT NULL, cost_micros INTEGER NOT NULL,
                cancel_requested INTEGER NOT NULL, checkpoint TEXT
            );
            INSERT INTO threads VALUES
                ('thread-1', 'owner-1', 'Run history', NULL,
                 '2026-01-02T03:04:05Z', '2026-01-02T03:04:05Z');
            INSERT INTO runs VALUES (
                'run-1', 'thread-1', NULL, NULL, 'agent-1', 'completed',
                'input prompt', 'final answer', NULL, 'local-model',
                '2026-01-02T03:04:05Z', NULL, NULL, '2026-01-02T03:05:05Z',
                7, 120, 55, 890, 0, '{"step":7}'
            );"#,
        )
        .expect("create a populated Phoenix SQLite run");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the Phoenix run row migrates");
    assert_eq!(report.rows.get("runs"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let run = store
        .get_run("run-1")
        .await
        .expect("the run is queryable")
        .expect("the run migrated");
    assert_eq!(
        run.thread_id,
        Some(surrealdb::types::RecordId::new("thread", "thread-1"))
    );
    assert_eq!(run.input.as_deref(), Some("input prompt"));
    assert_eq!(run.output.as_deref(), Some("final answer"));
    assert_eq!(run.model.as_deref(), Some("local-model"));
    assert!(run.ended_at.is_some());
    assert_eq!(run.started_at.to_string(), "2026-01-02T03:04:05Z");
    assert_eq!(run.steps, 7);
    assert_eq!(run.tokens_in, 120);
    assert_eq!(run.tokens_out, 55);
    assert_eq!(run.cost_micros, 890);
    assert!(!run.cancel_requested);
    assert_eq!(run.checkpoint.as_deref(), Some(r#"{"step":7}"#));
}

#[tokio::test]
async fn a_task_from_the_phoenix_sqlite_schema_keeps_its_work_and_lease_state() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("task-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE goals (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT,
                state TEXT NOT NULL, plan TEXT, created_at TEXT NOT NULL,
                updated_at TEXT, completed_at TEXT, budget TEXT, result TEXT
            );
            CREATE TABLE tasks (
                id TEXT PRIMARY KEY, goal_id TEXT NOT NULL, parent_id TEXT,
                title TEXT NOT NULL, description TEXT, role TEXT,
                state TEXT NOT NULL, priority INTEGER NOT NULL, acceptance TEXT,
                result TEXT, error TEXT, attempts INTEGER NOT NULL,
                max_attempts INTEGER NOT NULL, model TEXT, created_at TEXT NOT NULL,
                updated_at TEXT, started_at TEXT, ended_at TEXT,
                tokens_in INTEGER NOT NULL, tokens_out INTEGER NOT NULL,
                cost_micros INTEGER NOT NULL, owner_agent TEXT,
                lease_expires_at TEXT, cancel_requested INTEGER NOT NULL,
                assigned_bot TEXT, owner_id TEXT NOT NULL
            );
            CREATE TABLE task_deps (
                task_id TEXT NOT NULL, depends_on TEXT NOT NULL
            );
            INSERT INTO goals VALUES (
                'goal-1', 'Ship alpha', NULL, 'active', NULL,
                '2026-01-02T03:04:05Z', NULL, NULL, NULL, NULL
            );
            INSERT INTO tasks VALUES (
                'task-1', 'goal-1', NULL, 'Build the API', 'Implement route parity',
                'backend', 'running', 8, 'All routes use SurrealDB', NULL, NULL,
                2, 5, 'local-model', '2026-01-02T03:04:05Z', NULL,
                '2026-01-02T03:05:05Z', NULL, 40, 12, 250, 'agent-1',
                '2026-01-02T04:00:00Z', 0, NULL, 'owner-1'
            );
            INSERT INTO tasks VALUES (
                'task-2', 'goal-1', NULL, 'Review the API', NULL,
                'reviewer', 'pending', 2, NULL, NULL, NULL, 0, 3, NULL,
                '2026-01-02T03:04:05Z', NULL, NULL, NULL, 0, 0, 0,
                NULL, NULL, 0, NULL, 'owner-1'
            );
            INSERT INTO task_deps VALUES ('task-2', 'task-1');"#,
        )
        .expect("create populated Phoenix task and goal rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the Phoenix task rows and dependency migrate");
    assert_eq!(report.rows.get("tasks"), Some(&2));
    assert_eq!(report.rows.get("task_deps"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let task = store
        .get_task("task-1")
        .await
        .expect("the task is queryable")
        .expect("the task migrated");
    assert_eq!(
        task.goal_id,
        Some(surrealdb::types::RecordId::new("goal", "goal-1"))
    );
    assert_eq!(task.title, "Build the API");
    assert_eq!(task.description.as_deref(), Some("Implement route parity"));
    assert_eq!(task.priority, 8);
    assert_eq!(task.attempt, 2);
    assert_eq!(task.max_attempts, 5);
    assert!(task.lease_expires.is_some());
    assert_eq!(task.tokens_in, 40);
    assert_eq!(task.tokens_out, 12);
    assert_eq!(task.cost_micros, 250);
    assert!(!task.cancel_requested);
    let dependencies = store
        .task_dependencies("task-2")
        .await
        .expect("the migrated dependency is a traversable graph edge");
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].record_id, "task-1");
}

#[tokio::test]
async fn workforce_profiles_and_swarms_migrate_with_their_full_payloads() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("workforce-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE goals (
                id TEXT PRIMARY KEY, title TEXT NOT NULL, description TEXT,
                state TEXT NOT NULL, plan TEXT, created_at TEXT NOT NULL,
                updated_at TEXT, completed_at TEXT, budget TEXT, result TEXT
            );
            CREATE TABLE bots (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, display_name TEXT,
                role TEXT NOT NULL, state TEXT NOT NULL, model TEXT, soul TEXT,
                department TEXT NOT NULL, capabilities TEXT NOT NULL,
                toolsets TEXT NOT NULL, skills TEXT NOT NULL, budget TEXT,
                max_concurrency INTEGER NOT NULL, paused_reason TEXT,
                paused_at TEXT, last_heartbeat_at TEXT, heartbeat_task_id TEXT,
                heartbeat_details TEXT, version INTEGER NOT NULL, metadata TEXT,
                created_at TEXT NOT NULL, updated_at TEXT, archived_at TEXT,
                owner_id TEXT NOT NULL
            );
            CREATE TABLE swarms (
                id TEXT PRIMARY KEY, goal_id TEXT NOT NULL, name TEXT,
                state TEXT NOT NULL, strategy TEXT NOT NULL,
                max_concurrency INTEGER NOT NULL, budget TEXT, plan_summary TEXT,
                result TEXT, error TEXT, terminal_reason TEXT, created_at TEXT NOT NULL,
                updated_at TEXT, started_at TEXT, ended_at TEXT, owner_id TEXT NOT NULL
            );
            CREATE TABLE swarm_members (
                swarm_id TEXT NOT NULL, bot_id TEXT NOT NULL, role TEXT,
                state TEXT NOT NULL, joined_at TEXT NOT NULL
            );
            INSERT INTO goals VALUES (
                'goal-1', 'Ship alpha', NULL, 'active', NULL,
                '2026-01-02T03:04:05Z', NULL, NULL, NULL, NULL
            );
            INSERT INTO bots VALUES (
                'bot-1', 'researcher', 'Research Bot', 'research', 'active',
                'local-model', 'Be precise', 'research', '["web","summarize"]',
                '["browser"]', '["search"]', '{"tokens":1000}', 3, NULL,
                NULL, '2026-01-02T03:06:05Z', NULL, '{"ok":true}', 4,
                '{"team":"alpha"}', '2026-01-02T03:04:05Z', NULL, NULL,
                'owner-1'
            );
            INSERT INTO swarms VALUES (
                'swarm-1', 'goal-1', 'research swarm', 'running', 'goal_dag',
                4, '{"tokens":5000}', 'Collect evidence', NULL, NULL, NULL,
                '2026-01-02T03:04:05Z', NULL, '2026-01-02T03:05:05Z', NULL,
                'owner-1'
            );
            INSERT INTO swarm_members VALUES (
                'swarm-1', 'bot-1', 'researcher', 'active', '2026-01-02T03:07:05Z'
            );"#,
        )
        .expect("create populated Phoenix workforce rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the Phoenix workforce rows migrate");
    assert_eq!(report.rows.get("bots"), Some(&1));
    assert_eq!(report.rows.get("swarms"), Some(&1));
    assert_eq!(report.rows.get("swarm_members"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let bot = store
        .get_bot("bot-1")
        .await
        .expect("the bot is queryable")
        .expect("the bot migrated");
    assert_eq!(bot.display_name.as_deref(), Some("Research Bot"));
    assert_eq!(bot.model.as_deref(), Some("local-model"));
    assert_eq!(bot.capabilities, vec!["web", "summarize"]);
    assert_eq!(bot.toolsets, vec!["browser"]);
    assert_eq!(bot.skills, vec!["search"]);
    assert_eq!(bot.max_concurrency, 3);
    assert_eq!(bot.version, 4);
    assert!(bot.metadata.is_some());
    assert!(bot.heartbeat_at.is_some());

    let swarm = store
        .get_swarm("swarm-1")
        .await
        .expect("the swarm is queryable")
        .expect("the swarm migrated");
    assert_eq!(
        swarm.goal_id,
        Some(surrealdb::types::RecordId::new("goal", "goal-1"))
    );
    assert_eq!(swarm.name.as_deref(), Some("research swarm"));
    assert_eq!(swarm.strategy, "goal_dag");
    assert_eq!(swarm.max_concurrency, 4);
    assert_eq!(swarm.plan_summary.as_deref(), Some("Collect evidence"));
    assert!(swarm.started_at.is_some());
    let members = store
        .swarm_members("swarm-1")
        .await
        .expect("the migrated membership is a traversable relation");
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].record_id, "bot-1");
}

#[tokio::test]
async fn approvals_migrate_with_the_exact_tool_call_and_decision_context() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("approval-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE threads (
                id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, title TEXT,
                workspace TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
            );
            CREATE TABLE runs (
                id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, state TEXT NOT NULL,
                error TEXT, started_at TEXT NOT NULL, finished_at TEXT
            );
            CREATE TABLE approvals (
                id TEXT PRIMARY KEY, run_id TEXT NOT NULL, tool TEXT NOT NULL,
                args_redacted TEXT, risk TEXT NOT NULL, state TEXT NOT NULL,
                created_at TEXT NOT NULL, decided_at TEXT, note TEXT,
                thread_id TEXT, call_id TEXT, args_json TEXT,
                argument_digest TEXT, reason TEXT, expires_at TEXT, actor TEXT,
                created_at_rfc3339 TEXT, decided_at_rfc3339 TEXT, consumed_at TEXT,
                decision_scope TEXT, owner_id TEXT NOT NULL
            );
            INSERT INTO threads VALUES (
                'thread-1', 'owner-1', 'Approval history', NULL,
                '2026-01-02T03:04:05Z', '2026-01-02T03:04:05Z'
            );
            INSERT INTO runs VALUES (
                'run-1', 'thread-1', 'awaiting_approval', NULL,
                '2026-01-02T03:04:05Z', NULL
            );
            INSERT INTO approvals VALUES (
                'approval-1', 'run-1', 'fs_write', '{"path":"safe/redacted"}',
                'high', 'approved', '2026-01-02 03:04:05', NULL, 'Reviewed',
                'thread-1', 'call-1', '{"path":"safe/file","content":"ok"}',
                'sha256:abc', 'Scoped to this session', '2026-01-02T04:04:05Z',
                'operator-1', '2026-01-02T03:04:05Z', '2026-01-02T03:05:05Z',
                NULL, 'session', 'owner-1'
            );"#,
        )
        .expect("create a populated Phoenix approval row");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the Phoenix approval migrates");
    assert_eq!(report.rows.get("approvals"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let approval = store
        .get_approval("approval-1")
        .await
        .expect("the approval is queryable")
        .expect("the approval migrated");
    assert_eq!(
        approval.run_id,
        Some(surrealdb::types::RecordId::new("run", "run-1"))
    );
    assert_eq!(
        approval.thread_id,
        Some(surrealdb::types::RecordId::new("thread", "thread-1"))
    );
    assert_eq!(approval.call_id, "call-1");
    assert_eq!(approval.tool_name, "fs_write");
    assert_eq!(
        approval.arguments.as_deref(),
        Some(r#"{"path":"safe/file","content":"ok"}"#)
    );
    assert_eq!(
        approval.args_redacted.as_deref(),
        Some(r#"{"path":"safe/redacted"}"#)
    );
    assert_eq!(approval.argument_digest.as_deref(), Some("sha256:abc"));
    assert_eq!(approval.risk.as_deref(), Some("high"));
    assert_eq!(approval.decided_by.as_deref(), Some("operator-1"));
    assert_eq!(approval.decision_scope.as_deref(), Some("session"));
    assert!(approval.expires_at.is_some());
    assert_eq!(approval.note.as_deref(), Some("Reviewed"));
}

#[tokio::test]
async fn legacy_approval_rows_without_call_ids_get_stable_ids() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("legacy-approval-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE runs (
                id TEXT PRIMARY KEY, state TEXT NOT NULL, error TEXT,
                started_at TEXT NOT NULL, finished_at TEXT
            );
            CREATE TABLE approvals (
                id TEXT PRIMARY KEY, run_id TEXT NOT NULL, tool TEXT NOT NULL,
                args_redacted TEXT, risk TEXT NOT NULL, state TEXT NOT NULL,
                created_at TEXT NOT NULL, decided_at TEXT, note TEXT
            );
            INSERT INTO runs VALUES (
                'legacy-run', 'completed', NULL, '2026-01-02 03:04:05', NULL
            );
            INSERT INTO approvals VALUES (
                'legacy-approval', 'legacy-run', 'shell', '{"command":"redacted"}',
                'high', 'approved', '2026-01-02 03:04:05',
                '2026-01-02 03:05:05', 'Imported legacy decision'
            );"#,
        )
        .expect("create a baseline Phoenix approval row");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the legacy approval migrates");
    assert_eq!(report.rows.get("approvals"), Some(&1));

    let store = SurrealCoreStore::new(engine);
    let approval = store
        .get_approval("legacy-approval")
        .await
        .expect("the approval is queryable")
        .expect("the approval migrated");
    assert_eq!(approval.call_id, "legacy-approval");
    assert_eq!(approval.tool_name, "shell");
    assert_eq!(
        approval.args_redacted.as_deref(),
        Some("{\"command\":\"redacted\"}")
    );
    assert_eq!(approval.state, "approved");
    assert_eq!(approval.note.as_deref(), Some("Imported legacy decision"));
    assert_eq!(approval.owner_id, "__legacy__");
    assert!(approval
        .created_at
        .to_string()
        .starts_with("2026-01-02T03:04:05"));
}

#[tokio::test]
async fn cognitive_memory_tiers_migrate_as_typed_surreal_records() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct MigratedTier {
        record_id: String,
        content: Option<String>,
        trace: Option<String>,
        outcome: Option<String>,
        subject: Option<String>,
        predicate: Option<String>,
        object: Option<String>,
        state: Option<String>,
        skill_id: Option<String>,
        title: Option<String>,
        steps: Option<String>,
        task_id: Option<String>,
        key: Option<String>,
        value: Option<String>,
        intent: Option<String>,
        trigger: Option<String>,
        source_id: Option<String>,
    }

    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("cognitive-memory-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE memory_episodic (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, trace TEXT NOT NULL,
                content TEXT NOT NULL, outcome TEXT, strength REAL NOT NULL,
                sources TEXT NOT NULL, created_at TEXT NOT NULL, expires_at TEXT
            );
            CREATE TABLE memory_semantic (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, subject TEXT NOT NULL,
                predicate TEXT, object TEXT, content TEXT NOT NULL, state TEXT NOT NULL,
                confidence REAL NOT NULL, sources TEXT NOT NULL, created_at TEXT NOT NULL,
                updated_at TEXT
            );
            CREATE TABLE memory_procedural (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, skill_id TEXT NOT NULL,
                title TEXT NOT NULL, steps TEXT NOT NULL, success_count INTEGER NOT NULL,
                failure_count INTEGER NOT NULL, created_at TEXT NOT NULL, updated_at TEXT
            );
            CREATE TABLE memory_working (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, task_id TEXT NOT NULL,
                key TEXT NOT NULL, value TEXT NOT NULL, created_at TEXT NOT NULL,
                expires_at TEXT
            );
            CREATE TABLE memory_prospective (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, intent TEXT NOT NULL,
                state TEXT NOT NULL, trigger TEXT NOT NULL, due_at TEXT,
                source_id TEXT, created_at TEXT NOT NULL, completed_at TEXT
            );
            INSERT INTO memory_episodic VALUES (
                'episode-1', 'workspace', '{"run":"run-1"}', 'Tool execution succeeded',
                'success', 0.8, '["message-1"]', '2026-01-02T03:04:05Z', NULL
            );
            INSERT INTO memory_semantic VALUES (
                'fact-1', 'workspace', 'Phoenix', 'uses', 'SurrealDB',
                'Phoenix uses SurrealDB', 'supported', 0.9, '["episode-1"]',
                '2026-01-02T03:04:05Z', NULL
            );
            INSERT INTO memory_procedural VALUES (
                'procedure-1', 'workspace', 'rust-check', 'Run Rust checks',
                '["cargo fmt","cargo check"]', 4, 1, '2026-01-02T03:04:05Z', NULL
            );
            INSERT INTO memory_working VALUES (
                'working-1', 'workspace', 'task-1', 'next_step', 'Inspect migration',
                '2026-01-02T03:04:05Z', '2026-01-02T04:04:05Z'
            );
            INSERT INTO memory_prospective VALUES (
                'intention-1', 'workspace', 'Review migration report', 'pending',
                '{"kind":"scheduled"}', '2026-01-02T04:04:05Z', 'task-1',
                '2026-01-02T03:04:05Z', NULL
            );"#,
        )
        .expect("create all five Phoenix cognitive memory records");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("cognitive memory tiers migrate");
    for table in [
        "memory_episodic",
        "memory_semantic",
        "memory_procedural",
        "memory_working",
        "memory_prospective",
    ] {
        assert_eq!(report.rows.get(table), Some(&1), "migrated {table}");
        assert!(!report.skipped.iter().any(|(skipped, _)| skipped == table));
    }

    let episode: MigratedTier = engine
        .db()
        .select(("memory_episodic", "episode-1"))
        .await
        .expect("read migrated episode")
        .expect("episode exists");
    assert_eq!(episode.record_id, "episode-1");
    assert_eq!(episode.content.as_deref(), Some("Tool execution succeeded"));
    assert_eq!(episode.outcome.as_deref(), Some("success"));
    assert_eq!(episode.trace.as_deref(), Some(r#"{"run":"run-1"}"#));

    let fact: MigratedTier = engine
        .db()
        .select(("memory_semantic", "fact-1"))
        .await
        .expect("read migrated semantic memory")
        .expect("semantic record exists");
    assert_eq!(fact.content.as_deref(), Some("Phoenix uses SurrealDB"));
    assert_eq!(fact.subject.as_deref(), Some("Phoenix"));
    assert_eq!(fact.predicate.as_deref(), Some("uses"));
    assert_eq!(fact.object.as_deref(), Some("SurrealDB"));
    assert_eq!(fact.state.as_deref(), Some("supported"));

    let procedure: MigratedTier = engine
        .db()
        .select(("memory_procedural", "procedure-1"))
        .await
        .expect("read migrated procedure")
        .expect("procedure exists");
    assert_eq!(procedure.skill_id.as_deref(), Some("rust-check"));
    assert_eq!(procedure.title.as_deref(), Some("Run Rust checks"));
    assert_eq!(
        procedure.steps.as_deref(),
        Some("[\"cargo fmt\",\"cargo check\"]")
    );

    let working: MigratedTier = engine
        .db()
        .select(("memory_working", "working-1"))
        .await
        .expect("read migrated working memory")
        .expect("working record exists");
    assert_eq!(working.task_id.as_deref(), Some("task-1"));
    assert_eq!(working.key.as_deref(), Some("next_step"));
    assert_eq!(working.value.as_deref(), Some("Inspect migration"));

    let prospective: MigratedTier = engine
        .db()
        .select(("memory_prospective", "intention-1"))
        .await
        .expect("read migrated intention")
        .expect("intention exists");
    assert_eq!(
        prospective.intent.as_deref(),
        Some("Review migration report")
    );
    assert_eq!(prospective.state.as_deref(), Some("pending"));
    assert_eq!(
        prospective.trigger.as_deref(),
        Some(r#"{"kind":"scheduled"}"#)
    );
    assert_eq!(prospective.source_id.as_deref(), Some("task-1"));
}

#[tokio::test]
async fn cognitive_memory_journals_migrate_into_queryable_surreal_records() {
    #[derive(Debug, serde::Deserialize, SurrealValue)]
    struct ConsolidationEvent {
        from_tier: String,
        to_tier: String,
        moved: i64,
        detail: surrealdb::types::Value,
    }

    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("memory-journal-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            r#"CREATE TABLE memory_recall_log (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, query TEXT NOT NULL,
                tiers TEXT NOT NULL, hits TEXT NOT NULL, created_at TEXT NOT NULL
            );
            CREATE TABLE memory_consolidation_log (
                id TEXT PRIMARY KEY, scope TEXT NOT NULL, from_tier TEXT NOT NULL,
                to_tier TEXT NOT NULL, moved INTEGER NOT NULL, detail TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            INSERT INTO memory_recall_log VALUES (
                'trace-1', 'workspace', 'preferred project language',
                '["semantic","episodic"]', '["memory-1"]', '2026-01-02T03:04:05Z'
            );
            INSERT INTO memory_consolidation_log VALUES (
                'consolidation-event-1', 'workspace', 'episodic', 'semantic', 3,
                '{"reason":"repeated evidence","sources":["episode-1"]}',
                '2026-01-02T03:05:05Z'
            );"#,
        )
        .expect("create retrieval and consolidation journal rows");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("migrate cognitive memory journals");
    assert_eq!(report.rows.get("memory_recall_log"), Some(&1));
    assert_eq!(report.rows.get("memory_consolidation_log"), Some(&1));
    assert!(!report.archived_rows.contains_key("memory_recall_log"));
    assert!(!report
        .archived_rows
        .contains_key("memory_consolidation_log"));

    let memory = phoenix_storage_surrealdb::SurrealMemoryStore::new(engine.clone());
    let traces = memory
        .traces("__legacy__", "workspace", 10)
        .await
        .expect("query migrated retrieval traces");
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].trace_id, "trace-1");
    assert_eq!(traces[0].query, "preferred project language");
    assert_eq!(traces[0].strategy, "fallback");
    assert_eq!(traces[0].tiers, ["semantic", "episodic"]);
    assert_eq!(traces[0].hits, ["memory-1"]);

    let event: Option<ConsolidationEvent> = engine
        .db()
        .select(("memory_consolidation_event", "consolidation-event-1"))
        .await
        .expect("query migrated consolidation event");
    let event = event.expect("consolidation event exists");
    assert_eq!(event.from_tier, "episodic");
    assert_eq!(event.to_tier, "semantic");
    assert_eq!(event.moved, 3);
    let detail = serde_json::to_string(&event.detail).expect("serialize event detail");
    assert!(detail.contains("repeated evidence"));
    assert!(detail.contains("episode-1"));
}

#[tokio::test]
async fn a_typed_memory_row_migrates_without_lossy_field_names() {
    let directory = tempfile::tempdir().expect("temporary migration directory");
    let source_path = directory.path().join("memory-source.sqlite");
    let source = rusqlite::Connection::open(&source_path).expect("create SQLite source");
    source
        .execute_batch(
            "CREATE TABLE memory_items (
                id TEXT PRIMARY KEY, kind TEXT NOT NULL, scope TEXT NOT NULL,
                owner_id TEXT NOT NULL, workspace TEXT, agent_id TEXT, content TEXT NOT NULL,
                summary TEXT, source_kind TEXT, source_ref TEXT, confidence REAL NOT NULL,
                salience REAL NOT NULL, tags TEXT NOT NULL, created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL, expires_at TEXT, content_hash TEXT,
                superseded_by TEXT, metadata TEXT, memory_key TEXT, provenance TEXT NOT NULL,
                state TEXT NOT NULL, importance REAL NOT NULL, uncertainty REAL NOT NULL,
                valid_from TEXT, valid_to TEXT, observed_at TEXT, accessed_at TEXT,
                access_count INTEGER NOT NULL, embedding BLOB, embedding_dim INTEGER,
                embedding_model TEXT, affect_valence REAL NOT NULL,
                affect_arousal REAL NOT NULL, success_count INTEGER NOT NULL,
                failure_count INTEGER NOT NULL, last_reinforced_at TEXT
            );
            INSERT INTO memory_items VALUES (
                'memory-1', 'semantic', 'workspace', 'owner-1', 'default', NULL,
                'I prefer concise answers', 'response preference', 'explicit', NULL,
                0.9, 0.8, '[\"preference\"]', '2026-01-02T03:04:05Z',
                '2026-01-02T03:04:05Z', NULL, 'hash-1', NULL,
                '{\"verified\":true}', 'answer-style', '[]', 'active', 0.7, 0.1,
                NULL, NULL, '2026-01-02T03:04:05Z', NULL, 2, NULL, NULL, NULL,
                0.1, 0.2, 3, 1, NULL
            );",
        )
        .expect("create a typed SQLite memory record");
    drop(source);

    let engine = SurrealEngine::open_in_memory()
        .await
        .expect("open SurrealDB destination");
    let report = migrate_sqlite(&source_path, &engine)
        .await
        .expect("the memory row migrates");
    assert_eq!(report.rows.get("memory_items"), Some(&1));
    let store = phoenix_storage_surrealdb::SurrealMemoryStore::new(engine);
    let migrated = store
        .get("memory-1")
        .await
        .expect("the migrated memory reads")
        .expect("the memory was moved");
    assert_eq!(migrated.memory_type, "semantic");
    assert_eq!(migrated.owner_id, "owner-1");
    assert_eq!(migrated.key.as_deref(), Some("answer-style"));
    assert_eq!(migrated.tags, vec!["preference"]);
    assert_eq!(migrated.access_count, 2);
}
