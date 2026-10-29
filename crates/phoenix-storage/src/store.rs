//! SQLite persistence with migrations, typed repositories and a tiny blocking pool.

use std::path::Path;
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use phoenix_core::{
    ApprovalId, EventId, GoalId, GoalState, RunId, RunState, Severity, TaskId, TaskState, ThreadId,
};
use phoenix_core::{PhoenixError, Result};

/// Number of pooled connections. SQLite concurrency is limited, but WAL mode gives us some
/// parallelism for reads. Four connections is a pragmatic default.
const POOL_SIZE: usize = 4;

/// Column list of `memory_items`. Every insert path shares it so the schema cannot drift
/// between a direct write and an approved pending proposal.
///
/// The typed-record columns (migration 0027) live in the same table on purpose: Phoenix
/// keeps one record store for agent memory, so a record cannot be half-written to the flat
/// note store and half to the typed store.
pub(crate) const MEMORY_ITEM_COLUMNS: &str = "id, kind, scope, workspace, agent_id, content, summary, source_kind, source_ref, confidence, salience, tags, created_at, updated_at, expires_at, content_hash, superseded_by, metadata, memory_key, provenance, state, importance, uncertainty, valid_from, valid_to, observed_at, accessed_at, access_count, embedding, embedding_dim, embedding_model, affect_valence, affect_arousal, success_count, failure_count, last_reinforced_at";

/// Embedded migration scripts. Each tuple is (name, sql).
/// The names of the migrations, in the order they are applied.
///
/// The name is a migration's identity: the runner records the names it has applied and
/// skips them by name, so two migrations with one name would mean the second never
/// ran. The names are published so a runtime self-check can say so loudly.
pub fn migration_names() -> Vec<&'static str> {
    MIGRATIONS.iter().map(|(name, _)| *name).collect()
}
const MIGRATIONS: &[(&str, &str)] = &[
    (
        "0001_init",
        include_str!("../../../migrations/0001_init.sql"),
    ),
    (
        "0002_atomic_run_events",
        include_str!("../../../migrations/0002_atomic_run_events.sql"),
    ),
    (
        "0003_correct_task_goal_relation",
        include_str!("../../../migrations/0003_correct_task_goal_relation.sql"),
    ),
    (
        "0004_task_leases_and_events",
        include_str!("../../../migrations/0004_task_leases_and_events.sql"),
    ),
    (
        "0005_task_run_links",
        include_str!("../../../migrations/0005_task_run_links.sql"),
    ),
    (
        "0006_task_cancellation",
        include_str!("../../../migrations/0006_task_cancellation.sql"),
    ),
    (
        "0007_workforce",
        include_str!("../../../migrations/0007_workforce.sql"),
    ),
    (
        "0008_call_bound_approvals",
        include_str!("../../../migrations/0008_call_bound_approvals.sql"),
    ),
    (
        "0009_approval_scope",
        include_str!("../../../migrations/0009_approval_scope.sql"),
    ),
    (
        "0010_conditional_task_routes",
        include_str!("../../../migrations/0010_conditional_task_routes.sql"),
    ),
    (
        "0011_bot_profile_harness",
        include_str!("../../../migrations/0011_bot_profile_harness.sql"),
    ),
    (
        "0012_task_swarm_assignments",
        include_str!("../../../migrations/0012_task_swarm_assignments.sql"),
    ),
    (
        "0013_identity",
        include_str!("../../../migrations/0013_identity.sql"),
    ),
    (
        "0014_owner_scope",
        include_str!("../../../migrations/0014_owner_scope.sql"),
    ),
    (
        "0015_groups_and_capability_mesh",
        include_str!("../../../migrations/0015_groups_and_capability_mesh.sql"),
    ),
    (
        "0016_workflows_and_projects",
        include_str!("../../../migrations/0016_workflows_and_projects.sql"),
    ),
    (
        "0017_cognitive_memory",
        include_str!("../../../migrations/0017_cognitive_memory.sql"),
    ),
    (
        "0018_skills_surface",
        include_str!("../../../migrations/0018_skills_surface.sql"),
    ),
    (
        "0019_thread_surface",
        include_str!("../../../migrations/0019_thread_surface.sql"),
    ),
    (
        "0020_operations",
        include_str!("../../../migrations/0020_operations.sql"),
    ),
    (
        "0021_workforce_surface",
        include_str!("../../../migrations/0021_workforce_surface.sql"),
    ),
    (
        "0022_board_messages",
        include_str!("../../../migrations/0022_board_messages.sql"),
    ),
    (
        "0023_self_evolution",
        include_str!("../../../migrations/0023_self_evolution.sql"),
    ),
    (
        "0024_queued_messages",
        include_str!("../../../migrations/0024_queued_messages.sql"),
    ),
    (
        "0025_pending_memory_proposals",
        include_str!("../../../migrations/0025_pending_memory_proposals.sql"),
    ),
    (
        "0026_artifact_lineage",
        include_str!("../../../migrations/0026_artifact_lineage.sql"),
    ),
    (
        "0027_side_effects",
        include_str!("../../../migrations/0027_side_effects.sql"),
    ),
    (
        "0028_run_failure_class",
        include_str!("../../../migrations/0028_run_failure_class.sql"),
    ),
    (
        "0029_contracts_jobs_deliveries",
        include_str!("../../../migrations/0029_contracts_jobs_deliveries.sql"),
    ),
    (
        "0030_memory_engines",
        include_str!("../../../migrations/0030_memory_engines.sql"),
    ),
    (
        "0031_automations",
        include_str!("../../../migrations/0031_automations.sql"),
    ),
    (
        "0032_audit",
        include_str!("../../../migrations/0032_audit.sql"),
    ),
    (
        "0028_cron_jobs",
        include_str!("../../../migrations/0028_cron_jobs.sql"),
    ),
    (
        "0029_brain",
        include_str!("../../../migrations/0029_brain.sql"),
    ),
    (
        "0030_feedback_decisions_beliefs",
        include_str!("../../../migrations/0030_feedback_decisions_beliefs.sql"),
    ),
    (
        "0031_channels",
        include_str!("../../../migrations/0031_channels.sql"),
    ),
    (
        "0032_memory_search",
        include_str!("../../../migrations/0032_memory_search.sql"),
    ),
    (
        "0033_memory_chunks",
        include_str!("../../../migrations/0033_memory_chunks.sql"),
    ),
    (
        "0033_rsi_predictions",
        include_str!("../../../migrations/0033_rsi_predictions.sql"),
    ),
    (
        "0034_subagent_batches",
        include_str!("../../../migrations/0034_subagent_batches.sql"),
    ),
    (
        "0035_war_rooms",
        include_str!("../../../migrations/0035_war_rooms.sql"),
    ),
    (
        "0036_affective_scenarios",
        include_str!("../../../migrations/0036_affective_scenarios.sql"),
    ),
    (
        "0040_typed_agent_memory",
        include_str!("../../../migrations/0040_typed_agent_memory.sql"),
    ),
    (
        "0041_memory_evolution",
        include_str!("../../../migrations/0041_memory_evolution.sql"),
    ),
    (
        "0042_owner_scope_runs",
        include_str!("../../../migrations/0042_owner_scope_runs.sql"),
    ),
    (
        "0043_consolidation_proposals",
        include_str!("../../../migrations/0043_consolidation_proposals.sql"),
    ),
    (
        "0044_session_search",
        include_str!("../../../migrations/0044_session_search.sql"),
    ),
    (
        "0045_scheduled_jobs",
        include_str!("../../../migrations/0045_scheduled_jobs.sql"),
    ),
    (
        "0046_goal_loops",
        include_str!("../../../migrations/0046_goal_loops.sql"),
    ),
    (
        "0047_harness",
        include_str!("../../../migrations/0047_harness.sql"),
    ),
    (
        "0048_automation_execution_spec",
        include_str!("../../../migrations/0048_automation_execution_spec.sql"),
    ),
    (
        "0049_tool_permission_overrides",
        include_str!("../../../migrations/0049_tool_permission_overrides.sql"),
    ),
    (
        "0032_epistemic_layer",
        include_str!("../../../migrations/0032_epistemic_layer.sql"),
    ),
    (
        "0050_estop_and_repair",
        include_str!("../../../migrations/0050_estop_and_repair.sql"),
    ),
    (
        "0051_mod_kernel",
        include_str!("../../../migrations/0051_mod_kernel.sql"),
    ),
    (
        "0052_context_windows",
        include_str!("../../../migrations/0052_context_windows.sql"),
    ),
    (
        "0052_session_modes",
        include_str!("../../../migrations/0052_session_modes.sql"),
    ),
    (
        "0053_project_instructions",
        include_str!("../../../migrations/0053_project_instructions.sql"),
    ),
    (
        "0031_kanban_board",
        include_str!("../../../migrations/0031_kanban_board.sql"),
    ),
    (
        "0054_recipe_runs",
        include_str!("../../../migrations/0054_recipe_runs.sql"),
    ),
    (
        "0055_nested_groups",
        include_str!("../../../migrations/0055_nested_groups.sql"),
    ),
    (
        "0057_companies",
        include_str!("../../../migrations/0057_companies.sql"),
    ),
    (
        "0058_peer_network",
        include_str!("../../../migrations/0058_peer_network.sql"),
    ),
    (
        "0059_bot_projects_chats",
        include_str!("../../../migrations/0059_bot_projects_chats.sql"),
    ),
    (
        "0060_assistants_compat",
        include_str!("../../../migrations/0060_assistants_compat.sql"),
    ),
    (
        "0061_assistant_owner",
        include_str!("../../../migrations/0061_assistant_owner.sql"),
    ),
    (
        "0016_tool_invocation_ledger",
        include_str!("../../../migrations/0016_tool_invocation_ledger.sql"),
    ),
    (
        "0017_routing_decisions",
        include_str!("../../../migrations/0017_routing_decisions.sql"),
    ),
    // These feature migrations were present in the repository but not registered
    // with the runner. Give them stable append-only identities so fresh databases
    // and existing installations both receive the missing tables without changing
    // the identities or order of migrations already recorded in the wild.
    (
        "0061_cron_jobs",
        include_str!("../../../migrations/0028_cron_jobs.sql"),
    ),
    (
        "0062_brain",
        include_str!("../../../migrations/0029_brain.sql"),
    ),
    (
        "0063_feedback_decisions_beliefs",
        include_str!("../../../migrations/0030_feedback_decisions_beliefs.sql"),
    ),
    (
        "0064_channels",
        include_str!("../../../migrations/0031_channels.sql"),
    ),
    (
        // Present in the repository but never registered: without it, `0065_memory_vectors`
        // fails on every fresh database because `memory_fts` still carries the external
        // -content shape `0032_memory_search` created, and `0065` writes `record_id`.
        "0061_memory_fts_record_index",
        include_str!("../../../migrations/0061_memory_fts_record_index.sql"),
    ),
    (
        "0065_memory_vectors",
        include_str!("../../../migrations/0065_memory_vectors.sql"),
    ),
    (
        "0066_memory_chunks",
        include_str!("../../../migrations/0033_memory_chunks.sql"),
    ),
    (
        "0067_swarm_plan_revisions",
        include_str!("../../../migrations/0067_swarm_plan_revisions.sql"),
    ),
    (
        "0068_expert_catalog",
        include_str!("../../../migrations/0068_expert_catalog.sql"),
    ),
    (
        "0072_semantic_supersession",
        include_str!("../../../migrations/0072_semantic_supersession.sql"),
    ),
    (
        "0073_semantic_conflict_evidence",
        include_str!("../../../migrations/0073_semantic_conflict_evidence.sql"),
    ),
];

/// A bounded, declarative condition evaluated against a completed task result.
/// This is workflow routing only; it must never be used as an authorization decision.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TaskRouteCondition {
    Always,
    Contains { value: String },
    NotContains { value: String },
    Equals { value: String },
}

impl TaskRouteCondition {
    /// Short, bounded, human-readable rendering used by plan inspection.
    pub fn describe(&self) -> String {
        match self {
            Self::Always => "always".to_string(),
            Self::Contains { value } => format!("contains:{value}"),
            Self::NotContains { value } => format!("not_contains:{value}"),
            Self::Equals { value } => format!("equals:{value}"),
        }
    }
}

/// Conditional edge between two task IDs in one goal task plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRoute {
    pub source: TaskId,
    pub target: TaskId,
    pub condition: TaskRouteCondition,
}

/// One persisted conditional edge with its branch decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRouteRow {
    pub source: String,
    pub target: String,
    pub condition: TaskRouteCondition,
    /// Whether the branch has been evaluated.
    pub resolved: bool,
    /// Whether the condition selected the branch. `None` while the branch is undecided.
    pub taken: Option<bool>,
    pub evaluated_at: Option<String>,
}

/// Narrow read model of one task used by workflow graph inspection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskGraphRow {
    pub id: String,
    pub title: String,
    pub role: Option<String>,
    pub state: String,
    pub assigned_bot: Option<String>,
    pub attempts: i64,
}

pub struct Pool {
    conns: Vec<Mutex<Connection>>,
    idx: AtomicUsize,
}

impl Pool {
    pub fn new(path: &Path) -> Result<Self> {
        let mut conns = Vec::with_capacity(POOL_SIZE);
        for _ in 0..POOL_SIZE {
            let conn = Connection::open(path).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "busy_timeout", "5000")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "foreign_keys", "ON")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conns.push(Mutex::new(conn));
        }
        Self::migrate(&mut conns[0].lock())?;
        Ok(Self {
            conns,
            idx: AtomicUsize::new(0),
        })
    }

    pub fn with_conn<F, R>(&self, f: F) -> Result<R>
    where
        F: FnOnce(&mut Connection) -> Result<R>,
    {
        let i = self.idx.fetch_add(1, Ordering::Relaxed) % self.conns.len();
        let mut guard = self.conns[i].lock();
        f(&mut guard)
    }

    fn migrate(conn: &mut Connection) -> Result<()> {
        Self::migrate_to_version(conn, None)
    }

    /// Apply the migrations, optionally stopping at a version.
    ///
    /// `Some(version)` applies the migrations up to and including that version and
    /// stops. This is how an old database is reproduced for the upgrade tests, and it
    /// is the tool an operator uses to pin an installation to a schema version.
    fn migrate_to_version(conn: &mut Connection, stop_at: Option<i64>) -> Result<()> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at TEXT NOT NULL DEFAULT (datetime('now'))
            )",
            [],
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        // A migration is identified by its *name*, not by its position in the list. A position
        // changes whenever a migration is inserted, which would re-apply every later
        // migration on an existing database. The name is stable, so an inserted migration is
        // applied once and the others are left alone.
        let applied: std::collections::HashSet<String> = {
            let mut stmt = conn
                .prepare("SELECT name FROM schema_migrations")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut next_version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        for (idx, (name, sql)) in MIGRATIONS.iter().enumerate() {
            if applied.contains(*name) {
                continue;
            }
            // The stop is a *position* in the list, which is how an old schema is reproduced
            // for the upgrade tests. The recorded version is a separate, monotonic counter, so
            // an inserted migration never collides with a version that is already recorded.
            if let Some(stop) = stop_at {
                if (idx as i64) + 1 > stop {
                    break;
                }
            }
            conn.execute_batch(sql)
                .map_err(|e| PhoenixError::Storage(format!("migration {} failed: {}", name, e)))?;
            next_version += 1;
            conn.execute(
                "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
                params![next_version, name],
            )
            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
        }
        Ok(())
    }
}

/// Asynchronous repository facade.
#[derive(Clone)]
pub struct Store {
    pub(crate) pool: Arc<Pool>,
}

impl Store {
    /// Create a database and bring it up to a schema version.
    ///
    /// `version` stops the migration at that point. This is how the upgrade tests
    /// reproduce a database that an older Phoenix would have left behind.
    pub fn new_at_version(path: &Path, version: i64) -> Result<Self> {
        let mut conns = Vec::with_capacity(POOL_SIZE);
        for _ in 0..POOL_SIZE {
            let conn = Connection::open(path).map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "busy_timeout", "5000")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conn.pragma_update(None, "foreign_keys", "ON")
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
            conns.push(Mutex::new(conn));
        }
        Pool::migrate_to_version(&mut conns[0].lock(), Some(version))?;
        Ok(Self {
            pool: Arc::new(Pool {
                conns,
                idx: AtomicUsize::new(0),
            }),
        })
    }

    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            pool: Arc::new(Pool::new(path)?),
        })
    }

    pub async fn health_check(&self) -> Result<()> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let value = c
                    .query_row("SELECT 1", [], |row| row.get::<_, i64>(0))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if value != 1 {
                    return Err(PhoenixError::Storage(
                        "SQLite health probe returned an unexpected value".into(),
                    ));
                }
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Execute one statement against the database.
    ///
    /// This is the maintenance escape hatch. It exists for two honest reasons: writing
    /// to a database that is still at an older schema version before it is upgraded,
    /// and repairing a database by hand after a bad migration. It is not part of the
    /// ordinary application API, and the caller is responsible for the statement being
    /// correct.
    pub async fn execute_statement(&self, sql: &str) -> Result<usize> {
        let pool = self.pool.clone();
        let sql = sql.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(&sql, [])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The highest migration this database has been brought to.
    pub async fn schema_version(&self) -> Result<i64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Write a consistent snapshot of the database to a file.
    ///
    /// `VACUUM INTO` is the only safe way to copy a WAL database while it is open: a
    /// plain file copy misses the commits that live in the write-ahead sidecar.
    pub async fn vacuum_into(&self, target: &std::path::Path) -> Result<()> {
        let pool = self.pool.clone();
        let target = target.to_path_buf();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "VACUUM INTO ?1",
                    rusqlite::params![target.to_string_lossy()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Threads
    pub async fn create_thread(
        &self,
        id: ThreadId,
        title: Option<&str>,
        workspace: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let title = title.map(|s| s.to_string());
        let workspace = workspace.map(|s| s.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO threads (id, title, workspace, created_at, updated_at) VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))",
                    params![id.to_string(), title, workspace],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_thread(&self, id: ThreadId) -> Result<Option<ThreadRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, title, workspace, created_at, updated_at FROM threads WHERE id = ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                stmt.query_row(params![id.to_string()], |row| {
                    Ok(ThreadRow {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        workspace: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                }).optional().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_threads(&self, limit: usize) -> Result<Vec<ThreadRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, title, workspace, created_at, updated_at FROM threads ORDER BY updated_at DESC LIMIT ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![limit as i64], |row| {
                    Ok(ThreadRow {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        workspace: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Archive a thread. The rows stay in the database (the history is still auditable);
    /// the title is prefixed so the thread is visibly archived.
    pub async fn archive_thread(&self, id: ThreadId) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let title: Option<String> = c
                    .query_row(
                        "SELECT title FROM threads WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some(title) = title else {
                    return Ok(false);
                };
                let archived = if title.starts_with("[archived] ") {
                    title
                } else {
                    format!("[archived] {title}")
                };
                c.execute(
                    "UPDATE threads SET title = ?2, updated_at = datetime('now') WHERE id = ?1",
                    params![id, archived],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Unarchive a thread by dropping the archive marker from its title.
    pub async fn unarchive_thread(&self, id: ThreadId) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let title: Option<String> = c
                    .query_row(
                        "SELECT title FROM threads WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some(title) = title else {
                    return Ok(false);
                };
                let restored = title
                    .strip_prefix("[archived] ")
                    .unwrap_or(&title)
                    .to_string();
                c.execute(
                    "UPDATE threads SET title = ?2, updated_at = datetime('now') WHERE id = ?1",
                    params![id, restored],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Delete a thread and everything recorded under it. The deletion is one transaction,
    /// so a thread is never left half-removed.
    pub async fn delete_thread(&self, id: ThreadId) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let exists: Option<String> = tx
                    .query_row(
                        "SELECT id FROM threads WHERE id = ?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if exists.is_none() {
                    return Ok(false);
                }
                for statement in [
                    "DELETE FROM run_events WHERE run_id IN (SELECT id FROM runs WHERE thread_id = ?1)",
                    "DELETE FROM approvals WHERE thread_id = ?1",
                    "DELETE FROM messages WHERE thread_id = ?1",
                    "DELETE FROM runs WHERE thread_id = ?1",
                    "DELETE FROM threads WHERE id = ?1",
                ] {
                    tx.execute(statement, params![id])
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Messages
    pub async fn insert_message(&self, msg: &MessageRow) -> Result<()> {
        let pool = self.pool.clone();
        let msg = msg.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO messages (id, thread_id, role, parts, tool_calls, tool_call_id, name, created_at, run_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        msg.id,
                        msg.thread_id,
                        msg.role,
                        msg.parts,
                        msg.tool_calls,
                        msg.tool_call_id,
                        msg.name,
                        msg.created_at,
                        msg.run_id,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_messages(
        &self,
        thread_id: ThreadId,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        let pool = self.pool.clone();
        let tid = thread_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, thread_id, role, parts, tool_calls, tool_call_id, name, created_at, run_id FROM (SELECT rowid AS _seq, id, thread_id, role, parts, tool_calls, tool_call_id, name, created_at, run_id FROM messages WHERE thread_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2) ORDER BY created_at ASC, _seq ASC").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![tid, limit as i64], |row| {
                    Ok(MessageRow {
                        id: row.get(0)?,
                        thread_id: row.get(1)?,
                        role: row.get(2)?,
                        parts: row.get(3)?,
                        tool_calls: row.get(4)?,
                        tool_call_id: row.get(5)?,
                        name: row.get(6)?,
                        created_at: row.get(7)?,
                        run_id: row.get(8)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// List the transcript messages attributed to one run, in chronological order.
    pub async fn list_messages_for_run(
        &self,
        run_id: &str,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = "SELECT id, thread_id, role, parts, tool_calls, tool_call_id, name, created_at, run_id \
                           FROM (SELECT rowid AS _seq, id, thread_id, role, parts, tool_calls, tool_call_id, name, created_at, run_id \
                                 FROM messages WHERE run_id = ?1 \
                                   AND thread_id = (SELECT thread_id FROM runs WHERE id = ?1) \
                                 ORDER BY created_at DESC, rowid DESC LIMIT ?2) \
                           ORDER BY created_at ASC, _seq ASC";
                let mut statement = connection
                    .prepare(sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![run_id, limit.clamp(1, 5000) as i64], |row| {
                        Ok(MessageRow {
                            id: row.get(0)?,
                            thread_id: row.get(1)?,
                            role: row.get(2)?,
                            parts: row.get(3)?,
                            tool_calls: row.get(4)?,
                            tool_call_id: row.get(5)?,
                            name: row.get(6)?,
                            created_at: row.get(7)?,
                            run_id: row.get(8)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // Runs
    pub async fn create_run(&self, id: RunId, thread_id: ThreadId, input: &str) -> Result<()> {
        self.create_run_with_parent(id, thread_id, input, None)
            .await
    }

    /// Create a run as a durable child of another run (for delegated agent execution).
    pub async fn create_run_with_parent(
        &self,
        id: RunId,
        thread_id: ThreadId,
        input: &str,
        parent_run_id: Option<RunId>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let input = input.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.execute(
                    // A run belongs to whoever owns its thread. The owner is inherited
                    // at write time so that no path can create an unowned run.
                    "INSERT INTO runs (id, thread_id, parent_run_id, state, input, created_at, owner_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'),
                             COALESCE((SELECT owner_id FROM threads WHERE id = ?2), '__legacy__'))",
                    params![id.to_string(), thread_id.to_string(), parent_run_id.map(|parent| parent.to_string()), RunState::Created.as_str(), input],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_event_in_conn(
                    &tx,
                    &EventRow {
                        id: EventId::new().to_string(),
                        run_id: id.to_string(),
                        seq: 0,
                        kind: "run.created".into(),
                        severity: Severity::Info.as_str().into(),
                        message: "Run created".into(),
                        payload: "{}".into(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    },
                )?;
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Create a pending approval for one exact model tool call. Repeating the same run/call is
    /// idempotent only when its digest matches; a call id cannot be rebound to different args.
    pub async fn create_tool_approval(
        &self,
        id: ApprovalId,
        run_id: RunId,
        thread_id: ThreadId,
        call_id: &str,
        tool: &str,
        args_json: &str,
        argument_digest: &str,
        risk: &str,
        reason: &str,
        expires_at: &str,
        checkpoint_json: &str,
    ) -> Result<ApprovalRow> {
        if call_id.is_empty() || call_id.len() > 256 || tool.is_empty() || tool.len() > 128 {
            return Err(PhoenixError::Invalid(
                "approval tool call identity is invalid".into(),
            ));
        }
        if args_json.len() > 2 * 1024 * 1024
            || reason.len() > 4096
            || expires_at.len() > 64
            || checkpoint_json.len() > 16 * 1024
        {
            return Err(PhoenixError::Invalid(
                "approval request exceeds its size limit".into(),
            ));
        }
        let pool = self.pool.clone();
        let call_id = call_id.to_string();
        let tool = tool.to_string();
        let args_json = args_json.to_string();
        let argument_digest = argument_digest.to_string();
        let risk = risk.to_string();
        let reason = reason.to_string();
        let expires_at = expires_at.to_string();
        let checkpoint_json = checkpoint_json.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let run = tx.query_row("SELECT state, cancel_requested, thread_id FROM runs WHERE id = ?1", params![run_id.to_string()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?, row.get::<_, String>(2)?)))
                    .optional().map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound { entity: "run", id: run_id.to_string() })?;
                if run.0 != RunState::Running.as_str() || run.1 || run.2 != thread_id.to_string() {
                    return Err(PhoenixError::Invalid("approval requires an active, uncancelled run in the same thread".into()));
                }
                RunState::Running.transition_to(RunState::AwaitingApproval)?;
                let existing = tx.query_row("SELECT id, argument_digest FROM approvals WHERE run_id = ?1 AND call_id = ?2 AND state IN ('pending','approved')", params![run_id.to_string(), call_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
                    .optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let approval_id = if let Some((existing_id, existing_digest)) = existing {
                    if existing_digest != argument_digest {
                        return Err(PhoenixError::PermissionDenied("tool call id is already bound to different arguments".into()));
                    }
                    existing_id
                } else {
                    tx.execute("INSERT INTO approvals (id, run_id, thread_id, call_id, tool, args_json, argument_digest, args_redacted, risk, reason, state, created_at_rfc3339, expires_at, owner_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '{}', ?8, ?9, 'pending', ?10, ?11, COALESCE((SELECT owner_id FROM runs WHERE id = ?2), '__legacy__'))", params![id.to_string(), run_id.to_string(), thread_id.to_string(), call_id, tool, args_json, argument_digest, risk, reason, chrono::Utc::now().to_rfc3339(), expires_at]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run_id.to_string(), seq: 0, kind: "approval.requested".into(), severity: Severity::Warn.as_str().into(), message: "Tool call is waiting for operator approval".into(), payload: serde_json::json!({"approval_id":id.to_string(),"tool":tool,"call_id":call_id,"risk":risk,"reason":reason,"argument_digest":argument_digest,"expires_at":expires_at}).to_string(), created_at: chrono::Utc::now().to_rfc3339() })?;
                    tx.execute("UPDATE runs SET state = 'awaiting_approval', checkpoint = ?1, updated_at = datetime('now') WHERE id = ?2 AND state = 'running'", params![checkpoint_json,run_id.to_string()]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run_id.to_string(), seq: 0, kind: "run.state_changed".into(), severity: Severity::Info.as_str().into(), message: "Run is awaiting a tool approval".into(), payload: serde_json::json!({"from":"running","to":"awaiting_approval"}).to_string(), created_at: chrono::Utc::now().to_rfc3339() })?;
                    id.to_string()
                };
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = connection.query_row("SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE id = ?1", params![approval_id], approval_row_from_sql).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        }).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn get_approval(&self, id: ApprovalId) -> Result<Option<ApprovalRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            connection.query_row("SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE id = ?1", params![id.to_string()], approval_row_from_sql).optional().map_err(|error| PhoenixError::Storage(error.to_string()))
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The approval bound to one tool call in one run.
    ///
    /// A clarification is parked as an approval, so the answer comes back through the
    /// same row. The lookup is by `(run, call)`, which is unique: a call may only be parked
    /// once.
    pub async fn get_approval_for_call(
        &self,
        run_id: &RunId,
        call_id: &str,
    ) -> Result<Option<ApprovalRow>> {
        let pool = self.pool.clone();
        let run_id = run_id.to_string();
        let call_id = call_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE run_id = ?1 AND call_id = ?2 ORDER BY created_at_rfc3339 DESC LIMIT 1",
                    params![run_id, call_id],
                    approval_row_from_sql,
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The pending approvals.
    pub async fn list_pending_approvals(&self, limit: usize) -> Result<Vec<ApprovalRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let expired = {
                let mut statement = tx.prepare("SELECT DISTINCT run_id FROM approvals WHERE state IN ('pending','approved') AND julianday(expires_at) <= julianday('now')").map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0)).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|error| PhoenixError::Storage(error.to_string()))?
            };
            tx.execute("UPDATE approvals SET state = 'expired', args_json = NULL WHERE state IN ('pending','approved') AND julianday(expires_at) <= julianday('now')", []).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            for run in expired {
                let state: Option<(String, bool)> = tx.query_row("SELECT state, cancel_requested FROM runs WHERE id = ?1", params![run], |row| Ok((row.get(0)?,row.get(1)?))).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if let Some((raw_state, cancelled)) = state {
                    if let Some(current) = RunState::parse(&raw_state).filter(|state| matches!(state, RunState::AwaitingApproval | RunState::Ready)) {
                        let target = if cancelled { RunState::Cancelled } else { RunState::Failed };
                        current.transition_to(target)?;
                        tx.execute("UPDATE runs SET state = ?1, ended_at = datetime('now'), updated_at = datetime('now'), error = COALESCE(error, 'approval request expired') WHERE id = ?2", params![target.as_str(),run]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                        append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run, seq: 0, kind: "run.state_changed".into(), severity: Severity::Warn.as_str().into(), message: format!("Run ended because approval expired: {}",target.as_str()), payload: serde_json::json!({"from":current.as_str(),"to":target.as_str(),"reason":"approval_expired"}).to_string(), created_at: chrono::Utc::now().to_rfc3339() })?;
                    }
                }
            }
            tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let mut statement = connection.prepare("SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE state = 'pending' AND julianday(expires_at) > julianday('now') ORDER BY created_at_rfc3339 LIMIT ?1").map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let rows = statement.query_map(params![limit.clamp(1, 200) as i64], approval_row_from_sql).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|error| PhoenixError::Storage(error.to_string()))
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Decide once. The immediate transaction fences duplicate decisions and makes stale/expired
    /// approvals fail closed; an allow never skips the runtime's current-policy recheck. A
    /// `scope` of `Some("session")` additionally records that the approval should become an
    /// in-memory session grant when it resumes.
    pub async fn decide_tool_approval(
        &self,
        id: ApprovalId,
        allow: bool,
        actor: &str,
        note: Option<&str>,
        scope: Option<&str>,
    ) -> Result<ApprovalRow> {
        if actor.trim().is_empty()
            || actor.len() > 128
            || note.is_some_and(|value| value.len() > 1024)
            || scope.is_some_and(|value| value != "session")
        {
            return Err(PhoenixError::Invalid(
                "approval actor, note, or scope is invalid".into(),
            ));
        }
        let pool = self.pool.clone();
        let actor = actor.trim().to_string();
        let note = note.map(str::to_string);
        let scope = scope.map(str::to_string);
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let approval = tx.query_row("SELECT run_id, state, expires_at, thread_id FROM approvals WHERE id = ?1", params![id.to_string()], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?, row.get::<_, Option<String>>(3)?))).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?.ok_or_else(|| PhoenixError::NotFound { entity: "approval", id: id.to_string() })?;
            if approval.1 != "pending" { return Err(PhoenixError::Invalid("approval has already been decided or is no longer usable".into())); }
            let expiry = approval.2.as_deref().unwrap_or_default();
            let run: (String, bool) = tx.query_row("SELECT state, cancel_requested FROM runs WHERE id = ?1", params![approval.0], |row| Ok((row.get(0)?, row.get(1)?))).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if run.0 != RunState::AwaitingApproval.as_str() || run.1 || chrono::DateTime::parse_from_rfc3339(expiry).map_or(true, |at| at <= chrono::Utc::now().fixed_offset()) {
                tx.execute("UPDATE approvals SET state = 'expired', args_json = NULL WHERE id = ?1 AND state = 'pending'", params![id.to_string()]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if run.0 == RunState::AwaitingApproval.as_str() {
                    let target = if run.1 { RunState::Cancelled } else { RunState::Failed };
                    RunState::AwaitingApproval.transition_to(target)?;
                    tx.execute("UPDATE runs SET state = ?1, ended_at = datetime('now'), updated_at = datetime('now'), error = COALESCE(error, ?2) WHERE id = ?3 AND state = 'awaiting_approval'", params![target.as_str(), if run.1 { "run cancelled while awaiting approval" } else { "approval request expired" }, approval.0]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: approval.0.clone(), seq: 0, kind: "run.state_changed".into(), severity: Severity::Warn.as_str().into(), message: format!("Run ended while awaiting approval: {}", target.as_str()), payload: serde_json::json!({"from":"awaiting_approval","to":target.as_str()}).to_string(), created_at: chrono::Utc::now().to_rfc3339() })?;
                }
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                return Err(PhoenixError::Invalid("approval is expired or its run is no longer awaiting approval".into()));
            }
            let target = if allow { "approved" } else { "denied" };
            let decided_at = chrono::Utc::now().to_rfc3339();
            tx.execute("UPDATE approvals SET state = ?1, actor = ?2, note = ?3, decided_at_rfc3339 = ?4, decided_at = datetime('now'), args_json = CASE WHEN ?1 = 'approved' THEN args_json ELSE NULL END, decision_scope = CASE WHEN ?1 = 'approved' THEN ?6 ELSE NULL END WHERE id = ?5 AND state = 'pending'", params![target, actor, note, decided_at, id.to_string(), scope]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let run_id: RunId = approval.0.parse().map_err(|error: phoenix_core::ids::IdParseError| PhoenixError::Storage(error.to_string()))?;
            append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run_id.to_string(), seq: 0, kind: "approval.decided".into(), severity: if allow { Severity::Info } else { Severity::Warn }.as_str().into(), message: if allow { "Tool call approved" } else { "Tool call denied" }.into(), payload: serde_json::json!({"approval_id":id.to_string(),"decision":target,"actor":actor,"note":note,"scope":scope,"argument_digest":tx.query_row("SELECT argument_digest FROM approvals WHERE id = ?1", params![id.to_string()], |row| row.get::<_, String>(0)).map_err(|error| PhoenixError::Storage(error.to_string()))?}).to_string(), created_at: decided_at.clone() })?;
            if approval.3.is_some() {
                tx.execute("UPDATE runs SET state = 'ready', updated_at = datetime('now') WHERE id = ?1 AND state = 'awaiting_approval'", params![run_id.to_string()]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run_id.to_string(), seq: 0, kind: "run.state_changed".into(), severity: Severity::Info.as_str().into(), message: "Run is ready to resume after approval decision".into(), payload: serde_json::json!({"from":"awaiting_approval","to":"ready"}).to_string(), created_at: decided_at })?;
            }
            let row = tx.query_row("SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE id = ?1", params![id.to_string()], approval_row_from_sql).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?; Ok(row)
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Atomically consume an approved request exactly once, deleting retained args before return.
    pub async fn consume_tool_approval(&self, id: ApprovalId) -> Result<ApprovalRow> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let row = tx.query_row("SELECT id, run_id, thread_id, call_id, tool, args_json, argument_digest, risk, reason, state, created_at_rfc3339, expires_at, decided_at_rfc3339, actor, consumed_at, decision_scope, note FROM approvals WHERE id = ?1", params![id.to_string()], approval_row_from_sql).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?.ok_or_else(|| PhoenixError::NotFound { entity: "approval", id: id.to_string() })?;
            if !matches!(row.state.as_str(), "approved" | "denied") || row.consumed_at.is_some() || (row.state == "approved" && row.args_json.is_none()) || row.expires_at.as_deref().and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()).is_none_or(|expiry| expiry <= chrono::Utc::now().fixed_offset()) {
                return Err(PhoenixError::PermissionDenied("approval is not resolved, is expired, or has already been consumed".into()));
            }
            let (state, cancelled): (String, bool) = tx.query_row("SELECT state, cancel_requested FROM runs WHERE id = ?1", params![row.run_id], |result| Ok((result.get(0)?, result.get(1)?))).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if state != RunState::Ready.as_str() || cancelled { return Err(PhoenixError::PermissionDenied("approved run is no longer ready to resume".into())); }
            RunState::Ready.transition_to(RunState::Running)?;
            tx.execute("UPDATE runs SET state = 'running', updated_at = datetime('now') WHERE id = ?1 AND state = 'ready'", params![row.run_id]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            tx.execute("UPDATE approvals SET state = 'consumed', consumed_at = ?1, args_json = NULL WHERE id = ?2 AND state IN ('approved','denied') AND consumed_at IS NULL", params![chrono::Utc::now().to_rfc3339(), id.to_string()]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let run_id: RunId = row.run_id.parse().map_err(|error: phoenix_core::ids::IdParseError| PhoenixError::Storage(error.to_string()))?;
            append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: run_id.to_string(), seq: 0, kind: "run.resumed".into(), severity: Severity::Info.as_str().into(), message: "Run resumed after approval".into(), payload: "{}".into(), created_at: chrono::Utc::now().to_rfc3339() })?;
            tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?; Ok(row)
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Revoke an approved call if runtime revalidation finds a stricter current policy/schema.
    pub async fn revoke_tool_approval(&self, id: ApprovalId, reason: &str) -> Result<()> {
        if reason.is_empty() || reason.len() > 1024 {
            return Err(PhoenixError::Invalid(
                "approval revocation reason is invalid".into(),
            ));
        }
        let pool = self.pool.clone();
        let reason = reason.to_string();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let run: String = tx.query_row("SELECT run_id FROM approvals WHERE id = ?1 AND state = 'approved'", params![id.to_string()], |row| row.get(0)).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?.ok_or_else(|| PhoenixError::PermissionDenied("approval is no longer revocable".into()))?;
            tx.execute("UPDATE approvals SET state = 'revoked', args_json = NULL WHERE id = ?1 AND state = 'approved'", params![id.to_string()]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let state: String = tx.query_row("SELECT state FROM runs WHERE id = ?1", params![run], |row| row.get(0)).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if state == RunState::Ready.as_str() {
                RunState::Ready.transition_to(RunState::Failed)?;
                tx.execute("UPDATE runs SET state = 'failed', ended_at = datetime('now'), updated_at = datetime('now'), error = ?1 WHERE id = ?2", params![reason,run]).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let run_id: RunId = run.parse().map_err(|error: phoenix_core::ids::IdParseError| PhoenixError::Storage(error.to_string()))?;
                append_event_in_conn(&tx,&EventRow{id:EventId::new().to_string(),run_id:run_id.to_string(),seq:0,kind:"approval.revoked".into(),severity:Severity::Warn.as_str().into(),message:"Approved call was revoked after revalidation".into(),payload:serde_json::json!({"approval_id":id.to_string(),"reason":reason}).to_string(),created_at:chrono::Utc::now().to_rfc3339()})?;
                append_event_in_conn(&tx,&EventRow{id:EventId::new().to_string(),run_id:run_id.to_string(),seq:0,kind:"run.state_changed".into(),severity:Severity::Warn.as_str().into(),message:"Run failed because the approved call no longer satisfies current policy".into(),payload:serde_json::json!({"from":"ready","to":"failed"}).to_string(),created_at:chrono::Utc::now().to_rfc3339()})?;
            }
            tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?; Ok(())
        })).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn expire_tool_approval(&self, id: ApprovalId) -> Result<bool> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || pool.with_conn(|connection| {
            let tx = connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let approval = tx.query_row("SELECT run_id, state, expires_at FROM approvals WHERE id = ?1", params![id.to_string()], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<String>>(2)?))).optional().map_err(|error| PhoenixError::Storage(error.to_string()))?.ok_or_else(||PhoenixError::NotFound{entity:"approval",id:id.to_string()})?;
            let expired = approval.2.as_deref().and_then(|value|chrono::DateTime::parse_from_rfc3339(value).ok()).is_none_or(|expiry|expiry<=chrono::Utc::now().fixed_offset());
            if !expired || !matches!(approval.1.as_str(),"pending"|"approved") { tx.commit().map_err(|error|PhoenixError::Storage(error.to_string()))?; return Ok(false); }
            tx.execute("UPDATE approvals SET state = 'expired', args_json = NULL WHERE id = ?1",params![id.to_string()]).map_err(|error|PhoenixError::Storage(error.to_string()))?;
            let run: (String,bool) = tx.query_row("SELECT state,cancel_requested FROM runs WHERE id = ?1",params![approval.0],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|error|PhoenixError::Storage(error.to_string()))?;
            let current=RunState::parse(&run.0).ok_or_else(||PhoenixError::Storage(format!("invalid run state: {}",run.0)))?;
            let is_parked=matches!(current,RunState::AwaitingApproval|RunState::Ready);
            if is_parked { let target=if run.1{RunState::Cancelled}else{RunState::Failed};current.transition_to(target)?;tx.execute("UPDATE runs SET state = ?1,ended_at = datetime('now'),updated_at = datetime('now'),error = COALESCE(error,'approval request expired') WHERE id = ?2",params![target.as_str(),approval.0]).map_err(|error|PhoenixError::Storage(error.to_string()))?;let run_id:RunId=approval.0.parse().map_err(|error:phoenix_core::ids::IdParseError|PhoenixError::Storage(error.to_string()))?;append_event_in_conn(&tx,&EventRow{id:EventId::new().to_string(),run_id:run_id.to_string(),seq:0,kind:"run.state_changed".into(),severity:Severity::Warn.as_str().into(),message:"Run ended because approval expired".into(),payload:serde_json::json!({"from":current.as_str(),"to":target.as_str()}).to_string(),created_at:chrono::Utc::now().to_rfc3339()})?;}
            tx.commit().map_err(|error|PhoenixError::Storage(error.to_string()))?;Ok(true)
        })).await.map_err(|error|PhoenixError::Internal(error.to_string()))?
    }

    /// Link a newly-created run to the live task attempt that owns it.
    pub async fn link_task_run_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        run_id: RunId,
    ) -> Result<()> {
        let worker_id = worker_id.trim().to_string();
        if worker_id.is_empty() || worker_id.len() > 128 {
            return Err(PhoenixError::Invalid(
                "worker id must contain 1 to 128 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now().to_rfc3339();
                let attempt: Option<i64> = tx
                    .query_row(
                        "SELECT attempts FROM tasks WHERE id = ?1 AND state = 'running' AND owner_agent = ?2 AND lease_expires_at > ?3",
                        params![task_id.to_string(), worker_id, now],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let attempt = attempt.ok_or_else(|| {
                    PhoenixError::PermissionDenied(
                        "task lease is stale or owned by another worker".into(),
                    )
                })?;
                let run_exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM runs WHERE id = ?1)",
                        params![run_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !run_exists {
                    return Err(PhoenixError::NotFound {
                        entity: "run",
                        id: run_id.to_string(),
                    });
                }
                tx.execute(
                    "INSERT INTO task_runs(task_id, run_id, attempt, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![task_id.to_string(), run_id.to_string(), attempt, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.run_linked",
                    Some(TaskState::Running),
                    Some(TaskState::Running),
                    Some(&worker_id),
                    serde_json::json!({"run_id":run_id.to_string(),"attempt":attempt}),
                    &now,
                )?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// List the runs linked to a task's attempts, newest attempt first (ties broken by link
    /// order), so callers can locate the most recently persisted turn diff.
    pub async fn list_task_run_ids(&self, task_id: TaskId) -> Result<Vec<RunId>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT run_id FROM task_runs WHERE task_id = ?1 ORDER BY attempt DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![task_id.to_string()], |row| row.get::<_, String>(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut runs = Vec::new();
                for row in rows {
                    let raw = row.map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let run_id = raw
                        .parse::<RunId>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    runs.push(run_id);
                }
                Ok(runs)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The payload of the most recent `turn.diff` event persisted for a run, if any.
    pub async fn latest_turn_diff(&self, run_id: RunId) -> Result<Option<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT payload FROM run_events WHERE run_id = ?1 AND kind = 'turn.diff' ORDER BY seq DESC LIMIT 1",
                        params![run_id.to_string()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn update_run_state(&self, id: RunId, state: RunState) -> Result<()> {
        let pool = self.pool.clone();
        let sid = state.as_str().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "UPDATE runs SET state = ?1, updated_at = datetime('now') WHERE id = ?2",
                    params![sid, id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Validate and persist a run transition together with its audit event.
    pub async fn transition_run_state(&self, id: RunId, next: RunState) -> Result<()> {
        self.transition_run_state_with_error(id, next, None).await
    }

    /// Atomically complete a run and persist its bounded final response for later collection.
    pub async fn complete_run_with_output(&self, id: RunId, output: &str) -> Result<()> {
        if output.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "run output must be at most 64 KiB".into(),
            ));
        }
        let output = output.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let current: Option<String> = tx
                    .query_row("SELECT state FROM runs WHERE id = ?1", params![id.to_string()], |row| row.get(0))
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let current = current.ok_or_else(|| PhoenixError::NotFound { entity: "run", id: id.to_string() })?;
                let current = RunState::parse(&current).ok_or_else(|| PhoenixError::Storage(format!("invalid persisted run state: {current}")))?;
                current.transition_to(RunState::Completed)?;
                let now = chrono::Utc::now().to_rfc3339();
                tx.execute(
                    "UPDATE runs SET state = 'completed', output = ?1, updated_at = ?2, ended_at = ?2, checkpoint = NULL WHERE id = ?3",
                    params![output, now, id.to_string()],
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_event_in_conn(&tx, &EventRow {
                    id: EventId::new().to_string(), run_id: id.to_string(), seq: 0,
                    kind: "run.state_changed".into(), severity: Severity::Info.as_str().into(),
                    message: "Run state changed from running to completed".into(),
                    payload: serde_json::json!({"from":current.as_str(),"to":"completed","has_output":true}).to_string(),
                    created_at: now,
                })?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        }).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Validate and persist a run transition, recording a bounded error message for terminal
    /// failures in the same transaction as the audit event.
    pub async fn transition_run_state_with_error(
        &self,
        id: RunId,
        next: RunState,
        error: Option<String>,
    ) -> Result<()> {
        if error.as_ref().is_some_and(|message| message.len() > 4096) {
            return Err(PhoenixError::Invalid(
                "run error message must be at most 4096 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<String> = tx
                    .query_row("SELECT state FROM runs WHERE id = ?1", params![id.to_string()], |row| row.get(0))
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = current.ok_or_else(|| PhoenixError::NotFound {
                    entity: "run",
                    id: id.to_string(),
                })?;
                let current = RunState::parse(&current).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted run state: {current}"))
                })?;
                current.transition_to(next)?;
                tx.execute(
                    "UPDATE runs SET state = ?1, updated_at = datetime('now'), started_at = CASE WHEN ?1 = 'running' AND started_at IS NULL THEN datetime('now') ELSE started_at END, ended_at = CASE WHEN ?2 = 1 THEN datetime('now') ELSE ended_at END, checkpoint = CASE WHEN ?2 = 1 THEN NULL ELSE checkpoint END, error = COALESCE(?4, error) WHERE id = ?3",
                    params![next.as_str(), i64::from(next.is_terminal()), id.to_string(), error],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_event_in_conn(
                    &tx,
                    &EventRow {
                        id: EventId::new().to_string(),
                        run_id: id.to_string(),
                        seq: 0,
                        kind: "run.state_changed".into(),
                        severity: Severity::Info.as_str().into(),
                        message: format!("Run state changed from {} to {}", current.as_str(), next.as_str()),
                        payload: serde_json::json!({"from": current.as_str(), "to": next.as_str()}).to_string(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    },
                )?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Persist an idempotent cancellation request and its journal entry atomically.
    pub async fn request_run_cancellation(&self, id: RunId) -> Result<()> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<(String, bool)> = tx
                    .query_row(
                        "SELECT state, cancel_requested FROM runs WHERE id = ?1",
                        params![id.to_string()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let (state, requested) = current.ok_or_else(|| PhoenixError::NotFound {
                    entity: "run",
                    id: id.to_string(),
                })?;
                let state = RunState::parse(&state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted run state: {state}"))
                })?;
                if state.is_terminal() {
                    return Err(PhoenixError::Invalid(
                        "cannot cancel a terminal run".into(),
                    ));
                }
                if !requested {
                    let park_state = matches!(state, RunState::AwaitingApproval | RunState::Ready);
                    let next_state = if park_state { Some(RunState::Cancelled) } else { None };
                    if let Some(next) = next_state {
                        state.transition_to(next)?;
                        tx.execute("UPDATE runs SET cancel_requested = 1, state = 'cancelled', ended_at = datetime('now'), updated_at = datetime('now'), error = COALESCE(error, 'run cancelled while awaiting resumption') WHERE id = ?1", params![id.to_string()]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        tx.execute("UPDATE approvals SET state = 'expired', args_json = NULL WHERE run_id = ?1 AND state IN ('pending','approved')", params![id.to_string()]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        append_event_in_conn(&tx, &EventRow { id: EventId::new().to_string(), run_id: id.to_string(), seq: 0, kind: "run.state_changed".into(), severity: Severity::Warn.as_str().into(), message: "Run cancelled while awaiting approval".into(), payload: serde_json::json!({"from":state.as_str(),"to":next.as_str()}).to_string(), created_at: chrono::Utc::now().to_rfc3339() })?;
                    } else {
                    tx.execute(
                        "UPDATE runs SET cancel_requested = 1, updated_at = datetime('now') WHERE id = ?1",
                        params![id.to_string()],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    }
                    append_event_in_conn(
                        &tx,
                        &EventRow {
                            id: EventId::new().to_string(),
                            run_id: id.to_string(),
                            seq: 0,
                            kind: "run.cancel_requested".into(),
                            severity: Severity::Warn.as_str().into(),
                            message: "Run cancellation requested".into(),
                            payload: "{}".into(),
                            created_at: chrono::Utc::now().to_rfc3339(),
                        },
                    )?;
                }
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Reconcile runs that were in flight when a previous process stopped.
    ///
    /// Reconcile runs left behind by a stopped process. Simple root chat runs with a persisted
    /// user message and no task, child-run, agent, or approval ownership are paused for explicit
    /// operator resumption. Other runs fail closed (or become cancelled when cancellation was
    /// requested), since their scheduler/parent/approval context cannot safely be reconstructed.
    /// The caller should invoke this once at startup before serving traffic.
    pub async fn recover_in_flight_runs(&self) -> Result<RunRecoverySummary> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let candidates = {
                    let mut statement = tx
                        .prepare("SELECT r.id, r.state, r.cancel_requested,
                            r.parent_run_id IS NOT NULL,
                            (
                                r.state = 'running' AND r.cancel_requested = 0
                                AND r.parent_run_id IS NULL AND r.goal_id IS NULL AND r.agent_id IS NULL
                                AND EXISTS (SELECT 1 FROM messages m WHERE m.run_id = r.id AND m.role = 'user')
                                AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = r.id)
                                AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.run_id = r.id AND a.state IN ('pending','approved'))
                            ) OR (
                                r.state = 'running' AND r.cancel_requested = 0
                                AND r.parent_run_id IS NOT NULL AND r.goal_id IS NULL AND r.agent_id IS NOT NULL
                                AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = r.id)
                                AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.run_id = r.id AND a.state IN ('pending','approved'))
                                AND EXISTS (SELECT 1 FROM bots b WHERE b.id = r.agent_id AND b.state IN ('active','sleeping') AND b.paused_at IS NULL)
                                AND EXISTS (
                                    WITH RECURSIVE ancestors(id, parent_run_id, goal_id, agent_id, state, cancel_requested) AS (
                                        SELECT p.id, p.parent_run_id, p.goal_id, p.agent_id, p.state, p.cancel_requested FROM runs p WHERE p.id = r.parent_run_id
                                        UNION
                                        SELECT p.id, p.parent_run_id, p.goal_id, p.agent_id, p.state, p.cancel_requested FROM runs p JOIN ancestors a ON p.id = a.parent_run_id
                                    )
                                    SELECT 1 FROM ancestors root
                                    WHERE root.parent_run_id IS NULL AND root.goal_id IS NULL AND root.agent_id IS NULL AND root.state = 'running' AND root.cancel_requested = 0
                                      AND EXISTS (SELECT 1 FROM messages m WHERE m.run_id = root.id AND m.role = 'user')
                                      AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = root.id)
                                      AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.run_id = root.id AND a.state IN ('pending','approved'))
                                      AND NOT EXISTS (SELECT 1 FROM ancestors a WHERE a.state != 'running' OR a.cancel_requested != 0 OR a.goal_id IS NOT NULL OR (a.parent_run_id IS NULL AND a.agent_id IS NOT NULL) OR (a.parent_run_id IS NOT NULL AND a.agent_id IS NULL) OR EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = a.id) OR EXISTS (SELECT 1 FROM approvals ap WHERE ap.run_id = a.id AND ap.state IN ('pending','approved')) OR (a.agent_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM bots b WHERE b.id = a.agent_id AND b.state IN ('active','sleeping') AND b.paused_at IS NULL)))
                                )
                            )
                            FROM runs r WHERE r.state NOT IN ('completed','failed','cancelled','paused')")
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = statement
                        .query_map([], |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, bool>(2)?,
                                row.get::<_, bool>(3)?,
                                row.get::<_, bool>(4)?,
                            ))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                };
                let now = chrono::Utc::now().to_rfc3339();
                let mut summary = RunRecoverySummary::default();
                for (run_id, raw_state, cancel_requested, has_parent, resumable_chat) in candidates {
                    let current = RunState::parse(&raw_state).ok_or_else(|| {
                        PhoenixError::Storage(format!(
                            "invalid persisted run state: {raw_state}"
                        ))
                    })?;
                    let (target, reason) = if resumable_chat && has_parent {
                        (RunState::Paused, "process stopped during a resumable subagent run")
                    } else if resumable_chat {
                        (RunState::Paused, "process stopped during a resumable root chat run")
                    } else if cancel_requested {
                        (
                            RunState::Cancelled,
                            "cancellation was requested before the process stopped",
                        )
                    } else {
                        (
                            RunState::Failed,
                            "process stopped while the run was in flight",
                        )
                    };
                    // The transition table allows every non-terminal state to reach a terminal one.
                    current.transition_to(target)?;
                    tx.execute(
                        "UPDATE runs SET state = ?1, updated_at = datetime('now'), ended_at = CASE WHEN ?1 = 'paused' THEN NULL ELSE datetime('now') END, error = CASE WHEN ?1 = 'paused' THEN error ELSE COALESCE(error, ?2) END WHERE id = ?3",
                        params![target.as_str(), reason, run_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    // A run paused for approval keeps its parked approvals: resuming it is
                    // the whole point of the paused state. A terminal run has nothing left
                    // to resume, so its approvals are expired and their arguments erased.
                    if target != RunState::Paused {
                        tx.execute("UPDATE approvals SET state = 'expired', args_json = NULL WHERE run_id = ?1 AND state IN ('pending','approved')", params![run_id]).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    }
                    // A tool call that was in flight when the process stopped may already
                    // have taken effect. Its side effect is marked unknown so a human
                    // reconciles it instead of the runtime retrying it blindly.
                    tx.execute(
                        "UPDATE side_effects SET status = 'unknown' WHERE run_id = ?1 AND status = 'pending'",
                        params![run_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    append_event_in_conn(
                        &tx,
                        &EventRow {
                            id: EventId::new().to_string(),
                            run_id: run_id.clone(),
                            seq: 0,
                            kind: "run.recovered".into(),
                            severity: Severity::Warn.as_str().into(),
                            message: format!("Recovered interrupted run: {} -> {}", current.as_str(), target.as_str()),
                            payload: serde_json::json!({
                                "from": current.as_str(),
                                "to": target.as_str(),
                                "reason": reason,
                                "resumable": target == RunState::Paused,
                            })
                            .to_string(),
                            created_at: now.clone(),
                        },
                    )?;
                    if target == RunState::Paused {
                        summary.resumable += 1;
                    } else if target == RunState::Cancelled {
                        summary.cancelled += 1;
                    } else {
                        summary.failed += 1;
                    }
                }
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(summary)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_run(&self, id: RunId) -> Result<Option<RunRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, thread_id, goal_id, parent_run_id, agent_id, state, input, output, error, model, created_at, started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, cancel_requested, checkpoint, failure_class FROM runs WHERE id = ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                stmt.query_row(params![id.to_string()], |row| {
                    Ok(RunRow {
                        id: row.get(0)?,
                        thread_id: row.get(1)?,
                        goal_id: row.get(2)?,
                        parent_run_id: row.get(3)?,
                        agent_id: row.get(4)?,
                        state: row.get(5)?,
                        input: row.get(6)?,
                        output: row.get(7)?,
                        error: row.get(8)?,
                        model: row.get(9)?,
                        created_at: row.get(10)?,
                        started_at: row.get(11)?,
                        ended_at: row.get(12)?,
                        steps: row.get(13)?,
                        tokens_in: row.get(14)?,
                        tokens_out: row.get(15)?,
                        cost_micros: row.get(16)?,
                        cancel_requested: row.get(17)?,
                        checkpoint: row.get(18)?, failure_class: row.get(19)?,
                    })
                }).optional().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Record the class of the failure that stopped a run.
    ///
    /// The class is stored next to the free-form message: the message says what happened,
    /// the class says what kind of thing it was. A run that did not fail has no class.
    pub async fn set_run_failure_class(&self, id: RunId, class: &str) -> Result<bool> {
        if class.trim().is_empty() || class.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a failure class must be 1-64 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let class = class.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE runs SET failure_class = ?2 WHERE id = ?1 AND state IN ('failed','cancelled')",
                        params![id, class],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count tool dispatches for a run and all descendants, used to reconstruct ancestor limits.
    pub async fn subtree_tool_call_count(&self, id: RunId) -> Result<u64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let count: i64 = connection
                    .query_row(
                        "WITH RECURSIVE run_tree(id) AS (
                            SELECT id FROM runs WHERE id = ?1
                            UNION
                            SELECT child.id FROM runs child JOIN run_tree parent ON child.parent_run_id = parent.id
                        )
                        SELECT COUNT(*) FROM run_events e JOIN run_tree r ON r.id = e.run_id WHERE e.kind = 'tool.requested'",
                        params![id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count.max(0) as u64)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Confirm that a paused run still satisfies startup recovery's safe-resume rules.
    pub async fn is_resumable_root_chat(&self, id: RunId) -> Result<bool> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT EXISTS (
                            SELECT 1 FROM runs r
                            WHERE r.id = ?1 AND r.state = 'paused' AND r.cancel_requested = 0
                              AND r.parent_run_id IS NULL AND r.goal_id IS NULL AND r.agent_id IS NULL
                              AND EXISTS (SELECT 1 FROM messages m WHERE m.run_id = r.id AND m.role = 'user')
                              AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = r.id)
                              AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.run_id = r.id AND a.state IN ('pending','approved'))
                        )",
                        params![id.to_string()],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Check that a paused child run and every persisted ancestor can safely resume together.
    pub async fn is_resumable_subagent(&self, id: RunId) -> Result<bool> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "WITH RECURSIVE ancestors(id, parent_run_id, goal_id, agent_id, state, cancel_requested) AS (
                            SELECT p.id, p.parent_run_id, p.goal_id, p.agent_id, p.state, p.cancel_requested
                            FROM runs child JOIN runs p ON p.id = child.parent_run_id
                            WHERE child.id = ?1
                            UNION
                            SELECT p.id, p.parent_run_id, p.goal_id, p.agent_id, p.state, p.cancel_requested
                            FROM runs p JOIN ancestors a ON p.id = a.parent_run_id
                        )
                        SELECT EXISTS (
                            SELECT 1 FROM runs child
                            WHERE child.id = ?1 AND child.state = 'paused' AND child.cancel_requested = 0
                              AND child.parent_run_id IS NOT NULL AND child.goal_id IS NULL AND child.agent_id IS NOT NULL
                              AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = child.id)
                              AND NOT EXISTS (SELECT 1 FROM approvals ap WHERE ap.run_id = child.id AND ap.state IN ('pending','approved'))
                              AND EXISTS (SELECT 1 FROM bots b WHERE b.id = child.agent_id AND b.state IN ('active','sleeping') AND b.paused_at IS NULL)
                              AND EXISTS (
                                  SELECT 1 FROM ancestors root
                                  WHERE root.parent_run_id IS NULL AND root.goal_id IS NULL AND root.agent_id IS NULL
                                    AND root.state = 'paused' AND root.cancel_requested = 0
                                    AND EXISTS (SELECT 1 FROM messages m WHERE m.run_id = root.id AND m.role = 'user')
                                    AND NOT EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = root.id)
                                    AND NOT EXISTS (SELECT 1 FROM approvals ap WHERE ap.run_id = root.id AND ap.state IN ('pending','approved'))
                              )
                              AND NOT EXISTS (
                                  SELECT 1 FROM ancestors a
                                  WHERE a.state != 'paused' OR a.cancel_requested != 0 OR a.goal_id IS NOT NULL
                                    OR (a.parent_run_id IS NULL AND a.agent_id IS NOT NULL)
                                    OR (a.parent_run_id IS NOT NULL AND a.agent_id IS NULL)
                                    OR EXISTS (SELECT 1 FROM task_runs tr WHERE tr.run_id = a.id)
                                    OR EXISTS (SELECT 1 FROM approvals ap WHERE ap.run_id = a.id AND ap.state IN ('pending','approved'))
                                    OR (a.agent_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM bots b WHERE b.id = a.agent_id AND b.state IN ('active','sleeping') AND b.paused_at IS NULL))
                              )
                        )",
                        params![id.to_string()],
                        |row| row.get::<_, bool>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List direct child runs created by Swarms-style delegation/handoff, oldest first.
    pub async fn list_child_runs(&self, parent_run_id: RunId, limit: usize) -> Result<Vec<RunRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 128) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT id, thread_id, goal_id, parent_run_id, agent_id, state, input, output, error, model, created_at, started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, cancel_requested, checkpoint, failure_class FROM runs WHERE parent_run_id = ?1 ORDER BY created_at ASC, id ASC LIMIT ?2")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![parent_run_id.to_string(), limit], |row| {
                        Ok(RunRow {
                            id: row.get(0)?, thread_id: row.get(1)?, goal_id: row.get(2)?,
                            parent_run_id: row.get(3)?, agent_id: row.get(4)?, state: row.get(5)?,
                            input: row.get(6)?, output: row.get(7)?, error: row.get(8)?,
                            model: row.get(9)?, created_at: row.get(10)?, started_at: row.get(11)?,
                            ended_at: row.get(12)?, steps: row.get(13)?, tokens_in: row.get(14)?,
                            tokens_out: row.get(15)?, cost_micros: row.get(16)?,
                            cancel_requested: row.get(17)?, checkpoint: row.get(18)?, failure_class: row.get(19)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List direct child runs with their latest bounded progress event for a live roster view.
    pub async fn list_child_run_activity(
        &self,
        parent_run_id: RunId,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 128) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT child.id, child.thread_id, child.goal_id, child.parent_run_id, child.agent_id, child.state, child.input, child.output, child.error, child.model, child.created_at, child.started_at, child.ended_at, child.steps, child.tokens_in, child.tokens_out, child.cost_micros, child.cancel_requested, child.checkpoint, progress.payload, progress.created_at FROM runs child LEFT JOIN run_events progress ON progress.run_id = child.id AND progress.kind = 'agent.progress' AND progress.seq = (SELECT MAX(latest.seq) FROM run_events latest WHERE latest.run_id = child.id AND latest.kind = 'agent.progress') WHERE child.parent_run_id = ?1 ORDER BY child.created_at ASC, child.id ASC LIMIT ?2",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map(
                    params![parent_run_id.to_string(), limit],
                    |row| {
                        Ok(ChildRunActivity {
                            run: RunRow {
                                id: row.get(0)?, thread_id: row.get(1)?, goal_id: row.get(2)?,
                                parent_run_id: row.get(3)?, agent_id: row.get(4)?, state: row.get(5)?,
                                input: row.get(6)?, output: row.get(7)?, error: row.get(8)?,
                                model: row.get(9)?, created_at: row.get(10)?, started_at: row.get(11)?,
                                ended_at: row.get(12)?, steps: row.get(13)?, tokens_in: row.get(14)?,
                                tokens_out: row.get(15)?, cost_micros: row.get(16)?,
                                cancel_requested: row.get(17)?, checkpoint: row.get(18)?, failure_class: row.get(19)?,
                            },
                            latest_progress_payload: row.get(19)?,
                            latest_progress_at: row.get(20)?,
                        })
                    },
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a stable page of child runs after `(created_at, id)` for full subtree traversal.
    pub async fn list_child_run_activity_page(
        &self,
        parent_run_id: RunId,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> Result<Vec<ChildRunActivity>> {
        let pool = self.pool.clone();
        let after = after.map(|(created_at, id)| (created_at.to_string(), id.to_string()));
        let limit = limit.clamp(1, 128) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT child.id, child.thread_id, child.goal_id, child.parent_run_id, child.agent_id, child.state, child.input, child.output, child.error, child.model, child.created_at, child.started_at, child.ended_at, child.steps, child.tokens_in, child.tokens_out, child.cost_micros, child.cancel_requested, child.checkpoint, child.failure_class, progress.payload, progress.created_at FROM runs child LEFT JOIN run_events progress ON progress.run_id = child.id AND progress.kind = 'agent.progress' AND progress.seq = (SELECT MAX(latest.seq) FROM run_events latest WHERE latest.run_id = child.id AND latest.kind = 'agent.progress') WHERE child.parent_run_id = ?1 AND (?2 IS NULL OR child.created_at > ?2 OR (child.created_at = ?2 AND child.id > ?3)) ORDER BY child.created_at ASC, child.id ASC LIMIT ?4",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map(
                    params![parent_run_id.to_string(), after.as_ref().map(|cursor| &cursor.0), after.as_ref().map(|cursor| &cursor.1), limit],
                    |row| {
                        Ok(ChildRunActivity {
                            run: RunRow {
                                id: row.get(0)?, thread_id: row.get(1)?, goal_id: row.get(2)?,
                                parent_run_id: row.get(3)?, agent_id: row.get(4)?, state: row.get(5)?,
                                input: row.get(6)?, output: row.get(7)?, error: row.get(8)?,
                                model: row.get(9)?, created_at: row.get(10)?, started_at: row.get(11)?,
                                ended_at: row.get(12)?, steps: row.get(13)?, tokens_in: row.get(14)?,
                                tokens_out: row.get(15)?, cost_micros: row.get(16)?,
                                cancel_requested: row.get(17)?, checkpoint: row.get(18)?, failure_class: row.get(19)?,
                            },
                            latest_progress_payload: row.get(20)?,
                            latest_progress_at: row.get(21)?,
                        })
                    },
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every run, including the ones that reached a terminal state.
    ///
    /// The operations surfaces report on finished work as well as live work, so they need the
    /// whole journal rather than only the active runs.
    pub async fn list_runs(&self, limit: usize) -> Result<Vec<RunRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, thread_id, goal_id, parent_run_id, agent_id, state, input, output, error, model, created_at, started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, cancel_requested, checkpoint, failure_class FROM runs ORDER BY created_at DESC LIMIT ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![limit as i64], |row| {
                    Ok(RunRow {
                        id: row.get(0)?,
                        thread_id: row.get(1)?,
                        goal_id: row.get(2)?,
                        parent_run_id: row.get(3)?,
                        agent_id: row.get(4)?,
                        state: row.get(5)?,
                        input: row.get(6)?,
                        output: row.get(7)?,
                        error: row.get(8)?,
                        model: row.get(9)?,
                        created_at: row.get(10)?,
                        started_at: row.get(11)?,
                        ended_at: row.get(12)?,
                        steps: row.get(13)?,
                        tokens_in: row.get(14)?,
                        tokens_out: row.get(15)?,
                        cost_micros: row.get(16)?,
                        cancel_requested: row.get::<_, i64>(17)? != 0,
                        checkpoint: row.get(18)?, failure_class: row.get(19)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let mut out = Vec::new();
                for row in rows { out.push(row.map_err(|e| PhoenixError::Storage(e.to_string()))?); }
                Ok(out)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_active_runs(&self) -> Result<Vec<RunRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, thread_id, goal_id, parent_run_id, agent_id, state, input, output, error, model, created_at, started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, cancel_requested, checkpoint, failure_class FROM runs WHERE state NOT IN ('completed','failed','cancelled') ORDER BY created_at DESC").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map([], |row| {
                    Ok(RunRow {
                        id: row.get(0)?,
                        thread_id: row.get(1)?,
                        goal_id: row.get(2)?,
                        parent_run_id: row.get(3)?,
                        agent_id: row.get(4)?,
                        state: row.get(5)?,
                        input: row.get(6)?,
                        output: row.get(7)?,
                        error: row.get(8)?,
                        model: row.get(9)?,
                        created_at: row.get(10)?,
                        started_at: row.get(11)?,
                        ended_at: row.get(12)?,
                        steps: row.get(13)?,
                        tokens_in: row.get(14)?,
                        tokens_out: row.get(15)?,
                        cost_micros: row.get(16)?,
                        cancel_requested: row.get(17)?,
                        checkpoint: row.get(18)?, failure_class: row.get(19)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Most recent runs in one thread, newest first.
    pub async fn list_runs_for_thread(
        &self,
        thread_id: ThreadId,
        limit: usize,
    ) -> Result<Vec<RunRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 500) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, thread_id, goal_id, parent_run_id, agent_id, state, input, output, error, model, created_at, started_at, ended_at, steps, tokens_in, tokens_out, cost_micros, cancel_requested, checkpoint, failure_class FROM runs WHERE thread_id = ?1 ORDER BY created_at DESC LIMIT ?2").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![thread_id.to_string(), limit], |row| {
                    Ok(RunRow {
                        id: row.get(0)?,
                        thread_id: row.get(1)?,
                        goal_id: row.get(2)?,
                        parent_run_id: row.get(3)?,
                        agent_id: row.get(4)?,
                        state: row.get(5)?,
                        input: row.get(6)?,
                        output: row.get(7)?,
                        error: row.get(8)?,
                        model: row.get(9)?,
                        created_at: row.get(10)?,
                        started_at: row.get(11)?,
                        ended_at: row.get(12)?,
                        steps: row.get(13)?,
                        tokens_in: row.get(14)?,
                        tokens_out: row.get(15)?,
                        cost_micros: row.get(16)?,
                        cancel_requested: row.get(17)?,
                        checkpoint: row.get(18)?, failure_class: row.get(19)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Events
    pub async fn insert_event(&self, event: &EventRow) -> Result<()> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO run_events (id, run_id, seq, kind, severity, message, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        event.id,
                        event.run_id,
                        event.seq,
                        event.kind,
                        event.severity,
                        event.message,
                        event.payload,
                        event.created_at,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Append an event with its sequence allocated under a SQLite write transaction.
    /// The caller-provided sequence is ignored to prevent concurrent writers from racing.
    pub async fn append_event(&self, event: &EventRow) -> Result<i64> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let seq = append_event_in_conn(&tx, &event)?;
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(seq)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Persist bounded progress from a delegated child. Admission is serialized with an
    /// immediate transaction so concurrent model tool calls cannot exceed the per-run cap.
    /// Returns `false` when the note was rate limited or the cap was reached.
    pub async fn append_agent_progress(&self, run_id: RunId, note: &str) -> Result<bool> {
        const MAX_NOTE_BYTES: usize = 1024;
        const MAX_NOTES_PER_RUN: i64 = 32;
        const MIN_INTERVAL_MS: i64 = 1000;
        if note.trim().is_empty() || note.len() > MAX_NOTE_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "progress note must contain 1..={MAX_NOTE_BYTES} non-whitespace bytes"
            )));
        }
        let pool = self.pool.clone();
        let note = note.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let run = run_id.to_string();
                let count: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM run_events WHERE run_id = ?1 AND kind = 'agent.progress'",
                        params![run],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if count >= MAX_NOTES_PER_RUN {
                    tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(false);
                }
                let latest: Option<String> = tx
                    .query_row(
                        "SELECT created_at FROM run_events WHERE run_id = ?1 AND kind = 'agent.progress' ORDER BY seq DESC LIMIT 1",
                        params![run],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = chrono::Utc::now();
                if latest
                    .as_deref()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .is_some_and(|last| (now - last.with_timezone(&chrono::Utc)).num_milliseconds() < MIN_INTERVAL_MS)
                {
                    tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(false);
                }
                let event = EventRow {
                    id: EventId::new().to_string(),
                    run_id: run.clone(),
                    seq: 0,
                    kind: "agent.progress".into(),
                    severity: Severity::Info.as_str().into(),
                    message: "Delegated agent progress".into(),
                    payload: serde_json::json!({"note": note}).to_string(),
                    created_at: now.to_rfc3339(),
                };
                append_event_in_conn(&tx, &event)?;
                tx.commit().map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a heartbeat from a delegated agent.
    ///
    /// A heartbeat is deliberately not a progress note: a long-running child must still show
    /// that it is alive after the progress-note budget (32) is spent. The same one-second
    /// floor applies, so a caller cannot flood the event table.
    pub async fn append_agent_heartbeat(&self, run_id: RunId, note: &str) -> Result<bool> {
        const MAX_NOTE_BYTES: usize = 1024;
        const MIN_INTERVAL_MS: i64 = 1000;
        if note.trim().is_empty() || note.len() > MAX_NOTE_BYTES {
            return Err(PhoenixError::Invalid(format!(
                "heartbeat note must contain 1..={MAX_NOTE_BYTES} non-whitespace bytes"
            )));
        }
        let pool = self.pool.clone();
        let note = note.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let run = run_id.to_string();
                let latest: Option<String> = tx
                    .query_row(
                        "SELECT created_at FROM run_events WHERE run_id = ?1 AND kind = 'agent.heartbeat' ORDER BY seq DESC LIMIT 1",
                        params![run],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = chrono::Utc::now();
                if latest
                    .as_deref()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .is_some_and(|last| {
                        (now - last.with_timezone(&chrono::Utc)).num_milliseconds() < MIN_INTERVAL_MS
                    })
                {
                    tx.commit()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(false);
                }
                let event = EventRow {
                    id: EventId::new().to_string(),
                    run_id: run.clone(),
                    seq: 0,
                    kind: "agent.heartbeat".into(),
                    severity: Severity::Info.as_str().into(),
                    message: "Delegated agent heartbeat".into(),
                    payload: serde_json::json!({"note": note}).to_string(),
                    created_at: now.to_rfc3339(),
                };
                append_event_in_conn(&tx, &event)?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_events(&self, run_id: RunId, limit: usize) -> Result<Vec<EventRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, run_id, seq, kind, severity, message, payload, created_at FROM run_events WHERE run_id = ?1 ORDER BY seq ASC LIMIT ?2",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map(params![run_id.to_string(), limit as i64], |row| {
                    Ok(EventRow {
                        id: row.get(0)?,
                        run_id: row.get(1)?,
                        seq: row.get(2)?,
                        kind: row.get(3)?,
                        severity: row.get(4)?,
                        message: row.get(5)?,
                        payload: row.get(6)?,
                        created_at: row.get(7)?,
                    })
                }).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Return a bounded page of persisted run events strictly after `after_seq`.
    /// The cursor is exclusive so clients can safely reconnect with the last event ID they saw.
    pub async fn list_events_after(
        &self,
        run_id: RunId,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<EventRow>> {
        if after_seq < 0 {
            return Err(PhoenixError::Invalid(
                "event cursor must be non-negative".into(),
            ));
        }
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 1000) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, run_id, seq, kind, severity, message, payload, created_at FROM run_events WHERE run_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement.query_map(params![run_id.to_string(), after_seq, limit], |row| {
                    Ok(EventRow {
                        id: row.get(0)?, run_id: row.get(1)?, seq: row.get(2)?,
                        kind: row.get(3)?, severity: row.get(4)?, message: row.get(5)?,
                        payload: row.get(6)?, created_at: row.get(7)?,
                    })
                }).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        }).await.map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Current highest persisted event sequence, or zero when a run has no events.
    pub async fn latest_event_seq(&self, run_id: RunId) -> Result<i64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) FROM run_events WHERE run_id = ?1",
                        params![run_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
    pub async fn next_event_seq(&self, run_id: RunId) -> Result<i64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let count: i64 = c
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
                        params![run_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(count)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Tasks
    pub async fn insert_task(&self, task: &TaskRow) -> Result<()> {
        let pool = self.pool.clone();
        let task = task.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let goal_exists: bool = c
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM goals WHERE id = ?1)",
                        params![task.goal_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !goal_exists {
                    return Err(PhoenixError::NotFound {
                        entity: "goal",
                        id: task.goal_id.clone(),
                    });
                }
                c.execute(
                    "INSERT INTO tasks (id, goal_id, parent_id, title, description, role, state, priority, acceptance, max_attempts, model, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, datetime('now'))",
                    params![
                        task.id, task.goal_id, task.parent_id, task.title, task.description,
                        task.role, task.state, task.priority, task.acceptance, task.max_attempts, task.model,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn update_task_state(&self, id: TaskId, state: TaskState) -> Result<()> {
        if matches!(
            state,
            TaskState::Running
                | TaskState::Retrying
                | TaskState::Verifying
                | TaskState::Completed
                | TaskState::Failed
                | TaskState::Cancelled
                | TaskState::Skipped
        ) {
            return Err(PhoenixError::Invalid(
                "worker-owned task states require a live scheduler lease and the corresponding worker operation".into(),
            ));
        }
        let pool = self.pool.clone();
        let sid = state.as_str().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<String> = tx
                    .query_row("SELECT state FROM tasks WHERE id = ?1", params![id.to_string()], |row| row.get(0))
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = current.ok_or_else(|| PhoenixError::NotFound { entity: "task", id: id.to_string() })?;
                let current = TaskState::parse(&current).ok_or_else(|| PhoenixError::Storage(format!("invalid persisted task state: {current}")))?;
                current.transition_to(state)?;
                if state == TaskState::Ready {
                    let unfinished_dependencies: i64 = tx
                        .query_row(
                            "SELECT COUNT(*) FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = ?1 AND dependency.state NOT IN ('completed', 'skipped')",
                            params![id.to_string()],
                            |row| row.get(0),
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if unfinished_dependencies > 0 {
                        return Err(PhoenixError::Invalid(
                            "task dependencies must complete successfully before the task becomes ready".into(),
                        ));
                    }
                }
                let now = chrono::Utc::now().to_rfc3339();
                tx.execute(
                    "UPDATE tasks SET state = ?1, updated_at = ?3, started_at = CASE WHEN ?1 = 'running' AND started_at IS NULL THEN ?3 ELSE started_at END, ended_at = CASE WHEN ?2 = 1 THEN ?3 ELSE ended_at END WHERE id = ?4",
                    params![sid, i64::from(state.is_terminal()), now, id.to_string()],
                ).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    id,
                    "task.state_changed",
                    Some(current),
                    Some(state),
                    None,
                    serde_json::json!({}),
                    &now,
                )?;
                if state.is_terminal() {
                    resolve_task_routes_in_conn(&tx, id, None, &now)?;
                }
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Request task cancellation. Non-running tasks are cancelled immediately; running tasks
    /// retain their lease until the owning worker observes the request and stops the executor.
    pub async fn request_task_cancellation(&self, id: TaskId) -> Result<TaskCancellationStatus> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let row: Option<(String, bool)> = tx
                    .query_row(
                        "SELECT state, cancel_requested FROM tasks WHERE id = ?1",
                        params![id.to_string()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let (raw_state, requested) = row.ok_or_else(|| PhoenixError::NotFound {
                    entity: "task",
                    id: id.to_string(),
                })?;
                let current = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                if current == TaskState::Cancelled {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(TaskCancellationStatus::AlreadyCancelled);
                }
                if current.is_terminal() {
                    return Err(PhoenixError::Invalid(
                        "cannot cancel a terminal task".into(),
                    ));
                }
                if requested {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(TaskCancellationStatus::Requested);
                }

                let now = chrono::Utc::now().to_rfc3339();
                if current == TaskState::Running {
                    tx.execute(
                        "UPDATE tasks SET cancel_requested = 1, updated_at = ?1 WHERE id = ?2 AND state = 'running'",
                        params![now, id.to_string()],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    append_task_event_in_conn(
                        &tx,
                        id,
                        "task.cancel_requested",
                        Some(current),
                        Some(current),
                        None,
                        serde_json::json!({"status":"requested"}),
                        &now,
                    )?;
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(TaskCancellationStatus::Requested);
                }

                let cancelled = current.transition_to(TaskState::Cancelled)?;
                tx.execute(
                    "UPDATE tasks SET state = 'cancelled', cancel_requested = 1, error = 'cancelled by operator', owner_agent = NULL, lease_expires_at = NULL, updated_at = ?1, ended_at = ?1 WHERE id = ?2",
                    params![now, id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    id,
                    "task.cancelled",
                    Some(current),
                    Some(cancelled),
                    None,
                    serde_json::json!({"status":"cancelled_before_execution"}),
                    &now,
                )?;
                resolve_task_routes_in_conn(&tx, id, None, &now)?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(TaskCancellationStatus::Cancelled)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Check for an operator request while the caller still owns this running attempt.
    pub async fn task_cancellation_requested(
        &self,
        id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let worker_id = worker_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT cancel_requested FROM tasks WHERE id = ?1 AND state = 'running' AND owner_agent = ?2 AND attempts = ?3",
                        params![id.to_string(), worker_id, attempt],
                        |row| row.get::<_, bool>(0),
                    )
                    .optional()
                    .map(|requested| requested.unwrap_or(false))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Finalize an operator cancellation under the same worker fence as completion/failure.
    pub async fn finish_task_cancellation(
        &self,
        id: TaskId,
        worker_id: &str,
        attempt: i64,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let worker_id = worker_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<String> = tx
                    .query_row(
                        "SELECT state FROM tasks WHERE id = ?1 AND owner_agent = ?2 AND attempts = ?3 AND cancel_requested = 1",
                        params![id.to_string(), worker_id, attempt],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let raw_state = current.ok_or_else(|| {
                    PhoenixError::PermissionDenied(
                        "task cancellation is stale or owned by another worker".into(),
                    )
                })?;
                let current = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                if current != TaskState::Running {
                    return Err(PhoenixError::Invalid(
                        "only a running task can be finalized by its worker".into(),
                    ));
                }
                let cancelled = current.transition_to(TaskState::Cancelled)?;
                let now = chrono::Utc::now().to_rfc3339();
                tx.execute(
                    "UPDATE tasks SET state = 'cancelled', error = 'cancelled by operator', owner_agent = NULL, lease_expires_at = NULL, updated_at = ?1, ended_at = ?1 WHERE id = ?2",
                    params![now, id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    id,
                    "task.cancelled",
                    Some(current),
                    Some(cancelled),
                    Some(&worker_id),
                    serde_json::json!({"status":"executor_stopped"}),
                    &now,
                )?;
                resolve_task_routes_in_conn(&tx, id, None, &now)?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_task(&self, id: TaskId) -> Result<Option<TaskRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, goal_id, parent_id, title, description, role, state, priority, acceptance, result, error, attempts, max_attempts, model, created_at, updated_at, started_at, ended_at, tokens_in, tokens_out, cost_micros, owner_agent FROM tasks WHERE id = ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                stmt.query_row(params![id.to_string()], |row| {
                    Ok(TaskRow {
                        id: row.get(0)?,
                        goal_id: row.get(1)?,
                        parent_id: row.get(2)?,
                        title: row.get(3)?,
                        description: row.get(4)?,
                        role: row.get(5)?,
                        state: row.get(6)?,
                        priority: row.get(7)?,
                        acceptance: row.get(8)?,
                        result: row.get(9)?,
                        error: row.get(10)?,
                        attempts: row.get(11)?,
                        max_attempts: row.get(12)?,
                        model: row.get(13)?,
                        created_at: row.get(14)?,
                        updated_at: row.get(15)?,
                        started_at: row.get(16)?,
                        ended_at: row.get(17)?,
                        tokens_in: row.get(18)?,
                        tokens_out: row.get(19)?,
                        cost_micros: row.get(20)?,
                        owner_agent: row.get(21)?,
                    })
                }).optional().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Replace a task's dependency list atomically after validating goal scope and acyclicity.
    pub async fn set_task_dependencies(
        &self,
        task_id: TaskId,
        dependencies: Vec<TaskId>,
    ) -> Result<()> {
        if dependencies.len() > 50 {
            return Err(PhoenixError::Invalid(
                "a task may have at most 50 direct dependencies".into(),
            ));
        }
        let mut unique = std::collections::HashSet::with_capacity(dependencies.len());
        if dependencies
            .iter()
            .any(|dependency| !unique.insert(*dependency))
        {
            return Err(PhoenixError::Invalid(
                "duplicate task dependencies are not allowed".into(),
            ));
        }
        if unique.contains(&task_id) {
            return Err(PhoenixError::Invalid(
                "a task cannot depend on itself".into(),
            ));
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let task_goal: Option<String> = tx
                    .query_row(
                        "SELECT goal_id FROM tasks WHERE id = ?1",
                        params![task_id.to_string()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let task_goal = task_goal.ok_or_else(|| PhoenixError::NotFound {
                    entity: "task",
                    id: task_id.to_string(),
                })?;
                let current_state: String = tx
                    .query_row(
                        "SELECT state FROM tasks WHERE id = ?1",
                        params![task_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !matches!(
                    TaskState::parse(&current_state),
                    Some(TaskState::Pending | TaskState::WaitingDependency)
                ) {
                    return Err(PhoenixError::Invalid(
                        "dependencies can only change while a task is pending or waiting on dependencies".into(),
                    ));
                }
                let route_managed: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM task_routes WHERE target_task_id = ?1)",
                        params![task_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if route_managed {
                    return Err(PhoenixError::Invalid(
                        "dependencies for a conditional workflow task can only change by replacing its unstarted goal plan".into(),
                    ));
                }
                tx.execute(
                    "DELETE FROM task_deps WHERE task_id = ?1",
                    params![task_id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                for dependency in &dependencies {
                    let dependency_goal: Option<String> = tx
                        .query_row(
                            "SELECT goal_id FROM tasks WHERE id = ?1",
                            params![dependency.to_string()],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    match dependency_goal {
                        Some(goal) if goal == task_goal => {}
                        Some(_) => {
                            return Err(PhoenixError::Invalid(
                                "task dependencies must belong to the same goal".into(),
                            ));
                        }
                        None => {
                            return Err(PhoenixError::NotFound {
                                entity: "dependency task",
                                id: dependency.to_string(),
                            });
                        }
                    }
                    let creates_cycle: bool = tx
                        .query_row(
                            "WITH RECURSIVE reachable(id) AS (SELECT depends_on FROM task_deps WHERE task_id = ?1 UNION SELECT d.depends_on FROM task_deps d JOIN reachable r ON d.task_id = r.id) SELECT EXISTS(SELECT 1 FROM reachable WHERE id = ?2)",
                            params![dependency.to_string(), task_id.to_string()],
                            |row| row.get(0),
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if creates_cycle {
                        return Err(PhoenixError::Invalid(
                            "task dependencies would create a cycle".into(),
                        ));
                    }
                }
                for dependency in dependencies {
                    tx.execute(
                        "INSERT INTO task_deps(task_id, depends_on) VALUES (?1, ?2)",
                        params![task_id.to_string(), dependency.to_string()],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                tx.execute(
                    "UPDATE tasks SET state = CASE WHEN EXISTS (SELECT 1 FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = ?1 AND dependency.state NOT IN ('completed', 'skipped')) THEN 'waiting_dependency' ELSE 'pending' END, updated_at = datetime('now') WHERE id = ?1",
                    params![task_id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_task_dependencies(&self, task_id: TaskId) -> Result<Vec<TaskId>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT depends_on FROM task_deps WHERE task_id = ?1 ORDER BY depends_on",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement
                    .query_map(params![task_id.to_string()], |row| row.get::<_, String>(0))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.map(|row| {
                    let raw = row.map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    raw.parse()
                        .map_err(|error: phoenix_core::ids::IdParseError| {
                            PhoenixError::Storage(error.to_string())
                        })
                })
                .collect()
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Read completed direct prerequisites in one query for sequential workflow context.
    pub async fn completed_task_dependency_results(
        &self,
        task_id: TaskId,
    ) -> Result<Vec<TaskDependencyResult>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT parent.id, parent.title, parent.result FROM task_deps dependency JOIN tasks parent ON parent.id = dependency.depends_on WHERE dependency.task_id = ?1 AND parent.state = 'completed' AND parent.result IS NOT NULL ORDER BY parent.id LIMIT 50",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![task_id.to_string()], |row| {
                        let raw_id: String = row.get(0)?;
                        Ok((raw_id, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.map(|row| {
                    let (raw_id, title, result) =
                        row.map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let id = raw_id
                        .parse()
                        .map_err(|error: phoenix_core::ids::IdParseError| {
                            PhoenixError::Storage(error.to_string())
                        })?;
                    Ok(TaskDependencyResult { id, title, result })
                })
                .collect()
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Atomically claim the highest-priority dependency-ready task if capacity is available.
    pub async fn claim_next_task(
        &self,
        worker_id: &str,
        max_concurrency: usize,
        lease_seconds: u64,
    ) -> Result<Option<TaskClaim>> {
        let worker_id = worker_id.trim().to_string();
        if worker_id.is_empty() || worker_id.len() > 128 {
            return Err(PhoenixError::Invalid(
                "worker id must contain 1 to 128 bytes".into(),
            ));
        }
        if !(1..=128).contains(&max_concurrency) || !(5..=3600).contains(&lease_seconds) {
            return Err(PhoenixError::Invalid(
                "task concurrency must be 1..128 and lease duration must be 5..3600 seconds".into(),
            ));
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now();
                let now_text = now.to_rfc3339();
                let expired = {
                    let mut statement = tx
                        .prepare("SELECT id, state, attempts, max_attempts, cancel_requested FROM tasks WHERE state = 'running' AND (lease_expires_at IS NULL OR lease_expires_at <= ?1)")
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = statement
                        .query_map(params![now_text], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, bool>(4)?))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                };
                for (raw_id, raw_state, attempts, max_attempts, cancel_requested) in expired {
                    let task_id: TaskId = raw_id
                        .parse()
                        .map_err(|e: phoenix_core::ids::IdParseError| PhoenixError::Storage(e.to_string()))?;
                    let from = TaskState::parse(&raw_state).ok_or_else(|| {
                        PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                    })?;
                    let next = if cancel_requested {
                        TaskState::Cancelled
                    } else if attempts < max_attempts {
                        TaskState::Retrying
                    } else {
                        TaskState::Failed
                    };
                    from.transition_to(next)?;
                    let (previous_bot, replacement_bot, swarm_id) =
                        crate::workforce::task_recovery_assignment_in_conn(
                            &tx,
                            &raw_id,
                            &now_text,
                            next == TaskState::Retrying,
                        )?;
                    tx.execute(
                        "UPDATE tasks SET state = ?1, assigned_bot = ?5, error = CASE WHEN ?4 = 1 THEN 'cancelled by operator after worker lease expired' ELSE 'worker lease expired' END, owner_agent = NULL, lease_expires_at = NULL, updated_at = ?2, ended_at = CASE WHEN ?1 IN ('failed', 'cancelled') THEN ?2 ELSE ended_at END WHERE id = ?3",
                        params![next.as_str(), now_text, raw_id, i64::from(cancel_requested), replacement_bot],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if swarm_id.is_some() && next == TaskState::Retrying {
                        tx.execute("UPDATE task_swarm_assignments SET assigned_at = ?1 WHERE task_id = ?2", params![now_text, raw_id])
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    }
                    append_task_event_in_conn(
                        &tx,
                        task_id,
                        if cancel_requested { "task.cancelled_after_lease_expiry" } else { "task.lease_expired" },
                        Some(from),
                        Some(next),
                        None,
                        serde_json::json!({"attempts":attempts,"max_attempts":max_attempts,"cancel_requested":cancel_requested,"from_bot":previous_bot,"to_bot":replacement_bot,"worker_reassigned":previous_bot != replacement_bot}),
                        &now.to_rfc3339(),
                    )?;
                    if previous_bot != replacement_bot {
                        if let Some(swarm_id) = swarm_id.as_deref() {
                            crate::workforce::append_workforce_event_in_conn(
                                &tx,
                                "swarm",
                                swarm_id,
                                "task.worker_reassigned",
                                Some(from.as_str()),
                                Some(next.as_str()),
                                Some("lease_recovery"),
                                None,
                                &serde_json::json!({"task_id":raw_id,"from_bot":previous_bot,"to_bot":replacement_bot,"reason":"worker lease expired","attempts":attempts,"max_attempts":max_attempts}),
                                &now_text,
                            )?;
                        }
                    }
                    if next.is_terminal() {
                        resolve_task_routes_in_conn(&tx, task_id, None, &now_text)?;
                    }
                }
                let active: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM tasks WHERE state = 'running' AND lease_expires_at > ?1",
                        params![now_text],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if active >= max_concurrency as i64 {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(None);
                }
                if crate::workforce::kill_switch_active_in_conn(&tx)? {
                    // The fleet-wide freeze refuses all new dispatch; running claims keep their
                    // leases so an operator can decide whether to cancel or resume.
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(None);
                }
                let candidates: Vec<(String, String, Option<String>)> = {
                    let mut statement = tx
                        .prepare(
                            "SELECT t.id, t.state, t.assigned_bot FROM tasks t JOIN goals g ON g.id = t.goal_id AND g.state = 'active' WHERE t.state IN ('pending', 'ready', 'waiting_dependency', 'retrying') AND t.cancel_requested = 0 AND t.attempts < t.max_attempts AND NOT EXISTS (SELECT 1 FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = t.id AND ((EXISTS (SELECT 1 FROM task_routes route WHERE route.target_task_id = t.id) AND dependency.state NOT IN ('completed', 'failed', 'cancelled', 'skipped', 'blocked')) OR (NOT EXISTS (SELECT 1 FROM task_routes route WHERE route.target_task_id = t.id) AND dependency.state NOT IN ('completed', 'skipped')))) AND (NOT EXISTS (SELECT 1 FROM task_routes r WHERE r.target_task_id = t.id) OR (NOT EXISTS (SELECT 1 FROM task_routes r WHERE r.target_task_id = t.id AND r.resolved = 0) AND EXISTS (SELECT 1 FROM task_routes r WHERE r.target_task_id = t.id AND r.taken = 1))) ORDER BY CASE t.state WHEN 'retrying' THEN 0 WHEN 'ready' THEN 1 ELSE 2 END, t.priority DESC, t.created_at ASC, t.id ASC LIMIT 50",
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = statement
                        .query_map([], |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                };
                // Workforce gates (bot lifecycle, per-bot pause, swarm state/concurrency/budget)
                // are evaluated in order so a blocked assignment never starves later tasks.
                let mut candidate = None;
                for current in candidates {
                    match current.2.as_deref() {
                        None => {
                            candidate = Some(current);
                            break;
                        }
                        Some(_) => {
                            let candidate_id: TaskId = current.0.parse().map_err(
                                |e: phoenix_core::ids::IdParseError| {
                                    PhoenixError::Storage(e.to_string())
                                },
                            )?;
                            if crate::workforce::task_dispatch_blockers_in_conn(&tx, candidate_id)?
                                .is_empty()
                            {
                                candidate = Some(current);
                                break;
                            }
                        }
                    }
                }
                let Some((raw_id, raw_state, assigned_bot)) = candidate else {
                    tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    return Ok(None);
                };
                let task_id: TaskId = raw_id
                    .parse()
                    .map_err(|e: phoenix_core::ids::IdParseError| PhoenixError::Storage(e.to_string()))?;
                let from = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                let running_from = if from == TaskState::Pending || from == TaskState::WaitingDependency {
                    from.transition_to(TaskState::Ready)?;
                    append_task_event_in_conn(
                        &tx,
                        task_id,
                        "task.ready",
                        Some(from),
                        Some(TaskState::Ready),
                        None,
                        serde_json::json!({"reason":"dependencies satisfied"}),
                        &now.to_rfc3339(),
                    )?;
                    TaskState::Ready
                } else {
                    from
                };
                running_from.transition_to(TaskState::Running)?;
                let expires = now + chrono::Duration::seconds(lease_seconds as i64);
                let expires_text = expires.to_rfc3339();
                tx.execute(
                    "UPDATE tasks SET state = 'running', attempts = attempts + 1, owner_agent = ?1, lease_expires_at = ?2, started_at = ?3, ended_at = NULL, error = NULL, cancel_requested = 0, updated_at = ?3 WHERE id = ?4",
                    params![worker_id, expires_text, now_text, raw_id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.claimed",
                    Some(running_from),
                    Some(TaskState::Running),
                    Some(&worker_id),
                    serde_json::json!({"lease_expires_at":expires_text}),
                    &now.to_rfc3339(),
                )?;
                if let Some(bot_id) = assigned_bot.as_deref() {
                    // A sleeping bot wakes when its assigned work is claimed.
                    tx.execute(
                        "UPDATE bots SET state = 'active', updated_at = ?1 WHERE id = ?2 AND state = 'sleeping'",
                        params![now_text, bot_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                let task = tx
                    .query_row(
                        "SELECT id, goal_id, parent_id, title, description, role, state, priority, acceptance, result, error, attempts, max_attempts, model, created_at, updated_at, started_at, ended_at, tokens_in, tokens_out, cost_micros, owner_agent FROM tasks WHERE id = ?1",
                        params![raw_id],
                        task_from_row,
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(Some(TaskClaim { task, lease_expires_at: expires_text }))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Extend a lease only while the current worker still owns an unexpired claim.
    pub async fn renew_task_lease(
        &self,
        task_id: TaskId,
        worker_id: &str,
        lease_seconds: u64,
    ) -> Result<Option<String>> {
        if !(5..=3600).contains(&lease_seconds) || worker_id.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "invalid worker id or lease duration".into(),
            ));
        }
        let pool = self.pool.clone();
        let worker_id = worker_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now();
                let now_text = now.to_rfc3339();
                let expires = (now + chrono::Duration::seconds(lease_seconds as i64)).to_rfc3339();
                let updated = tx
                    .execute(
                        "UPDATE tasks SET lease_expires_at = ?1, updated_at = ?2 WHERE id = ?3 AND state = 'running' AND owner_agent = ?4 AND cancel_requested = 0 AND lease_expires_at > ?2",
                        params![expires, now_text, task_id.to_string(), worker_id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok((updated == 1).then_some(expires))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Release the tasks whose worker lease has expired.
    ///
    /// A lease is a promise that a worker is still working on the task. When the worker
    /// is gone the promise is void, and the task has to go back into the queue or it
    /// waits for a worker that is not coming. The claim path performs the same
    /// transition for the tasks it happens to meet; this one sweeps the whole table, so
    /// a task is not left waiting when no worker is claiming.
    pub async fn recover_expired_task_leases(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now();
                let now_text = now.to_rfc3339();
                let expired = {
                    let mut statement = tx
                        .prepare("SELECT id, state, attempts, max_attempts, cancel_requested FROM tasks WHERE state = 'running' AND (lease_expires_at IS NULL OR lease_expires_at <= ?1)")
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    let rows = statement
                        .query_map(params![now_text], |row| {
                            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?, row.get::<_, bool>(4)?))
                        })
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?
                };
                let mut released = 0usize;
                for (raw_id, raw_state, attempts, max_attempts, cancel_requested) in expired {
                    let task_id: TaskId = raw_id
                        .parse()
                        .map_err(|e: phoenix_core::ids::IdParseError| PhoenixError::Storage(e.to_string()))?;
                    let from = TaskState::parse(&raw_state).ok_or_else(|| {
                        PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                    })?;
                    let next = if cancel_requested {
                        TaskState::Cancelled
                    } else if attempts < max_attempts {
                        TaskState::Retrying
                    } else {
                        TaskState::Failed
                    };
                    from.transition_to(next)?;
                    let (previous_bot, replacement_bot, swarm_id) =
                        crate::workforce::task_recovery_assignment_in_conn(
                            &tx,
                            &raw_id,
                            &now_text,
                            next == TaskState::Retrying,
                        )?;
                    tx.execute(
                        "UPDATE tasks SET state = ?1, assigned_bot = ?5, error = CASE WHEN ?4 = 1 THEN 'cancelled by operator after worker lease expired' ELSE 'worker lease expired' END, owner_agent = NULL, lease_expires_at = NULL, updated_at = ?2, ended_at = CASE WHEN ?1 IN ('failed', 'cancelled') THEN ?2 ELSE ended_at END WHERE id = ?3",
                        params![next.as_str(), now_text, raw_id, i64::from(cancel_requested), replacement_bot],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    if swarm_id.is_some() && next == TaskState::Retrying {
                        tx.execute(
                            "UPDATE task_swarm_assignments SET assigned_at = ?1 WHERE task_id = ?2",
                            params![now_text, raw_id],
                        )
                        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    }
                    append_task_event_in_conn(
                        &tx,
                        task_id,
                        "task.lease_reclaimed",
                        Some(from),
                        Some(next),
                        None,
                        serde_json::json!({"attempts":attempts,"max_attempts":max_attempts,"cancel_requested":cancel_requested,"reclaimed_by":"recovery","from_bot":previous_bot,"to_bot":replacement_bot,"worker_reassigned":previous_bot != replacement_bot}),
                        &now.to_rfc3339(),
                    )?;
                    if previous_bot != replacement_bot {
                        if let Some(swarm_id) = swarm_id.as_deref() {
                            crate::workforce::append_workforce_event_in_conn(
                                &tx,
                                "swarm",
                                swarm_id,
                                "task.worker_reassigned",
                                Some(from.as_str()),
                                Some(next.as_str()),
                                Some("lease_recovery"),
                                None,
                                &serde_json::json!({"task_id":raw_id,"from_bot":previous_bot,"to_bot":replacement_bot,"reason":"worker lease expired","attempts":attempts,"max_attempts":max_attempts}),
                                &now_text,
                            )?;
                        }
                    }
                    if next.is_terminal() {
                        resolve_task_routes_in_conn(&tx, task_id, None, &now_text)?;
                    }
                    released += 1;
                }
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(released)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Report a failed attempt with worker fencing; retries remain nonterminal until exhausted.
    pub async fn fail_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        reason: &str,
    ) -> Result<TaskState> {
        if reason.trim().is_empty() || reason.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "failure reason must contain 1 to 4096 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        let worker_id = worker_id.to_string();
        let reason = reason.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now().to_rfc3339();
                let row: Option<(String, i64, i64)> = tx
                    .query_row(
                        "SELECT state, attempts, max_attempts FROM tasks WHERE id = ?1 AND owner_agent = ?2 AND cancel_requested = 0 AND lease_expires_at > ?3",
                        params![task_id.to_string(), worker_id, now],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some((raw_state, attempts, max_attempts)) = row else {
                    return Err(PhoenixError::PermissionDenied("task lease is stale or owned by another worker".into()));
                };
                let from = TaskState::parse(&raw_state).ok_or_else(|| PhoenixError::Storage(format!("invalid persisted task state: {raw_state}")))?;
                let next = if attempts < max_attempts { TaskState::Retrying } else { TaskState::Failed };
                from.transition_to(next)?;
                tx.execute(
                    "UPDATE tasks SET state = ?1, error = ?2, owner_agent = NULL, lease_expires_at = NULL, updated_at = ?3, ended_at = CASE WHEN ?1 = 'failed' THEN ?3 ELSE ended_at END WHERE id = ?4",
                    params![next.as_str(), reason, now, task_id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(&tx, task_id, "task.attempt_failed", Some(from), Some(next), Some(&worker_id), serde_json::json!({"reason":reason,"attempts":attempts,"max_attempts":max_attempts}), &now)?;
                if next == TaskState::Failed {
                    resolve_task_routes_in_conn(&tx, task_id, None, &now)?;
                }
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(next)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Park a live worker claim for further verification without consuming another retry.
    /// The lease is released, the report is preserved in the task event journal, and the
    /// `verifying` state is deliberately not eligible for automatic task claims.
    pub async fn park_task_claim_for_verification(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        verification_report: serde_json::Value,
    ) -> Result<()> {
        let worker_id = worker_id.trim().to_string();
        if worker_id.is_empty() || worker_id.len() > 128 {
            return Err(PhoenixError::Invalid(
                "worker id must contain 1 to 128 bytes".into(),
            ));
        }
        if result.trim().is_empty() || result.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "task result must contain 1 to 65536 bytes".into(),
            ));
        }
        let report = serde_json::to_string(&verification_report).map_err(|error| {
            PhoenixError::Invalid(format!("invalid verification report: {error}"))
        })?;
        if verification_report.is_null() || report.len() > 16 * 1024 {
            return Err(PhoenixError::Invalid(
                "verification report must be non-null and no larger than 16384 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        let result = result.to_owned();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = chrono::Utc::now().to_rfc3339();
                let raw_state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM tasks WHERE id = ?1 AND owner_agent = ?2 AND cancel_requested = 0 AND lease_expires_at > ?3",
                        params![task_id.to_string(), worker_id, now],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let Some(raw_state) = raw_state else {
                    return Err(PhoenixError::PermissionDenied(
                        "task lease is stale or owned by another worker".into(),
                    ));
                };
                let from = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                let verifying = from.transition_to(TaskState::Verifying)?;
                tx.execute(
                    "UPDATE tasks SET state = 'verifying', result = ?1, error = NULL, owner_agent = NULL, lease_expires_at = NULL, updated_at = ?2 WHERE id = ?3",
                    params![result, now, task_id.to_string()],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.awaiting_verification",
                    Some(from),
                    Some(verifying),
                    Some(&worker_id),
                    serde_json::json!({"result":result,"verification_report":verification_report}),
                    &now,
                )?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Complete a live worker claim and persist the caller's verification evidence atomically.
    /// Evidence is stored for audit; this method does not independently validate its claim.
    pub async fn complete_task_claim(
        &self,
        task_id: TaskId,
        worker_id: &str,
        result: &str,
        verification_evidence: serde_json::Value,
    ) -> Result<()> {
        let worker_id = worker_id.trim().to_string();
        if worker_id.is_empty() || worker_id.len() > 128 {
            return Err(PhoenixError::Invalid(
                "worker id must contain 1 to 128 bytes".into(),
            ));
        }
        if result.trim().is_empty() || result.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "task result must contain 1 to 65536 bytes".into(),
            ));
        }
        let evidence = serde_json::to_string(&verification_evidence)
            .map_err(|e| PhoenixError::Invalid(format!("invalid verification evidence: {e}")))?;
        if evidence.len() > 16 * 1024 || verification_evidence.is_null() {
            return Err(PhoenixError::Invalid(
                "verification evidence must be non-null and no larger than 16384 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        let result = result.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let now = chrono::Utc::now().to_rfc3339();
                let raw_state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM tasks WHERE id = ?1 AND owner_agent = ?2 AND cancel_requested = 0 AND lease_expires_at > ?3",
                        params![task_id.to_string(), worker_id, now],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let Some(raw_state) = raw_state else {
                    return Err(PhoenixError::PermissionDenied(
                        "task lease is stale or owned by another worker".into(),
                    ));
                };
                let from = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                let verifying = from.transition_to(TaskState::Verifying)?;
                let completed = verifying.transition_to(TaskState::Completed)?;
                tx.execute(
                    "UPDATE tasks SET state = 'verifying', result = ?1, error = NULL, updated_at = ?2 WHERE id = ?3",
                    params![result, now, task_id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.verifying",
                    Some(from),
                    Some(verifying),
                    Some(&worker_id),
                    serde_json::json!({"result":result}),
                    &now,
                )?;
                tx.execute(
                    "UPDATE tasks SET state = 'completed', owner_agent = NULL, lease_expires_at = NULL, updated_at = ?1, ended_at = ?1 WHERE id = ?2",
                    params![now, task_id.to_string()],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.completed",
                    Some(from),
                    Some(completed),
                    Some(&worker_id),
                    serde_json::json!({"result":result,"verification_evidence":verification_evidence}),
                    &now,
                )?;
                resolve_task_routes_in_conn(&tx, task_id, Some(&result), &now)?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Close an operator review of a task parked in `verifying`.
    ///
    /// Acceptance marks the task `completed` and preserves its recorded result. Rejection records
    /// the reviewer's reason, then either returns the task to `retrying` while attempts remain or
    /// finalizes it as `failed`. Both outcomes append a `task.review_resolved` event that carries
    /// the decision, reviewer identity, reason, and bounded evidence for audit.
    pub async fn resolve_task_review(
        &self,
        task_id: TaskId,
        decision: TaskReviewDecision,
        reviewer: &str,
        reason: &str,
        evidence: serde_json::Value,
    ) -> Result<TaskState> {
        let reviewer = reviewer.trim().to_string();
        if reviewer.is_empty() || reviewer.len() > 128 {
            return Err(PhoenixError::Invalid(
                "reviewer id must contain 1 to 128 bytes".into(),
            ));
        }
        let reason = reason.trim().to_string();
        if reason.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "review reason must be at most 4096 bytes".into(),
            ));
        }
        if decision == TaskReviewDecision::Reject && reason.is_empty() {
            return Err(PhoenixError::Invalid(
                "rejecting a reviewed task requires a reason".into(),
            ));
        }
        let evidence_json = serde_json::to_string(&evidence)
            .map_err(|error| PhoenixError::Invalid(format!("invalid review evidence: {error}")))?;
        if evidence.is_null() || evidence_json.len() > 16 * 1024 {
            return Err(PhoenixError::Invalid(
                "review evidence must be non-null JSON no larger than 16384 bytes".into(),
            ));
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let now = chrono::Utc::now().to_rfc3339();
                let row: Option<(String, i64, i64, bool, Option<String>)> = tx
                    .query_row(
                        "SELECT state, attempts, max_attempts, cancel_requested, result FROM tasks WHERE id = ?1",
                        params![task_id.to_string()],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let Some((raw_state, attempts, max_attempts, cancel_requested, result)) = row else {
                    return Err(PhoenixError::NotFound {
                        entity: "task",
                        id: task_id.to_string(),
                    });
                };
                let from = TaskState::parse(&raw_state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {raw_state}"))
                })?;
                if from != TaskState::Verifying {
                    return Err(PhoenixError::Invalid(
                        "only tasks awaiting verification can be resolved".into(),
                    ));
                }
                let next = match decision {
                    TaskReviewDecision::Accept => from.transition_to(TaskState::Completed)?,
                    TaskReviewDecision::Reject => {
                        if cancel_requested {
                            from.transition_to(TaskState::Cancelled)?
                        } else if attempts < max_attempts {
                            from.transition_to(TaskState::Retrying)?
                        } else {
                            from.transition_to(TaskState::Failed)?
                        }
                    }
                };
                let error_text: Option<&str> = match next {
                    TaskState::Failed => Some(reason.as_str()),
                    TaskState::Retrying => Some("review rejected; retry scheduled"),
                    TaskState::Cancelled => Some("cancelled by reviewer"),
                    _ => None,
                };
                tx.execute(
                    "UPDATE tasks SET state = ?1, error = COALESCE(?2, error), owner_agent = NULL, lease_expires_at = NULL, cancel_requested = 0, updated_at = ?3, ended_at = CASE WHEN ?1 IN ('completed','failed','cancelled') THEN ?3 ELSE ended_at END WHERE id = ?4",
                    params![next.as_str(), error_text, now, task_id.to_string()],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_task_event_in_conn(
                    &tx,
                    task_id,
                    "task.review_resolved",
                    Some(from),
                    Some(next),
                    Some(&reviewer),
                    serde_json::json!({
                        "decision": decision.as_str(),
                        "reason": reason,
                        "attempts": attempts,
                        "max_attempts": max_attempts,
                        "evidence": evidence,
                    }),
                    &now,
                )?;
                if next == TaskState::Completed {
                    resolve_task_routes_in_conn(&tx, task_id, result.as_deref(), &now)?;
                } else if matches!(next, TaskState::Failed | TaskState::Cancelled) {
                    resolve_task_routes_in_conn(&tx, task_id, None, &now)?;
                }
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(next)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_task_events(
        &self,
        task_id: TaskId,
        limit: usize,
    ) -> Result<Vec<TaskEventRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare("SELECT id, task_id, seq, kind, from_state, to_state, worker_id, detail, created_at FROM task_events WHERE task_id = ?1 ORDER BY seq ASC LIMIT ?2").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement.query_map(params![task_id.to_string(), limit.min(500) as i64], |row| Ok(TaskEventRow {
                    id: row.get(0)?, task_id: row.get(1)?, seq: row.get(2)?, kind: row.get(3)?,
                    from_state: row.get(4)?, to_state: row.get(5)?, worker_id: row.get(6)?,
                    detail: row.get(7)?, created_at: row.get(8)?,
                })).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Record one comment on a card.
    ///
    /// The kind carries the coordination meaning (`comment`, `heartbeat`, `review`,
    /// `change_request`, `unblock`), so a reader can tell a progress note from a review
    /// request without parsing the body.
    pub async fn add_task_comment(
        &self,
        task_id: TaskId,
        author: &str,
        kind: &str,
        body: &str,
    ) -> Result<TaskCommentRow> {
        let pool = self.pool.clone();
        let task_id = task_id.to_string();
        let author = author.to_string();
        let kind = kind.to_string();
        let body = body.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let exists: bool = c
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
                        params![task_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !exists {
                    return Err(PhoenixError::NotFound {
                        entity: "task",
                        id: task_id.clone(),
                    });
                }
                let id = EventId::new().to_string();
                let now = chrono::Utc::now().to_rfc3339();
                c.execute(
                    "INSERT INTO task_comments (id, task_id, author, kind, body, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, task_id, author, kind, body, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(TaskCommentRow {
                    id,
                    task_id,
                    author,
                    kind,
                    body,
                    created_at: now,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// The comments on one card, oldest first.
    pub async fn list_task_comments(&self, task_id: TaskId) -> Result<Vec<TaskCommentRow>> {
        let pool = self.pool.clone();
        let task_id = task_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c
                    .prepare("SELECT id, task_id, author, kind, body, created_at FROM task_comments WHERE task_id = ?1 ORDER BY created_at ASC, id ASC LIMIT 500")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![task_id], |row| {
                        Ok(TaskCommentRow {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            author: row.get(2)?,
                            kind: row.get(3)?,
                            body: row.get(4)?,
                            created_at: row.get(5)?,
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Attach a file or a URL to a card.
    pub async fn add_task_attachment(
        &self,
        task_id: TaskId,
        kind: &str,
        reference: &str,
        note: Option<&str>,
    ) -> Result<TaskAttachmentRow> {
        let pool = self.pool.clone();
        let task_id = task_id.to_string();
        let kind = kind.to_string();
        let reference = reference.to_string();
        let note = note.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let exists: bool = c
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
                        params![task_id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !exists {
                    return Err(PhoenixError::NotFound {
                        entity: "task",
                        id: task_id.clone(),
                    });
                }
                let id = EventId::new().to_string();
                let now = chrono::Utc::now().to_rfc3339();
                c.execute(
                    "INSERT INTO task_attachments (id, task_id, kind, reference, note, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![id, task_id, kind, reference, note, now],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(TaskAttachmentRow {
                    id,
                    task_id,
                    kind,
                    reference,
                    note,
                    created_at: now,
                })
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// The attachments on one card, oldest first.
    pub async fn list_task_attachments(&self, task_id: TaskId) -> Result<Vec<TaskAttachmentRow>> {
        let pool = self.pool.clone();
        let task_id = task_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c
                    .prepare("SELECT id, task_id, kind, reference, note, created_at FROM task_attachments WHERE task_id = ?1 ORDER BY created_at ASC, id ASC LIMIT 500")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![task_id], |row| {
                        Ok(TaskAttachmentRow {
                            id: row.get(0)?,
                            task_id: row.get(1)?,
                            kind: row.get(2)?,
                            reference: row.get(3)?,
                            note: row.get(4)?,
                            created_at: row.get(5)?,
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Release a blocked card so it can be worked again.
    ///
    /// `Blocked` is terminal in the task state machine, so the release is an explicit,
    /// separate operation rather than a transition: the reason is recorded as a comment and
    /// the card returns to `ready`. A card is never released silently.
    pub async fn unblock_task(&self, id: TaskId, reason: &str, author: &str) -> Result<()> {
        let pool = self.pool.clone();
        let id_string = id.to_string();
        let reason = reason.to_string();
        let author = author.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<String> = tx
                    .query_row(
                        "SELECT state FROM tasks WHERE id = ?1",
                        params![id_string],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = current.ok_or_else(|| PhoenixError::NotFound {
                    entity: "task",
                    id: id_string.clone(),
                })?;
                if current != TaskState::Blocked.as_str() {
                    return Err(PhoenixError::Invalid(format!(
                        "only a blocked task can be released; `{id_string}` is {current}"
                    )));
                }
                let now = chrono::Utc::now().to_rfc3339();
                let changed = tx
                    .execute(
                        "UPDATE tasks SET state = ?1, updated_at = ?2, ended_at = NULL WHERE id = ?3",
                        params![TaskState::Ready.as_str(), now, id_string],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::NotFound {
                        entity: "task",
                        id: id_string.clone(),
                    });
                }
                append_task_event_in_conn(
                    &tx,
                    id,
                    "task.state_changed",
                    Some(TaskState::Blocked),
                    Some(TaskState::Ready),
                    None,
                    serde_json::json!({"reason": reason}),
                    &now,
                )?;
                tx.execute(
                    "INSERT INTO task_comments (id, task_id, author, kind, body, created_at) VALUES (?1, ?2, ?3, 'unblock', ?4, ?5)",
                    params![
                        EventId::new().to_string(),
                        id_string,
                        author,
                        reason,
                        now
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_tasks_by_goal(&self, goal_id: GoalId) -> Result<Vec<TaskRow>> {
        let pool = self.pool.clone();
        let gid = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, goal_id, parent_id, title, description, role, state, priority, acceptance, result, error, attempts, max_attempts, model, created_at, updated_at, started_at, ended_at, tokens_in, tokens_out, cost_micros, owner_agent FROM tasks WHERE goal_id = ?1 ORDER BY created_at ASC LIMIT 500").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![gid], |row| {
                    Ok(TaskRow {
                        id: row.get(0)?,
                        goal_id: row.get(1)?,
                        parent_id: row.get(2)?,
                        title: row.get(3)?,
                        description: row.get(4)?,
                        role: row.get(5)?,
                        state: row.get(6)?,
                        priority: row.get(7)?,
                        acceptance: row.get(8)?,
                        result: row.get(9)?,
                        error: row.get(10)?,
                        attempts: row.get(11)?,
                        max_attempts: row.get(12)?,
                        model: row.get(13)?,
                        created_at: row.get(14)?,
                        updated_at: row.get(15)?,
                        started_at: row.get(16)?,
                        ended_at: row.get(17)?,
                        tokens_in: row.get(18)?,
                        tokens_out: row.get(19)?,
                        cost_micros: row.get(20)?,
                        owner_agent: row.get(21)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// All tasks, newest first. Used by the operator-facing kanban, where a card may not be
    /// scoped to one goal.
    pub async fn list_tasks(&self, limit: usize) -> Result<Vec<TaskRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 500) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c
                    .prepare(
                        "SELECT id, goal_id, parent_id, title, description, role, state, priority, \
                         acceptance, result, error, attempts, max_attempts, model, created_at, \
                         updated_at, started_at, ended_at, tokens_in, tokens_out, cost_micros, \
                         owner_agent FROM tasks ORDER BY created_at DESC, id ASC LIMIT ?1",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![limit], task_from_row)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Set or clear a task's owner without changing its lifecycle state.
    pub async fn assign_task_owner(&self, id: TaskId, owner: Option<&str>) -> Result<bool> {
        let pool = self.pool.clone();
        let owner = owner.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let changed = c
                    .execute(
                        "UPDATE tasks SET owner_agent = ?1, updated_at = datetime('now') \
                         WHERE id = ?2",
                        params![owner, id.to_string()],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Tasks currently parked in one lifecycle state, newest first. Used by operator-facing
    /// queues such as the review list for `verifying` tasks.
    /// List dependency edges for a goal in one query. Each pair is `(task_id, depends_on_id)`.
    pub async fn list_goal_task_dependency_edges(
        &self,
        goal_id: GoalId,
    ) -> Result<Vec<(String, String)>> {
        let pool = self.pool.clone();
        let gid = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT dependency.task_id, dependency.depends_on FROM task_deps dependency JOIN tasks task ON task.id = dependency.task_id JOIN tasks parent ON parent.id = dependency.depends_on WHERE task.goal_id = ?1 AND parent.goal_id = ?1 ORDER BY dependency.task_id, dependency.depends_on",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![gid], |row| Ok((row.get(0)?, row.get(1)?)))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<(String, String)>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the conditional branch edges of one goal together with their persisted decision.
    ///
    /// `resolved` is false while the source task has not finished, so the branch has not been
    /// evaluated yet. `taken` is set only for a resolved edge and records whether the condition
    /// selected the branch.
    pub async fn list_goal_task_routes(&self, goal_id: GoalId) -> Result<Vec<TaskRouteRow>> {
        let pool = self.pool.clone();
        let gid = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT route.source_task_id, route.target_task_id, route.condition_json, route.resolved, route.taken, route.evaluated_at FROM task_routes route JOIN tasks source ON source.id = route.source_task_id JOIN tasks target ON target.id = route.target_task_id WHERE source.goal_id = ?1 AND target.goal_id = ?1 ORDER BY route.source_task_id, route.target_task_id",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![gid], |row| {
                        let condition_json: String = row.get(2)?;
                        let condition = serde_json::from_str::<TaskRouteCondition>(&condition_json)
                            .unwrap_or(TaskRouteCondition::Always);
                        Ok(TaskRouteRow {
                            source: row.get(0)?,
                            target: row.get(1)?,
                            condition,
                            resolved: row.get::<_, i64>(3)? != 0,
                            taken: row.get::<_, Option<i64>>(4)?.map(|value| value != 0),
                            evaluated_at: row.get(5)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the plan-inspection projection of one goal's tasks.
    ///
    /// This is a narrow read model for workflow graph inspection: it carries the assignment
    /// relation and the attempt counter that the full task row does not expose.
    pub async fn list_goal_task_graph_rows(&self, goal_id: GoalId) -> Result<Vec<TaskGraphRow>> {
        let pool = self.pool.clone();
        let gid = goal_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection.prepare(
                    "SELECT t.id, t.title, t.role, t.state, t.assigned_bot, t.attempts FROM tasks t WHERE t.goal_id = ?1 ORDER BY t.created_at ASC, t.id ASC LIMIT 512",
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![gid], |row| {
                        Ok(TaskGraphRow {
                            id: row.get(0)?,
                            title: row.get(1)?,
                            role: row.get(2)?,
                            state: row.get(3)?,
                            assigned_bot: row.get(4)?,
                            attempts: row.get(5)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_tasks_by_state(
        &self,
        state: TaskState,
        limit: usize,
    ) -> Result<Vec<TaskRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 500) as i64;
        let state = state.as_str().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, goal_id, parent_id, title, description, role, state, priority, acceptance, result, error, attempts, max_attempts, model, created_at, updated_at, started_at, ended_at, tokens_in, tokens_out, cost_micros, owner_agent FROM tasks WHERE state = ?1 ORDER BY updated_at DESC, id ASC LIMIT ?2").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt.query_map(params![state, limit], |row| {
                    Ok(TaskRow {
                        id: row.get(0)?,
                        goal_id: row.get(1)?,
                        parent_id: row.get(2)?,
                        title: row.get(3)?,
                        description: row.get(4)?,
                        role: row.get(5)?,
                        state: row.get(6)?,
                        priority: row.get(7)?,
                        acceptance: row.get(8)?,
                        result: row.get(9)?,
                        error: row.get(10)?,
                        attempts: row.get(11)?,
                        max_attempts: row.get(12)?,
                        model: row.get(13)?,
                        created_at: row.get(14)?,
                        updated_at: row.get(15)?,
                        started_at: row.get(16)?,
                        ended_at: row.get(17)?,
                        tokens_in: row.get(18)?,
                        tokens_out: row.get(19)?,
                        cost_micros: row.get(20)?,
                        owner_agent: row.get(21)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Atomically persist a bounded task plan for a goal, including its dependency graph.
    /// The caller validates the user-facing plan; this method still checks ownership, limits,
    /// duplicate IDs, self-edges, and cycles before committing any rows.
    pub async fn apply_goal_task_plan(
        &self,
        goal_id: GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
    ) -> Result<()> {
        self.apply_goal_task_plan_with_routes(goal_id, plan_json, tasks, dependencies, Vec::new())
            .await
    }

    /// Atomically persist a task DAG plus its optional conditional routing edges.
    /// When routes are supplied, they must describe every dependency edge exactly once.
    pub async fn apply_goal_task_plan_with_routes(
        &self,
        goal_id: GoalId,
        plan_json: String,
        tasks: Vec<TaskRow>,
        dependencies: Vec<(TaskId, Vec<TaskId>)>,
        routes: Vec<TaskRoute>,
    ) -> Result<()> {
        if tasks.is_empty() || tasks.len() > 64 || plan_json.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "task plan must contain 1..64 tasks and at most 64 KiB of plan data".into(),
            ));
        }
        if routes.len() > 512 {
            return Err(PhoenixError::Invalid(
                "task plan has too many route edges".into(),
            ));
        }
        for route in &routes {
            let encoded = serde_json::to_string(&route.condition).map_err(|error| {
                PhoenixError::Invalid(format!("invalid route condition: {error}"))
            })?;
            let value = match &route.condition {
                TaskRouteCondition::Always => None,
                TaskRouteCondition::Contains { value }
                | TaskRouteCondition::NotContains { value }
                | TaskRouteCondition::Equals { value } => Some(value),
            };
            if encoded.len() > 512
                || value.is_some_and(|value| value.is_empty() || value.len() > 256)
            {
                return Err(PhoenixError::Invalid(
                    "route conditions must be at most 512 bytes and string operands 1..256 bytes"
                        .into(),
                ));
            }
        }
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let goal_state: Option<String> = tx
                    .query_row(
                        "SELECT state FROM goals WHERE id = ?1",
                        params![goal_id.to_string()],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let goal_state = goal_state.ok_or_else(|| PhoenixError::NotFound {
                    entity: "goal",
                    id: goal_id.to_string(),
                })?;
                if !matches!(goal_state.as_str(), "draft" | "planning") {
                    return Err(PhoenixError::Invalid(
                        "a task plan can only be applied to a draft or planning goal".into(),
                    ));
                }

                let task_ids = tasks.iter().map(|task| task.id.clone()).collect::<std::collections::HashSet<_>>();
                if task_ids.len() != tasks.len() || tasks.iter().any(|task| task.goal_id != goal_id.to_string()) {
                    return Err(PhoenixError::Invalid("task plan contains duplicate IDs or a task for another goal".into()));
                }
                let dependency_map = dependencies.into_iter().collect::<std::collections::HashMap<_, _>>();
                if dependency_map.len() > 64 || dependency_map.values().map(Vec::len).sum::<usize>() > 512 {
                    return Err(PhoenixError::Invalid("task plan exceeds the dependency limit".into()));
                }
                let id_map = tasks.iter().map(|task| {
                    TaskId::from_str(&task.id).map(|id| (id, task.id.clone())).map_err(|_| PhoenixError::Invalid("task plan contains an invalid task ID".into()))
                }).collect::<Result<std::collections::HashMap<_, _>>>()?;
                let mut graph = std::collections::HashMap::<TaskId, Vec<TaskId>>::new();
                for (task_id, parents) in &dependency_map {
                    if !id_map.contains_key(task_id) || parents.iter().any(|parent| !id_map.contains_key(parent) || parent == task_id) {
                        return Err(PhoenixError::Invalid("task dependency references a task outside this plan".into()));
                    }
                    let unique = parents.iter().copied().collect::<std::collections::HashSet<_>>();
                    if unique.len() != parents.len() || parents.len() > 50 {
                        return Err(PhoenixError::Invalid("task plan has duplicate or excessive dependencies".into()));
                    }
                    graph.insert(*task_id, parents.clone());
                }
                fn visit(
                    node: TaskId,
                    graph: &std::collections::HashMap<TaskId, Vec<TaskId>>,
                    visiting: &mut std::collections::HashSet<TaskId>,
                    visited: &mut std::collections::HashSet<TaskId>,
                ) -> bool {
                    if visited.contains(&node) { return true; }
                    if !visiting.insert(node) { return false; }
                    if graph.get(&node).is_some_and(|parents| parents.iter().any(|parent| !visit(*parent, graph, visiting, visited))) { return false; }
                    visiting.remove(&node);
                    visited.insert(node);
                    true
                }
                let mut visiting = std::collections::HashSet::new();
                let mut visited = std::collections::HashSet::new();
                if graph.keys().copied().any(|node| !visit(node, &graph, &mut visiting, &mut visited)) {
                    return Err(PhoenixError::Invalid("task plan dependency graph contains a cycle".into()));
                }
                if !routes.is_empty() {
                    let expected = graph
                        .iter()
                        .flat_map(|(target, parents)| parents.iter().map(|source| (*source, *target)))
                        .collect::<std::collections::HashSet<_>>();
                    let actual = routes.iter().map(|route| (route.source, route.target)).collect::<std::collections::HashSet<_>>();
                    if actual.len() != routes.len() || actual != expected {
                        return Err(PhoenixError::Invalid("conditional route plans must define each dependency edge exactly once".into()));
                    }
                }
                let existing: i64 = tx.query_row("SELECT COUNT(*) FROM tasks WHERE goal_id = ?1", params![goal_id.to_string()], |row| row.get(0)).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if existing != 0 {
                    return Err(PhoenixError::Invalid("task plans can only be applied before tasks already exist".into()));
                }
                for task in &tasks {
                    tx.execute(
                        "INSERT INTO tasks (id, goal_id, parent_id, title, description, role, state, priority, acceptance, max_attempts, model, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?8, ?9, ?10, ?11)",
                        params![task.id, task.goal_id, task.parent_id, task.title, task.description, task.role, task.priority, task.acceptance, task.max_attempts, task.model, task.created_at],
                    ).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                for (task_id, parents) in &dependency_map {
                    for parent_id in parents {
                        tx.execute("INSERT INTO task_deps (task_id, depends_on) VALUES (?1, ?2)", params![id_map[task_id], id_map[parent_id]])
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    }
                }
                for route in &routes {
                    let condition = serde_json::to_string(&route.condition)
                        .map_err(|error| PhoenixError::Invalid(format!("invalid route condition: {error}")))?;
                    tx.execute(
                        "INSERT INTO task_routes(source_task_id, target_task_id, condition_json) VALUES (?1, ?2, ?3)",
                        params![id_map[&route.source], id_map[&route.target], condition],
                    ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                tx.execute(
                    "UPDATE tasks SET state = CASE WHEN EXISTS (SELECT 1 FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = tasks.id AND dependency.state NOT IN ('completed', 'skipped')) THEN 'waiting_dependency' ELSE 'pending' END WHERE goal_id = ?1",
                    params![goal_id.to_string()],
                ).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.execute("UPDATE goals SET plan = ?1, updated_at = datetime('now') WHERE id = ?2", params![plan_json, goal_id.to_string()])
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        }).await.map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Goals
    pub async fn insert_goal(&self, goal: &GoalRow) -> Result<()> {
        let pool = self.pool.clone();
        let goal = goal.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO goals (id, title, description, state, plan, created_at) VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
                    params![goal.id, goal.title, goal.description, goal.state, goal.plan],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn update_goal_state(&self, id: GoalId, state: GoalState) -> Result<()> {
        let pool = self.pool.clone();
        let sid = state.as_str().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current: Option<String> = tx
                    .query_row("SELECT state FROM goals WHERE id = ?1", params![id.to_string()], |row| row.get(0))
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let current = current.ok_or_else(|| PhoenixError::NotFound { entity: "goal", id: id.to_string() })?;
                let current = GoalState::parse(&current).ok_or_else(|| PhoenixError::Storage(format!("invalid persisted goal state: {current}")))?;
                current.transition_to(state)?;
                tx.execute(
                    "UPDATE goals SET state = ?1, updated_at = datetime('now'), completed_at = CASE WHEN ?1 = 'completed' THEN datetime('now') ELSE completed_at END WHERE id = ?2",
                    params![sid, id.to_string()],
                ).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit().map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_goal(&self, id: GoalId) -> Result<Option<GoalRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c.prepare("SELECT id, title, description, state, plan, created_at, updated_at, completed_at, budget, result FROM goals WHERE id = ?1").map_err(|e| PhoenixError::Storage(e.to_string()))?;
                stmt.query_row(params![id.to_string()], |row| {
                    Ok(GoalRow {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        description: row.get(2)?,
                        state: row.get(3)?,
                        plan: row.get(4)?,
                        created_at: row.get(5)?,
                        updated_at: row.get(6)?,
                        completed_at: row.get(7)?,
                        budget: row.get(8)?,
                        result: row.get(9)?,
                    })
                }).optional().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_goals(&self, limit: usize) -> Result<Vec<GoalRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut statement = c.prepare(
                    "SELECT id, title, description, state, plan, created_at, updated_at, completed_at, budget, result FROM goals ORDER BY created_at DESC LIMIT ?1",
                ).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = statement.query_map(params![limit.min(500) as i64], |row| {
                    Ok(GoalRow {
                        id: row.get(0)?, title: row.get(1)?, description: row.get(2)?,
                        state: row.get(3)?, plan: row.get(4)?, created_at: row.get(5)?,
                        updated_at: row.get(6)?, completed_at: row.get(7)?, budget: row.get(8)?,
                        result: row.get(9)?,
                    })
                }).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Memory
    pub async fn insert_pending_memory_proposal(
        &self,
        proposal: &PendingMemoryProposalRow,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let proposal = proposal.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO pending_memory_proposals (id, proposal_json, reason, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        proposal.id,
                        proposal.proposal_json,
                        proposal.reason,
                        proposal.created_at,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn list_pending_memory_proposals(&self) -> Result<Vec<PendingMemoryProposalRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c
                    .prepare(
                        "SELECT id, proposal_json, reason, created_at FROM pending_memory_proposals ORDER BY created_at, id",
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(PendingMemoryProposalRow {
                            id: row.get(0)?,
                            proposal_json: row.get(1)?,
                            reason: row.get(2)?,
                            created_at: row.get(3)?,
                        })
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_pending_memory_proposal(
        &self,
        id: &str,
    ) -> Result<Option<PendingMemoryProposalRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.query_row(
                    "SELECT id, proposal_json, reason, created_at FROM pending_memory_proposals WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(PendingMemoryProposalRow {
                            id: row.get(0)?,
                            proposal_json: row.get(1)?,
                            reason: row.get(2)?,
                            created_at: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn reject_pending_memory_proposal(&self, id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let changed = c
                    .execute(
                        "DELETE FROM pending_memory_proposals WHERE id = ?1",
                        params![id],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(changed == 1)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Promote one pending proposal into a stored memory and drop the proposal in the same
    /// transaction. Returns `false` when the proposal was already approved or rejected.
    pub async fn approve_pending_memory_proposal(
        &self,
        id: &str,
        item: &MemoryRow,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let item = item.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let tx = c
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let pending: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM pending_memory_proposals WHERE id = ?1)",
                        params![id],
                        |row| row.get(0),
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if !pending {
                    return Ok(false);
                }
                insert_memory_in_conn(&tx, &item)?;
                tx.execute(
                    "DELETE FROM pending_memory_proposals WHERE id = ?1",
                    params![id],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(true)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn insert_memory(&self, item: &MemoryRow) -> Result<()> {
        // The row and its full-text entry are written together, so the lexical
        // lane can find the record the moment it exists.
        let pool = self.pool.clone();
        let item = item.clone();
        let index_body = format!(
            "{} {} {}",
            item.summary.clone().unwrap_or_default(),
            item.content,
            item.tags
        );
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                insert_memory_in_conn(&tx, &item)?;
                tx.execute(
                    "DELETE FROM memory_fts WHERE record_id = ?1",
                    params![item.id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "INSERT INTO memory_fts(record_id, body) VALUES (?1, ?2)",
                    params![item.id, index_body],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn search_memory(
        &self,
        query: &str,
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        let pool = self.pool.clone();
        let query = query.to_string();
        let scope = scope.map(|s| s.to_string());
        let now = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let sql = format!("SELECT {MEMORY_ITEM_COLUMNS} FROM memory_items WHERE (content LIKE ?1 ESCAPE '\\' OR summary LIKE ?1 ESCAPE '\\' OR tags LIKE ?1 ESCAPE '\\') AND (?2 IS NULL OR scope = ?2) AND (expires_at IS NULL OR julianday(expires_at) > julianday(?3)) AND superseded_by IS NULL AND state = 'active' ORDER BY salience DESC, updated_at DESC LIMIT ?4");
                let like = format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
                let mut stmt = c.prepare(&sql).map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let rows = stmt
                    .query_map(params![like, scope, now, limit.clamp(1, 500) as i64], |row| {
                        MemoryRow::from_row(row)
                    })
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn get_memory(&self, id: &str) -> Result<Option<MemoryRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let sql = format!("SELECT {MEMORY_ITEM_COLUMNS} FROM memory_items WHERE id = ?1");
                c.query_row(&sql, params![id], |row| MemoryRow::from_row(row))
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Search a bounded set of lexical terms in one scoped query. Terms are bound values and
    /// percent/underscore characters are escaped as literal text rather than LIKE wildcards.
    pub async fn search_memory_terms(
        &self,
        terms: &[String],
        scope: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryRow>> {
        if terms.is_empty() {
            return self.search_memory("", scope, limit).await;
        }
        let terms = terms
            .iter()
            .filter(|term| !term.trim().is_empty() && term.len() <= 128)
            .take(16)
            .cloned()
            .collect::<Vec<_>>();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let predicates = terms
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let parameter = index + 3;
                format!("(content LIKE ?{parameter} ESCAPE '\\' OR summary LIKE ?{parameter} ESCAPE '\\' OR tags LIKE ?{parameter} ESCAPE '\\')")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let limit_parameter = terms.len() + 3;
        let sql = format!(
            "SELECT {MEMORY_ITEM_COLUMNS} FROM memory_items WHERE ({predicates}) AND (?1 IS NULL OR scope = ?1) AND (expires_at IS NULL OR julianday(expires_at) > julianday(?2)) AND superseded_by IS NULL AND state = 'active' ORDER BY salience DESC, updated_at DESC LIMIT ?{limit_parameter}"
        );
        let mut values = Vec::with_capacity(terms.len() + 3);
        values.push(scope.map_or(SqlValue::Null, |scope| SqlValue::Text(scope.into())));
        values.push(SqlValue::Text(chrono::Utc::now().to_rfc3339()));
        for term in terms {
            let like = format!(
                "%{}%",
                term.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            );
            values.push(SqlValue::Text(like));
        }
        values.push(SqlValue::Integer(limit.clamp(1, 500) as i64));

        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params_from_iter(values.iter()), |row| {
                        MemoryRow::from_row(row)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    // Memory mutation
    pub async fn delete_memory(&self, id: &str) -> Result<()> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute("DELETE FROM memory_items WHERE id = ?1", params![id])
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn prune_expired_memories(&self) -> Result<usize> {
        let pool = self.pool.clone();
        let now = chrono::Utc::now().to_rfc3339();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "DELETE FROM memory_items WHERE expires_at IS NOT NULL AND (julianday(expires_at) IS NULL OR julianday(expires_at) <= julianday(?1))",
                        params![now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Delete older rows that share a content hash with a newer row. Returns how many were removed.
    pub async fn prune_duplicate_memories(&self) -> Result<usize> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "DELETE FROM memory_items WHERE id NOT IN (SELECT MAX(id) FROM memory_items WHERE content_hash IS NOT NULL GROUP BY content_hash)",
                    [],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                let deleted: i64 = c
                    .query_row("SELECT changes()", [], |row| row.get(0))
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(deleted as usize)
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // Usage
    pub async fn insert_usage(&self, record: &UsageRecord) -> Result<()> {
        let pool = self.pool.clone();
        let record = record.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO usage_records (id, ts, provider, model, run_id, input_tokens, output_tokens, cached, reasoning, cost_micros, latency_ms, ok, error_kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        record.id, record.ts, record.provider, record.model, record.run_id,
                        record.input_tokens, record.output_tokens, record.cached, record.reasoning,
                        record.cost_micros, record.latency_ms, record.ok, record.error_kind,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Persist one provider usage observation and fold it into the owning run's aggregate in a
    /// single transaction. `steps` counts model calls attributed to the observation, so a run
    /// journal and its usage journal can never disagree after a crash.
    pub async fn apply_provider_usage(&self, record: &UsageRecord, steps: u64) -> Result<()> {
        let pool = self.pool.clone();
        let record = record.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                tx.execute(
                    "INSERT INTO usage_records (id, ts, provider, model, run_id, input_tokens, output_tokens, cached, reasoning, cost_micros, latency_ms, ok, error_kind) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        record.id, record.ts, record.provider, record.model, record.run_id,
                        record.input_tokens, record.output_tokens, record.cached, record.reasoning,
                        record.cost_micros, record.latency_ms, record.ok, record.error_kind,
                    ],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                if let Some(run_id) = record.run_id.as_deref() {
                    tx.execute(
                        "UPDATE runs SET tokens_in = tokens_in + max(?1, 0), tokens_out = tokens_out + max(?2, 0), cost_micros = cost_micros + max(?3, 0), steps = steps + ?4, updated_at = datetime('now') WHERE id = ?5",
                        params![
                            record.input_tokens,
                            record.output_tokens,
                            record.cost_micros,
                            steps as i64,
                            run_id,
                        ],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                    tx.execute(
                        "WITH RECURSIVE ancestors(id) AS (SELECT parent_run_id FROM runs WHERE id = ?5 AND parent_run_id IS NOT NULL UNION SELECT runs.parent_run_id FROM runs JOIN ancestors ON runs.id = ancestors.id WHERE runs.parent_run_id IS NOT NULL) UPDATE runs SET tokens_in = tokens_in + max(?1, 0), tokens_out = tokens_out + max(?2, 0), cost_micros = cost_micros + max(?3, 0), steps = steps + ?4, updated_at = datetime('now') WHERE id IN (SELECT id FROM ancestors)",
                        params![
                            record.input_tokens,
                            record.output_tokens,
                            record.cost_micros,
                            steps as i64,
                            run_id,
                        ],
                    )
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                }
                tx.commit()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Most recent usage observations, optionally scoped to one run.
    pub async fn list_usage_records(
        &self,
        run_id: Option<String>,
        limit: usize,
    ) -> Result<Vec<UsageRecord>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, 500) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let map_row = |row: &rusqlite::Row<'_>| {
                    Ok(UsageRecord {
                        id: row.get(0)?,
                        ts: row.get(1)?,
                        provider: row.get(2)?,
                        model: row.get(3)?,
                        run_id: row.get(4)?,
                        input_tokens: row.get(5)?,
                        output_tokens: row.get(6)?,
                        cached: row.get(7)?,
                        reasoning: row.get(8)?,
                        cost_micros: row.get(9)?,
                        latency_ms: row.get(10)?,
                        ok: row.get(11)?,
                        error_kind: row.get(12)?,
                    })
                };
                match run_id {
                    Some(run_id) => {
                        let mut statement = connection
                            .prepare("SELECT id, ts, provider, model, run_id, input_tokens, output_tokens, cached, reasoning, cost_micros, latency_ms, ok, error_kind FROM usage_records WHERE run_id = ?1 ORDER BY ts DESC, id DESC LIMIT ?2")
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        let rows = statement
                            .query_map(params![run_id, limit], map_row)
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        rows.collect::<std::result::Result<Vec<_>, _>>()
                            .map_err(|e| PhoenixError::Storage(e.to_string()))
                    }
                    None => {
                        let mut statement = connection
                            .prepare("SELECT id, ts, provider, model, run_id, input_tokens, output_tokens, cached, reasoning, cost_micros, latency_ms, ok, error_kind FROM usage_records ORDER BY ts DESC, id DESC LIMIT ?1")
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        let rows = statement
                            .query_map(params![limit], map_row)
                            .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                        rows.collect::<std::result::Result<Vec<_>, _>>()
                            .map_err(|e| PhoenixError::Storage(e.to_string()))
                    }
                }
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    /// Aggregate usage totals, optionally scoped to one run.
    pub async fn usage_totals(&self, run_id: Option<String>) -> Result<UsageTotals> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let map_row = |row: &rusqlite::Row<'_>| {
                    Ok(UsageTotals {
                        requests: row.get(0)?,
                        failures: row.get(1)?,
                        input_tokens: row.get(2)?,
                        output_tokens: row.get(3)?,
                        cached_input_tokens: row.get(4)?,
                        reasoning_output_tokens: row.get(5)?,
                        cost_micros: row.get(6)?,
                    })
                };
                let sql = "SELECT COUNT(*), COALESCE(SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END), 0), COALESCE(SUM(input_tokens), 0), COALESCE(SUM(output_tokens), 0), COALESCE(SUM(cached), 0), COALESCE(SUM(reasoning), 0), COALESCE(SUM(cost_micros), 0) FROM usage_records";
                match run_id {
                    Some(run_id) => connection
                        .query_row(&format!("{sql} WHERE run_id = ?1"), params![run_id], map_row)
                        .map_err(|e| PhoenixError::Storage(e.to_string())),
                    None => connection
                        .query_row(sql, [], map_row)
                        .map_err(|e| PhoenixError::Storage(e.to_string())),
                }
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    // KV
    pub async fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let key = key.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                let mut stmt = c
                    .prepare("SELECT value FROM kv WHERE key = ?1")
                    .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                stmt.query_row(params![key], |row| row.get(0))
                    .optional()
                    .map_err(|e| PhoenixError::Storage(e.to_string()))
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }

    pub async fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        let pool = self.pool.clone();
        let key = key.to_string();
        let value = value.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|c| {
                c.execute(
                    "INSERT INTO kv (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )
                .map_err(|e| PhoenixError::Storage(e.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|e| PhoenixError::Internal(e.to_string()))?
    }
}

// Row structs

/// Insert one memory row. Shared by the direct write path and the approval path so both
/// always write the same columns.
pub(crate) fn insert_memory_in_conn(connection: &Connection, item: &MemoryRow) -> Result<()> {
    connection
        .execute(
            &format!(
                "INSERT INTO memory_items ({MEMORY_ITEM_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36)"
            ),
            params![
                item.id,
                item.kind,
                item.scope,
                item.workspace,
                item.agent_id,
                item.content,
                item.summary,
                item.source_kind,
                item.source_ref,
                item.confidence,
                item.salience,
                item.tags,
                item.created_at,
                item.updated_at,
                item.expires_at,
                item.content_hash,
                item.superseded_by,
                item.metadata,
                item.memory_key,
                // `provenance` and `state` are NOT NULL in the schema; a record written
                // through the legacy path simply has neither, so the neutral defaults
                // are substituted here rather than at every call site.
                item.provenance.as_deref().unwrap_or("{}"),
                item.state.as_deref().unwrap_or("active"),
                item.importance,
                item.uncertainty,
                item.valid_from,
                item.valid_to,
                item.observed_at,
                item.accessed_at,
                item.access_count,
                item.embedding,
                item.embedding_dim,
                item.embedding_model,
                item.affect_valence,
                item.affect_arousal,
                item.success_count,
                item.failure_count,
                item.last_reinforced_at,
            ],
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(())
}

pub(crate) fn append_event_in_conn(connection: &Connection, event: &EventRow) -> Result<i64> {
    let seq: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM run_events WHERE run_id = ?1",
            params![event.run_id],
            |row| row.get(0),
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    connection
        .execute(
            "INSERT INTO run_events (id, run_id, seq, kind, severity, message, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![event.id, event.run_id, seq, event.kind, event.severity, event.message, event.payload, event.created_at],
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(seq)
}

pub(crate) fn append_task_event_in_conn(
    connection: &Connection,
    task_id: TaskId,
    kind: &str,
    from_state: Option<TaskState>,
    to_state: Option<TaskState>,
    worker_id: Option<&str>,
    detail: serde_json::Value,
    created_at: &str,
) -> Result<i64> {
    let seq: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM task_events WHERE task_id = ?1",
            params![task_id.to_string()],
            |row| row.get(0),
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    connection
        .execute(
            "INSERT INTO task_events(id, task_id, seq, kind, from_state, to_state, worker_id, detail, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                EventId::new().to_string(), task_id.to_string(), seq, kind,
                from_state.map(|state| state.as_str()), to_state.map(|state| state.as_str()),
                worker_id, detail.to_string(), created_at,
            ],
        )
        .map_err(|e| PhoenixError::Storage(e.to_string()))?;
    Ok(seq)
}

/// Resolve every outgoing branch from a terminal source task and propagate nodes for which all
/// incoming branches were rejected. The queue is bounded by the 64-node task-plan limit.
fn resolve_task_routes_in_conn(
    connection: &Connection,
    source_id: TaskId,
    source_result: Option<&str>,
    now: &str,
) -> Result<()> {
    let mut pending = vec![(source_id, source_result.map(str::to_owned))];
    while let Some((source_id, output)) = pending.pop() {
        let source_raw = source_id.to_string();
        let routes = {
            let mut statement = connection
                .prepare("SELECT target_task_id, condition_json FROM task_routes WHERE source_task_id = ?1 AND resolved = 0")
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            let rows = statement
                .query_map(params![source_raw], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|error| PhoenixError::Storage(error.to_string()))?
        };
        let mut targets = Vec::with_capacity(routes.len());
        let mut decisions = Vec::with_capacity(routes.len());
        for (target_raw, condition_json) in routes {
            let condition: TaskRouteCondition =
                serde_json::from_str(&condition_json).map_err(|error| {
                    PhoenixError::Storage(format!("invalid persisted route condition: {error}"))
                })?;
            let taken = match (output.as_deref(), condition) {
                (Some(_), TaskRouteCondition::Always) => true,
                (Some(output), TaskRouteCondition::Contains { value }) => output.contains(&value),
                (Some(output), TaskRouteCondition::NotContains { value }) => {
                    !output.contains(&value)
                }
                (Some(output), TaskRouteCondition::Equals { value }) => output == value,
                (None, _) => false,
            };
            connection
                .execute(
                    "UPDATE task_routes SET resolved = 1, taken = ?1, evaluated_at = ?2 WHERE source_task_id = ?3 AND target_task_id = ?4 AND resolved = 0",
                    params![taken, now, source_raw, target_raw],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            decisions.push(serde_json::json!({"target_task_id":target_raw,"taken":taken}));
            targets.push(target_raw);
        }
        if !decisions.is_empty() {
            append_task_event_in_conn(
                connection,
                source_id,
                "task.routes_resolved",
                None,
                None,
                None,
                serde_json::json!({"routes":decisions}),
                now,
            )?;
        }

        for target_raw in targets {
            let (unresolved, taken_count, state): (i64, i64, String) = connection
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM task_routes WHERE target_task_id = ?1 AND resolved = 0), (SELECT COUNT(*) FROM task_routes WHERE target_task_id = ?1 AND resolved = 1 AND taken = 1), state FROM tasks WHERE id = ?1",
                    params![target_raw],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            if unresolved != 0
                || !matches!(state.as_str(), "pending" | "waiting_dependency" | "ready")
            {
                continue;
            }
            let target_id: TaskId =
                target_raw
                    .parse()
                    .map_err(|error: phoenix_core::ids::IdParseError| {
                        PhoenixError::Storage(error.to_string())
                    })?;
            if taken_count == 0 {
                let from = TaskState::parse(&state).ok_or_else(|| {
                    PhoenixError::Storage(format!("invalid persisted task state: {state}"))
                })?;
                let skipped = from.transition_to(TaskState::Skipped)?;
                connection
                    .execute(
                        "UPDATE tasks SET state = 'skipped', error = 'all conditional workflow routes were rejected', updated_at = ?1, ended_at = ?1 WHERE id = ?2",
                        params![now, target_raw],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                append_task_event_in_conn(
                    connection,
                    target_id,
                    "task.route_skipped",
                    Some(from),
                    Some(skipped),
                    None,
                    serde_json::json!({"reason":"all incoming workflow routes were rejected"}),
                    now,
                )?;
                pending.push((target_id, None));
            } else {
                let unfinished: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM task_deps d JOIN tasks dependency ON dependency.id = d.depends_on WHERE d.task_id = ?1 AND dependency.state NOT IN ('completed', 'failed', 'cancelled', 'skipped', 'blocked')",
                        params![target_raw],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if unfinished == 0 {
                    connection
                        .execute(
                            "UPDATE tasks SET state = 'pending', updated_at = ?1 WHERE id = ?2 AND state IN ('waiting_dependency', 'ready')",
                            params![now, target_raw],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    append_task_event_in_conn(
                        connection,
                        target_id,
                        "task.route_selected",
                        None,
                        Some(TaskState::Pending),
                        None,
                        serde_json::json!({"selected_routes":taken_count}),
                        now,
                    )?;
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRow> {
    Ok(TaskRow {
        id: row.get(0)?,
        goal_id: row.get(1)?,
        parent_id: row.get(2)?,
        title: row.get(3)?,
        description: row.get(4)?,
        role: row.get(5)?,
        state: row.get(6)?,
        priority: row.get(7)?,
        acceptance: row.get(8)?,
        result: row.get(9)?,
        error: row.get(10)?,
        attempts: row.get(11)?,
        max_attempts: row.get(12)?,
        model: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
        started_at: row.get(16)?,
        ended_at: row.get(17)?,
        tokens_in: row.get(18)?,
        tokens_out: row.get(19)?,
        cost_micros: row.get(20)?,
        owner_agent: row.get(21)?,
    })
}

#[derive(Debug, Clone)]
pub struct ThreadRow {
    pub id: String,
    pub title: Option<String>,
    pub workspace: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct MessageRow {
    pub id: String,
    pub thread_id: String,
    pub role: String,
    pub parts: String,
    pub tool_calls: Option<String>,
    pub tool_call_id: Option<String>,
    pub name: Option<String>,
    pub created_at: String,
    pub run_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RunRow {
    pub id: String,
    pub thread_id: String,
    pub goal_id: Option<String>,
    pub parent_run_id: Option<String>,
    pub agent_id: Option<String>,
    pub state: String,
    pub input: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub model: Option<String>,
    pub created_at: String,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub steps: i64,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub cancel_requested: bool,
    pub checkpoint: Option<String>,
    /// The class of the failure that stopped the run, when it stopped.
    pub failure_class: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChildRunActivity {
    pub run: RunRow,
    /// The persisted JSON payload from the newest `agent.progress` event, if present.
    pub latest_progress_payload: Option<String>,
    pub latest_progress_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EventRow {
    pub id: String,
    pub run_id: String,
    pub seq: i64,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct ApprovalRow {
    pub id: String,
    pub run_id: String,
    pub thread_id: Option<String>,
    pub call_id: Option<String>,
    pub tool: String,
    pub args_json: Option<String>,
    pub argument_digest: Option<String>,
    pub risk: String,
    pub reason: Option<String>,
    pub state: String,
    pub decision_scope: Option<String>,
    pub created_at: Option<String>,
    pub expires_at: Option<String>,
    pub decided_at: Option<String>,
    pub actor: Option<String>,
    pub consumed_at: Option<String>,
    /// The note the operator left with the decision. For a clarification this note *is* the
    /// answer.
    pub note: Option<String>,
}

pub(crate) fn approval_row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalRow> {
    Ok(ApprovalRow {
        id: row.get(0)?,
        run_id: row.get(1)?,
        thread_id: row.get(2)?,
        call_id: row.get(3)?,
        tool: row.get(4)?,
        args_json: row.get(5)?,
        argument_digest: row.get(6)?,
        risk: row.get(7)?,
        reason: row.get(8)?,
        state: row.get(9)?,
        decision_scope: row.get(15)?,
        created_at: row.get(10)?,
        expires_at: row.get(11)?,
        decided_at: row.get(12)?,
        actor: row.get(13)?,
        consumed_at: row.get(14)?,
        note: row.get(16)?,
    })
}

#[derive(Debug, Clone)]
pub struct TaskRow {
    pub id: String,
    pub goal_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub description: Option<String>,
    pub role: Option<String>,
    pub state: String,
    pub priority: i64,
    pub acceptance: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub attempts: i64,
    pub max_attempts: i64,
    pub model: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micros: i64,
    pub owner_agent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TaskClaim {
    pub task: TaskRow,
    pub lease_expires_at: String,
}

/// One comment on a kanban card.
#[derive(Debug, Clone)]
pub struct TaskCommentRow {
    pub id: String,
    pub task_id: String,
    pub author: String,
    /// comment | heartbeat | review | change_request | unblock
    pub kind: String,
    pub body: String,
    pub created_at: String,
}

/// One attachment on a kanban card.
#[derive(Debug, Clone)]
pub struct TaskAttachmentRow {
    pub id: String,
    pub task_id: String,
    /// file | url
    pub kind: String,
    pub reference: String,
    pub note: Option<String>,
    pub created_at: String,
}

/// Bounded-by-plan result context from one completed prerequisite task.
#[derive(Debug, Clone)]
pub struct TaskDependencyResult {
    pub id: TaskId,
    pub title: String,
    pub result: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct RunRecoverySummary {
    pub failed: usize,
    pub cancelled: usize,
    pub resumable: usize,
}

impl RunRecoverySummary {
    pub fn total(&self) -> usize {
        self.failed + self.cancelled + self.resumable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskCancellationStatus {
    Requested,
    Cancelled,
    AlreadyCancelled,
}

/// Operator decision for a task parked in `verifying`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskReviewDecision {
    Accept,
    Reject,
}

impl TaskReviewDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskReviewDecision::Accept => "accept",
            TaskReviewDecision::Reject => "reject",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "accept" => Some(TaskReviewDecision::Accept),
            "reject" => Some(TaskReviewDecision::Reject),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TaskEventRow {
    pub id: String,
    pub task_id: String,
    pub seq: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub worker_id: Option<String>,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct GoalRow {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub plan: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub completed_at: Option<String>,
    pub budget: Option<String>,
    pub result: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MemoryRow {
    pub id: String,
    pub kind: String,
    pub scope: String,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub salience: f64,
    pub tags: String,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
    pub content_hash: Option<String>,
    pub superseded_by: Option<String>,
    pub metadata: Option<String>,
    /// A stable key inside the scope. A keyed record is updated in place rather than
    /// duplicated, which is what makes working memory and preferences behave.
    pub memory_key: Option<String>,
    /// The chain of sources that produced the record, as JSON.
    pub provenance: Option<String>,
    /// `active` | `superseded` | `refuted` | `expired` | `deleted`.
    pub state: Option<String>,
    /// How much the record matters, independent of how relevant it happens to be now.
    pub importance: f64,
    /// How unsure the system is about the record, in `[0, 1]`.
    pub uncertainty: f64,
    /// When the record started being true.
    pub valid_from: Option<String>,
    /// When the record stopped being true.
    pub valid_to: Option<String>,
    /// When the system learned the record.
    pub observed_at: Option<String>,
    /// The last time the record was retrieved.
    pub accessed_at: Option<String>,
    /// How often the record has been retrieved.
    pub access_count: i64,
    /// The vector used by the semantic half of hybrid retrieval, as little-endian `f32`s.
    pub embedding: Option<Vec<u8>>,
    pub embedding_dim: Option<i64>,
    pub embedding_model: Option<String>,
    /// The emotional tone of the record, in `[-1, 1]`. Negative is unpleasant.
    pub affect_valence: f64,
    /// How strongly the record is felt, in `[0, 1]`.
    pub affect_arousal: f64,
    /// How many times a procedure was followed successfully.
    pub success_count: i64,
    /// How many times a procedure was followed unsuccessfully.
    pub failure_count: i64,
    /// When the record was last used. This resets its decay.
    pub last_reinforced_at: Option<String>,
}

impl MemoryRow {
    /// A minimal record with the typed-record defaults applied.
    ///
    /// Callers set the fields they care about; everything else keeps the neutral default
    /// so a partially built record is still a valid row.
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        scope: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        MemoryRow {
            id: id.into(),
            kind: kind.into(),
            scope: scope.into(),
            workspace: None,
            agent_id: None,
            content: content.into(),
            summary: None,
            source_kind: None,
            source_ref: None,
            confidence: 0.5,
            salience: 0.5,
            tags: String::new(),
            created_at: now.clone(),
            updated_at: now,
            expires_at: None,
            content_hash: None,
            superseded_by: None,
            metadata: None,
            memory_key: None,
            provenance: None,
            state: Some("active".into()),
            importance: 0.5,
            uncertainty: 0.5,
            valid_from: None,
            valid_to: None,
            observed_at: None,
            accessed_at: None,
            access_count: 0,
            embedding: None,
            embedding_dim: None,
            embedding_model: None,
            affect_valence: 0.0,
            affect_arousal: 0.0,
            success_count: 0,
            failure_count: 0,
            last_reinforced_at: None,
        }
    }

    /// Read one `memory_items` row by column name.
    ///
    /// Named access keeps the mapping in one place: the column list is long and a
    /// positional `row.get(n)` would silently mis-read the record if the list ever moved.
    pub fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(MemoryRow {
            id: row.get("id")?,
            kind: row.get("kind")?,
            scope: row.get("scope")?,
            workspace: row.get("workspace")?,
            agent_id: row.get("agent_id")?,
            content: row.get("content")?,
            summary: row.get("summary")?,
            source_kind: row.get("source_kind")?,
            source_ref: row.get("source_ref")?,
            confidence: row.get("confidence")?,
            salience: row.get("salience")?,
            tags: row.get("tags")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            expires_at: row.get("expires_at")?,
            content_hash: row.get("content_hash")?,
            superseded_by: row.get("superseded_by")?,
            metadata: row.get("metadata")?,
            memory_key: row.get("memory_key")?,
            provenance: row.get("provenance")?,
            state: row.get("state")?,
            importance: row.get("importance")?,
            uncertainty: row.get("uncertainty")?,
            valid_from: row.get("valid_from")?,
            valid_to: row.get("valid_to")?,
            observed_at: row.get("observed_at")?,
            accessed_at: row.get("accessed_at")?,
            access_count: row.get("access_count")?,
            embedding: row.get("embedding")?,
            embedding_dim: row.get("embedding_dim")?,
            embedding_model: row.get("embedding_model")?,
            affect_valence: row.get("affect_valence")?,
            affect_arousal: row.get("affect_arousal")?,
            success_count: row.get("success_count")?,
            failure_count: row.get("failure_count")?,
            last_reinforced_at: row.get("last_reinforced_at")?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct PendingMemoryProposalRow {
    pub id: String,
    pub proposal_json: String,
    pub reason: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct UsageRecord {
    pub id: String,
    pub ts: String,
    pub provider: String,
    pub model: String,
    pub run_id: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached: Option<i64>,
    pub reasoning: Option<i64>,
    pub cost_micros: i64,
    pub latency_ms: i64,
    pub ok: bool,
    pub error_kind: Option<String>,
}

/// Aggregate provider consumption, scoped globally or to one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct UsageTotals {
    pub requests: i64,
    pub failures: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cached_input_tokens: i64,
    pub reasoning_output_tokens: i64,
    pub cost_micros: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use phoenix_core::{EventId, MemoryId};
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_automations_and_audit_schema_is_complete() {
        // The scheduler, its run history, its receipts and the audit stream are one migration
        // family. A missing column here is a runtime failure, so the shape is pinned.
        let dir = tempdir().unwrap();
        let path = dir.path().join("schema.db");
        let store = Store::new(&path).unwrap();
        let columns = |table: &str| -> Vec<String> {
            store
                .pool
                .with_conn(|connection| {
                    let mut statement = connection
                        .prepare(&format!("PRAGMA table_info({table})"))
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    let rows = statement
                        .query_map([], |row| row.get::<_, String>(1))
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    rows.collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))
                })
                .unwrap()
        };
        let automations = columns("automations");
        for column in [
            "id",
            "schedule_json",
            "payload_json",
            "enabled",
            "next_run_at",
            "state_json",
            "pacing_json",
            "owner_id",
        ] {
            assert!(
                automations.iter().any(|name| name == column),
                "the automations table is missing `{column}`"
            );
        }
        let runs = columns("automation_runs");
        for column in ["id", "job_id", "status", "output", "silent"] {
            assert!(
                runs.iter().any(|name| name == column),
                "the automation_runs table is missing `{column}`"
            );
        }
        let receipts = columns("automation_receipts");
        for column in ["id", "job_id", "occurrence_at", "status"] {
            assert!(
                receipts.iter().any(|name| name == column),
                "the automation_receipts table is missing `{column}`"
            );
        }
        let audit = columns("audit_events");
        for column in [
            "seq",
            "kind",
            "outcome",
            "action",
            "summary",
            "source_id",
            "source_sequence",
        ] {
            assert!(
                audit.iter().any(|name| name == column),
                "the audit_events table is missing `{column}`"
            );
        }
    }

    #[tokio::test]
    async fn a_migration_is_identified_by_its_name_not_its_position() {
        // A migration that is inserted into the list shifts every later migration's position.
        // With a positional identity the shifted migrations would be skipped on a database
        // that already has them, and the inserted one would be applied twice. The identity is
        // the name, so neither happens.
        let dir = tempdir().unwrap();
        let path = dir.path().join("migrations.db");
        let store = Store::new(&path).unwrap();
        // Simulate a shifted history: one recorded migration is renamed.
        store
            .pool
            .with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE schema_migrations SET name = 'renamed_by_a_shift' WHERE name = '0002_atomic_run_events'",
                        [],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
            .unwrap();

        // Opening the store again must apply the missing migration and leave the rest alone.
        let store = Store::new(&path).unwrap();
        let recorded: Vec<String> = store
            .pool
            .with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT name FROM schema_migrations")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .unwrap();
        for (name, _) in MIGRATIONS.iter() {
            assert!(
                recorded.contains(&name.to_string()),
                "the migration {name} was not applied"
            );
        }
        // Every migration is recorded exactly once.
        let mut unique = recorded.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            recorded.len(),
            "a migration was applied twice"
        );
    }

    #[tokio::test]
    async fn opening_a_store_twice_applies_nothing_new() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("twice.db");
        Store::new(&path).unwrap();
        let before = Store::new(&path).unwrap();
        let count = before
            .pool
            .with_conn(|connection| {
                connection
                    .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .unwrap();
        let after = Store::new(&path).unwrap();
        let count_after = after
            .pool
            .with_conn(|connection| {
                connection
                    .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .unwrap();
        assert_eq!(count, count_after);
        assert_eq!(count, MIGRATIONS.len() as i64);
    }

    #[tokio::test]
    async fn approval_is_call_bound_one_shot_and_erases_arguments() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .create_run(run, thread, "approval test")
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Running)
            .await
            .unwrap();
        let id = ApprovalId::new();
        let args = r#"{"path":"safe.txt"}"#;
        let digest = "a".repeat(64);
        let expiry = (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();
        let pending = store
            .create_tool_approval(
                id,
                run,
                thread,
                "call-exact-1",
                "privileged_tool",
                args,
                &digest,
                "privileged",
                "requires review",
                &expiry,
                r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":1,"tool_calls":1,"elapsed_ms":20}"#,
            )
            .await
            .unwrap();
        assert_eq!(pending.state, "pending");
        assert_eq!(
            store.get_run(run).await.unwrap().unwrap().state,
            RunState::AwaitingApproval.as_str()
        );
        assert!(store
            .create_tool_approval(
                ApprovalId::new(),
                run,
                thread,
                "call-exact-1",
                "privileged_tool",
                r#"{"path":"different.txt"}"#,
                &digest,
                "privileged",
                "rebind",
                &expiry,
                r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":1,"tool_calls":1,"elapsed_ms":20}"#
            )
            .await
            .is_err());
        let decided = store
            .decide_tool_approval(id, true, "operator", Some("reviewed exact call"), None)
            .await
            .unwrap();
        assert_eq!(decided.state, "approved");
        assert!(decided.decision_scope.is_none());
        assert_eq!(
            store.get_run(run).await.unwrap().unwrap().state,
            RunState::Ready.as_str()
        );
        let consumed = store.consume_tool_approval(id).await.unwrap();
        assert_eq!(consumed.call_id.as_deref(), Some("call-exact-1"));
        assert_eq!(consumed.args_json.as_deref(), Some(args));
        assert!(store.consume_tool_approval(id).await.is_err());
        assert_eq!(
            store.get_run(run).await.unwrap().unwrap().state,
            RunState::Running.as_str()
        );
        let persisted = store.get_approval(id).await.unwrap().unwrap();
        assert_eq!(persisted.state, "consumed");
        assert!(persisted.args_json.is_none());
    }

    #[tokio::test]
    async fn session_scoped_decisions_round_trip_and_invalid_scopes_are_rejected() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store.create_run(run, thread, "scope test").await.unwrap();
        store
            .transition_run_state(run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Running)
            .await
            .unwrap();
        let id = ApprovalId::new();
        let expiry = (Utc::now() + chrono::Duration::minutes(5)).to_rfc3339();
        store
            .create_tool_approval(
                id,
                run,
                thread,
                "call-scope-1",
                "privileged_tool",
                r#"{"path":"safe.txt"}"#,
                &"b".repeat(64),
                "privileged",
                "requires review",
                &expiry,
                r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":1,"tool_calls":1,"elapsed_ms":20}"#,
            )
            .await
            .unwrap();
        assert!(store
            .decide_tool_approval(id, true, "operator", None, Some("forever"))
            .await
            .is_err());
        let decided = store
            .decide_tool_approval(id, true, "operator", None, Some("session"))
            .await
            .unwrap();
        assert_eq!(decided.state, "approved");
        assert_eq!(decided.decision_scope.as_deref(), Some("session"));
        let consumed = store.consume_tool_approval(id).await.unwrap();
        assert_eq!(consumed.decision_scope.as_deref(), Some("session"));
    }

    #[tokio::test]
    async fn expired_approval_fails_parked_run_and_cancellation_clears_pending_args() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .create_run(run, thread, "expired approval")
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Running)
            .await
            .unwrap();
        let id = ApprovalId::new();
        let args = r#"{"value":"secret-like"}"#;
        let digest = "b".repeat(64);
        let expiry = (Utc::now() - chrono::Duration::seconds(1)).to_rfc3339();
        store
            .create_tool_approval(
                id,
                run,
                thread,
                "call-expired",
                "privileged_tool",
                args,
                &digest,
                "privileged",
                "review",
                &expiry,
                r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":1,"tool_calls":1,"elapsed_ms":20}"#,
            )
            .await
            .unwrap();
        assert!(store.list_pending_approvals(20).await.unwrap().is_empty());
        assert_eq!(
            store.get_run(run).await.unwrap().unwrap().state,
            RunState::Failed.as_str()
        );
        let expired = store.get_approval(id).await.unwrap().unwrap();
        assert_eq!(expired.state, "expired");
        assert!(expired.args_json.is_none());
    }

    async fn memory_store() -> Store {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.db");
        Store::new(&path).unwrap()
    }

    fn memory_row(id: &str, content: &str) -> MemoryRow {
        let mut row = MemoryRow::new(id, "semantic", "workspace", content);
        row.workspace = Some("main".into());
        row.source_kind = Some("test".into());
        row.confidence = 0.8;
        row.salience = 0.8;
        row
    }

    fn test_task(id: TaskId, goal_id: GoalId, title: &str) -> TaskRow {
        TaskRow {
            id: id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: title.into(),
            description: None,
            role: None,
            state: TaskState::Pending.as_str().into(),
            priority: 0,
            acceptance: None,
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
        }
    }

    #[tokio::test]
    async fn linked_runs_and_turn_diffs_read_latest_first() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Apply program".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let task_id = TaskId::new();
        store
            .insert_task(&test_task(task_id, goal_id, "Link runs"))
            .await
            .unwrap();
        assert!(store.list_task_run_ids(task_id).await.unwrap().is_empty());

        store
            .claim_next_task("link-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "linked run").await.unwrap();
        assert!(
            store
                .link_task_run_claim(task_id, "other-worker", run)
                .await
                .is_err(),
            "only the lease owner may link a run"
        );
        store
            .link_task_run_claim(task_id, "link-worker", run)
            .await
            .unwrap();
        assert_eq!(store.list_task_run_ids(task_id).await.unwrap(), vec![run]);
        assert!(store.latest_turn_diff(run).await.unwrap().is_none());

        for (diff, message) in [("diff one\n", "first"), ("diff two\n", "second")] {
            store
                .append_event(&EventRow {
                    id: EventId::new().to_string(),
                    run_id: run.to_string(),
                    seq: 0,
                    kind: "turn.diff".into(),
                    severity: Severity::Info.as_str().into(),
                    message: message.into(),
                    payload: serde_json::json!({"unified_diff": diff}).to_string(),
                    created_at: Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
        }
        assert_eq!(
            store.latest_turn_diff(run).await.unwrap().as_deref(),
            Some(r#"{"unified_diff":"diff two\n"}"#)
        );
    }

    #[tokio::test]
    async fn thread_round_trip() {
        let store = memory_store().await;
        let id = ThreadId::new();
        store
            .create_thread(id, Some("test thread"), Some("ws"))
            .await
            .unwrap();
        let row = store.get_thread(id).await.unwrap().unwrap();
        assert_eq!(row.title.as_deref(), Some("test thread"));
        let rows = store.list_threads(10).await.unwrap();
        assert_eq!(rows.len(), 1);
    }

    #[tokio::test]
    async fn health_check_runs_a_sqlite_read_query() {
        let store = memory_store().await;
        store.health_check().await.unwrap();
    }

    #[tokio::test]
    async fn task_cancellation_is_immediate_before_claim_and_fenced_after_claim() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Cancellation test".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();

        let unstarted_id = TaskId::new();
        store
            .insert_task(&test_task(unstarted_id, goal_id, "cancel before start"))
            .await
            .unwrap();
        assert_eq!(
            store.request_task_cancellation(unstarted_id).await.unwrap(),
            TaskCancellationStatus::Cancelled
        );
        assert_eq!(
            store.request_task_cancellation(unstarted_id).await.unwrap(),
            TaskCancellationStatus::AlreadyCancelled
        );
        assert_eq!(
            store.get_task(unstarted_id).await.unwrap().unwrap().state,
            "cancelled"
        );
        assert!(store
            .claim_next_task("worker-a", 1, 60)
            .await
            .unwrap()
            .is_none());

        let running_id = TaskId::new();
        store
            .insert_task(&test_task(running_id, goal_id, "cancel while running"))
            .await
            .unwrap();
        let claim = store
            .claim_next_task("worker-a", 1, 60)
            .await
            .unwrap()
            .unwrap();
        let attempt = claim.task.attempts;
        assert_eq!(
            store.request_task_cancellation(running_id).await.unwrap(),
            TaskCancellationStatus::Requested
        );
        assert_eq!(
            store.get_task(running_id).await.unwrap().unwrap().state,
            "running",
            "running task remains owned until its worker stops"
        );
        assert!(store
            .task_cancellation_requested(running_id, "worker-a", attempt)
            .await
            .unwrap());
        assert!(!store
            .task_cancellation_requested(running_id, "worker-a", attempt + 1)
            .await
            .unwrap());
        assert!(store
            .complete_task_claim(
                running_id,
                "worker-a",
                "should not complete",
                serde_json::json!({"passed":true}),
            )
            .await
            .is_err());
        assert!(store
            .finish_task_cancellation(running_id, "worker-a", attempt + 1)
            .await
            .is_err());
        store
            .finish_task_cancellation(running_id, "worker-a", attempt)
            .await
            .unwrap();
        let cancelled = store.get_task(running_id).await.unwrap().unwrap();
        assert_eq!(cancelled.state, "cancelled");
        assert!(cancelled.owner_agent.is_none());
        let events = store.list_task_events(running_id, 20).await.unwrap();
        assert!(events
            .iter()
            .any(|event| event.kind == "task.cancel_requested"));
        assert!(events.iter().any(|event| event.kind == "task.cancelled"));
    }

    #[tokio::test]
    async fn usage_observations_fold_into_run_aggregates_atomically() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "measure me").await.unwrap();

        let record = |id: &str, input: i64, output: i64, cost: i64, ok: bool| UsageRecord {
            id: id.into(),
            ts: chrono::Utc::now().to_rfc3339(),
            provider: "openai".into(),
            model: "gpt-4o".into(),
            run_id: Some(run.to_string()),
            input_tokens: input,
            output_tokens: output,
            cached: None,
            reasoning: None,
            cost_micros: cost,
            latency_ms: 25,
            ok,
            error_kind: if ok { None } else { Some("unavailable".into()) },
        };
        store
            .apply_provider_usage(&record("usage-1", 120, 40, 900, true), 1)
            .await
            .unwrap();
        store
            .apply_provider_usage(&record("usage-2", 30, 10, 100, true), 1)
            .await
            .unwrap();
        // A failed call still counts as a step but contributes no tokens or cost.
        store
            .apply_provider_usage(&record("usage-3", 0, 0, 0, false), 1)
            .await
            .unwrap();

        let row = store.get_run(run).await.unwrap().unwrap();
        assert_eq!(row.tokens_in, 150);
        assert_eq!(row.tokens_out, 50);
        assert_eq!(row.cost_micros, 1000);
        assert_eq!(row.steps, 3);

        let totals = store.usage_totals(Some(run.to_string())).await.unwrap();
        assert_eq!(totals.requests, 3);
        assert_eq!(totals.failures, 1);
        assert_eq!(totals.input_tokens, 150);
        assert_eq!(totals.output_tokens, 50);
        assert_eq!(totals.cost_micros, 1000);
        assert_eq!(store.usage_totals(None).await.unwrap(), totals);

        let scoped = store
            .list_usage_records(Some(run.to_string()), 10)
            .await
            .unwrap();
        assert_eq!(scoped.len(), 3);
        assert_eq!(scoped[0].id, "usage-3");
        let other_run = RunId::new();
        assert!(store
            .list_usage_records(Some(other_run.to_string()), 10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn provider_usage_is_included_once_in_every_ancestor_run_aggregate() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let root = RunId::new();
        let child = RunId::new();
        let grandchild = RunId::new();
        store.create_run(root, thread, "root").await.unwrap();
        store
            .create_run_with_parent(child, thread, "child", Some(root))
            .await
            .unwrap();
        store
            .create_run_with_parent(grandchild, thread, "grandchild", Some(child))
            .await
            .unwrap();

        store
            .apply_provider_usage(
                &UsageRecord {
                    id: "grandchild-usage".into(),
                    ts: chrono::Utc::now().to_rfc3339(),
                    provider: "test".into(),
                    model: "mock".into(),
                    run_id: Some(grandchild.to_string()),
                    input_tokens: 7,
                    output_tokens: 3,
                    cached: None,
                    reasoning: None,
                    cost_micros: 11,
                    latency_ms: 1,
                    ok: true,
                    error_kind: None,
                },
                1,
            )
            .await
            .unwrap();

        for run in [grandchild, child, root] {
            let row = store.get_run(run).await.unwrap().unwrap();
            assert_eq!(
                (row.tokens_in, row.tokens_out, row.cost_micros, row.steps),
                (7, 3, 11, 1)
            );
        }
    }

    #[tokio::test]
    async fn run_state_lifecycle() {
        let store = memory_store().await;
        let run = RunId::new();
        let thr = ThreadId::new();
        store.create_thread(thr, None, None).await.unwrap();
        store.create_run(run, thr, "hello").await.unwrap();
        store
            .transition_run_state(run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(run, RunState::Running)
            .await
            .unwrap();
        let seq = store.next_event_seq(run).await.unwrap();
        store
            .insert_event(&EventRow {
                id: EventId::new().to_string(),
                run_id: run.to_string(),
                seq,
                kind: "progress".into(),
                severity: "info".into(),
                message: "run started".into(),
                payload: "{}".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
            .unwrap();
        let events = store.list_events(run, 10).await.unwrap();
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].kind, "run.created");
        assert_eq!(events[1].kind, "run.state_changed");
        assert_eq!(events[2].kind, "run.state_changed");
        assert_eq!(events[3].message, "run started");
        assert_eq!(
            events.iter().map(|event| event.seq).collect::<Vec<_>>(),
            vec![1, 2, 3, 4]
        );
        let row = store.get_run(run).await.unwrap().unwrap();
        assert_eq!(row.state, "running");
        let active = store.list_active_runs().await.unwrap();
        assert_eq!(active.len(), 1);
    }

    #[tokio::test]
    async fn startup_recovery_pauses_simple_chats_and_finalizes_other_runs() {
        let directory = tempdir().unwrap();
        let database = directory.path().join("startup-recovery.db");
        let store = Store::new(&database).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();

        // Created but never advanced.
        let created = RunId::new();
        store
            .create_run(created, thread, "never started")
            .await
            .unwrap();
        // Running with a journaled cancellation request.
        let cancelled = RunId::new();
        store
            .create_run(cancelled, thread, "cancelled")
            .await
            .unwrap();
        store
            .transition_run_state(cancelled, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(cancelled, RunState::Running)
            .await
            .unwrap();
        store.request_run_cancellation(cancelled).await.unwrap();
        let resumable = RunId::new();
        store
            .create_run(resumable, thread, "please continue")
            .await
            .unwrap();
        store
            .transition_run_state(resumable, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(resumable, RunState::Running)
            .await
            .unwrap();
        store
            .insert_message(&MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: thread.to_string(),
                role: "user".into(),
                parts: serde_json::to_string(&vec![phoenix_core::ContentPart::text(
                    "please continue",
                )])
                .unwrap(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: Some(resumable.to_string()),
            })
            .await
            .unwrap();
        let first_bot = store
            .create_bot(
                "recover-bot-one",
                None,
                "general",
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "test",
            )
            .await
            .unwrap();
        let child_thread = ThreadId::new();
        store.create_thread(child_thread, None, None).await.unwrap();
        let child_run = RunId::new();
        store
            .create_run_with_parent(child_run, child_thread, "child work", Some(resumable))
            .await
            .unwrap();
        store.set_run_agent(child_run, &first_bot.id).await.unwrap();
        store
            .transition_run_state(child_run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(child_run, RunState::Running)
            .await
            .unwrap();
        store
            .insert_message(&MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: child_thread.to_string(),
                role: "user".into(),
                parts: serde_json::to_string(&vec![phoenix_core::ContentPart::text("child work")])
                    .unwrap(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: Some(child_run.to_string()),
            })
            .await
            .unwrap();
        let second_bot = store
            .create_bot(
                "recover-bot-two",
                None,
                "general",
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "test",
            )
            .await
            .unwrap();
        let grandchild_thread = ThreadId::new();
        store
            .create_thread(grandchild_thread, None, None)
            .await
            .unwrap();
        let grandchild_run = RunId::new();
        store
            .create_run_with_parent(
                grandchild_run,
                grandchild_thread,
                "nested child work",
                Some(child_run),
            )
            .await
            .unwrap();
        store
            .set_run_agent(grandchild_run, &second_bot.id)
            .await
            .unwrap();
        store
            .transition_run_state(grandchild_run, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(grandchild_run, RunState::Running)
            .await
            .unwrap();
        store
            .insert_message(&MessageRow {
                id: phoenix_core::MessageId::new().to_string(),
                thread_id: grandchild_thread.to_string(),
                role: "user".into(),
                parts: serde_json::to_string(&vec![phoenix_core::ContentPart::text(
                    "nested child work",
                )])
                .unwrap(),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                run_id: Some(grandchild_run.to_string()),
            })
            .await
            .unwrap();
        // Terminal runs must not be touched by recovery.
        let completed = RunId::new();
        store.create_run(completed, thread, "done").await.unwrap();
        store
            .transition_run_state(completed, RunState::Ready)
            .await
            .unwrap();
        store
            .transition_run_state(completed, RunState::Running)
            .await
            .unwrap();
        store
            .transition_run_state(completed, RunState::Completed)
            .await
            .unwrap();

        // Closing and reopening the database models a fresh process: recovery must use only
        // durable run/event state, not an in-memory registry from the previous Store.
        drop(store);
        let store = Store::new(&database).unwrap();
        let summary = store.recover_in_flight_runs().await.unwrap();
        assert_eq!(summary.failed, 1, "{summary:?}");
        assert_eq!(summary.cancelled, 1);
        assert_eq!(summary.resumable, 3);
        assert_eq!(summary.total(), 5);

        let failed_row = store.get_run(created).await.unwrap().unwrap();
        assert_eq!(failed_row.state, "failed");
        assert!(failed_row
            .error
            .as_deref()
            .unwrap()
            .contains("process stopped"));
        let cancelled_row = store.get_run(cancelled).await.unwrap().unwrap();
        assert_eq!(cancelled_row.state, "cancelled");
        let resumable_row = store.get_run(resumable).await.unwrap().unwrap();
        assert_eq!(resumable_row.state, "paused");
        assert!(resumable_row.ended_at.is_none());
        assert_eq!(
            store.get_run(child_run).await.unwrap().unwrap().state,
            "paused"
        );
        assert_eq!(
            store.get_run(grandchild_run).await.unwrap().unwrap().state,
            "paused"
        );
        assert!(store.is_resumable_subagent(child_run).await.unwrap());
        assert!(store.is_resumable_subagent(grandchild_run).await.unwrap());
        assert_eq!(
            store.get_run(completed).await.unwrap().unwrap().state,
            "completed"
        );

        let recovery_events = store.list_events(created, 10).await.unwrap();
        let recovered = recovery_events
            .iter()
            .find(|event| event.kind == "run.recovered")
            .expect("recovery must be journaled");
        assert!(recovered.payload.contains("in flight"));
        assert_eq!(
            recovery_events.last().unwrap().kind,
            "run.recovered",
            "recovery event is appended after prior lifecycle events"
        );
        assert!(store
            .list_events(cancelled, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == "run.recovered" && event.payload.contains("cancellation")));
        assert!(store
            .list_events(resumable, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == "run.recovered" && event.payload.contains("resumable")));
        assert!(store
            .list_events(child_run, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == "run.recovered" && event.payload.contains("subagent")));
        assert!(!store
            .list_events(completed, 10)
            .await
            .unwrap()
            .iter()
            .any(|event| event.kind == "run.recovered"));

        assert_eq!(store.recover_in_flight_runs().await.unwrap().total(), 0);
    }

    #[tokio::test]
    async fn concurrent_event_appends_receive_unique_ordered_sequences() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .create_run(run, thread, "parallel events")
            .await
            .unwrap();
        let mut jobs = tokio::task::JoinSet::new();
        for index in 0..24 {
            let store = store.clone();
            let row = EventRow {
                id: EventId::new().to_string(),
                run_id: run.to_string(),
                seq: 0,
                kind: "test.concurrent".into(),
                severity: "info".into(),
                message: format!("event {index}"),
                payload: "{}".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            jobs.spawn(async move { store.append_event(&row).await.unwrap() });
        }
        while let Some(result) = jobs.join_next().await {
            result.unwrap();
        }
        let events = store.list_events(run, 100).await.unwrap();
        assert_eq!(events.len(), 25); // Includes the atomic run.created event.
        assert_eq!(
            events.iter().map(|event| event.seq).collect::<Vec<_>>(),
            (1..=25).collect::<Vec<_>>()
        );
    }

    #[tokio::test]
    async fn agent_progress_is_validated_rate_limited_and_capped() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        let parent = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store
            .create_run(parent, thread, "parent progress test")
            .await
            .unwrap();
        store
            .create_run_with_parent(run, thread, "progress test", Some(parent))
            .await
            .unwrap();
        assert!(store.append_agent_progress(run, "working").await.unwrap());
        // The rate limit is a one-second window. The stored timestamp is moved into the
        // future so the assertion does not depend on how fast the machine runs the test.
        store.pool.with_conn(|connection| {
            connection.execute(
                "UPDATE run_events SET created_at = ?1 WHERE run_id = ?2 AND kind = 'agent.progress'",
                params![
                    (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc3339(),
                    run.to_string()
                ],
            )
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
            Ok(())
        }).unwrap();
        assert!(!store.append_agent_progress(run, "too soon").await.unwrap());
        assert!(store.append_agent_progress(run, "").await.is_err());
        assert!(store
            .append_agent_progress(run, &"x".repeat(1025))
            .await
            .is_err());

        // Age each admitted note to exercise the cap without sleeping in the test.
        for _ in 1..32 {
            store.pool.with_conn(|connection| {
                connection.execute(
                    "UPDATE run_events SET created_at = ?1 WHERE run_id = ?2 AND kind = 'agent.progress'",
                    params!["2000-01-01T00:00:00+00:00", run.to_string()],
                ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            }).unwrap();
            assert!(store
                .append_agent_progress(run, "still working")
                .await
                .unwrap());
        }
        store.pool.with_conn(|connection| {
            connection.execute(
                "UPDATE run_events SET created_at = ?1 WHERE run_id = ?2 AND kind = 'agent.progress'",
                params!["2000-01-01T00:00:00+00:00", run.to_string()],
            ).map_err(|error| PhoenixError::Storage(error.to_string()))?;
            Ok(())
        }).unwrap();
        assert!(!store
            .append_agent_progress(run, "cap reached")
            .await
            .unwrap());
        assert_eq!(
            store
                .list_events(run, 100)
                .await
                .unwrap()
                .iter()
                .filter(|event| event.kind == "agent.progress")
                .count(),
            32
        );
        let activity = store.list_child_run_activity(parent, 10).await.unwrap();
        assert_eq!(activity.len(), 1);
        assert_eq!(activity[0].run.id, run.to_string());
        assert!(activity[0]
            .latest_progress_payload
            .as_deref()
            .unwrap()
            .contains("still working"));
    }

    #[tokio::test]
    async fn event_cursor_is_exclusive_bounded_and_run_scoped() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        let run = RunId::new();
        store.create_thread(thread, None, None).await.unwrap();
        store.create_run(run, thread, "cursor").await.unwrap();
        for index in 0..5 {
            store
                .append_event(&EventRow {
                    id: EventId::new().to_string(),
                    run_id: run.to_string(),
                    seq: 0,
                    kind: "cursor.test".into(),
                    severity: "info".into(),
                    message: format!("event {index}"),
                    payload: "{}".into(),
                    created_at: chrono::Utc::now().to_rfc3339(),
                })
                .await
                .unwrap();
        }
        let page = store.list_events_after(run, 3, 2).await.unwrap();
        assert_eq!(
            page.iter().map(|event| event.seq).collect::<Vec<_>>(),
            vec![4, 5]
        );
        assert!(store.list_events_after(run, 0, 0).await.unwrap().len() > 0);
        assert!(store.list_events_after(run, -1, 5).await.is_err());
        assert_eq!(store.latest_event_seq(run).await.unwrap(), 6);
    }

    #[tokio::test]
    async fn migration_repairs_legacy_duplicate_event_sequences_without_dropping_events() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("legacy.db");
        let thread = ThreadId::new();
        let run = RunId::new();
        {
            let connection = Connection::open(&database).unwrap();
            connection
                .execute_batch(include_str!("../../../migrations/0001_init.sql"))
                .unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL DEFAULT (datetime('now')));
                     INSERT INTO schema_migrations(version, name) VALUES (1, '0001_init');",
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO threads(id) VALUES (?1)",
                    params![thread.to_string()],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO runs(id, thread_id, state, input) VALUES (?1, ?2, 'running', 'legacy')",
                    params![run.to_string(), thread.to_string()],
                )
                .unwrap();
            for id in ["legacy-a", "legacy-b"] {
                connection
                    .execute(
                        "INSERT INTO run_events(id, run_id, seq, kind, severity, message) VALUES (?1, ?2, 1, 'log', 'info', ?1)",
                        params![id, run.to_string()],
                    )
                    .unwrap();
            }
        }
        let store = Store::new(&database).unwrap();
        let events = store.list_events(run, 10).await.unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events.iter().map(|event| event.seq).collect::<Vec<_>>(),
            vec![1, 2]
        );
    }

    #[tokio::test]
    async fn goals_own_tasks_and_task_transitions_are_validated() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        let now = chrono::Utc::now().to_rfc3339();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Build backend slice".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: now,
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let task_id = TaskId::new();
        store
            .insert_task(&TaskRow {
                id: task_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: None,
                title: "Implement API".into(),
                description: None,
                role: None,
                state: TaskState::Pending.as_str().into(),
                priority: 0,
                acceptance: Some("API compiles".into()),
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
            })
            .await
            .unwrap();
        assert_eq!(store.list_goals(10).await.unwrap().len(), 1);
        assert_eq!(store.list_tasks_by_goal(goal_id).await.unwrap().len(), 1);
        assert!(store
            .update_task_state(task_id, TaskState::Completed)
            .await
            .is_err());
        store
            .update_task_state(task_id, TaskState::Ready)
            .await
            .unwrap();
        let claim = store
            .claim_next_task("worker-test", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, task_id.to_string());
        store
            .complete_task_claim(
                task_id,
                "worker-test",
                "API compiles",
                serde_json::json!({"checks": ["cargo check"]}),
            )
            .await
            .unwrap();
        assert_eq!(
            store.get_task(task_id).await.unwrap().unwrap().state,
            "completed"
        );
    }

    #[tokio::test]
    async fn kanban_lists_cards_and_assigns_an_owner() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Kanban".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let first = TaskId::new();
        let second = TaskId::new();
        store
            .insert_task(&test_task(first, goal_id, "first"))
            .await
            .unwrap();
        store
            .insert_task(&test_task(second, goal_id, "second"))
            .await
            .unwrap();
        assert_eq!(store.list_tasks(10).await.unwrap().len(), 2);
        assert!(store.assign_task_owner(first, Some("bot-a")).await.unwrap());
        assert_eq!(
            store
                .get_task(first)
                .await
                .unwrap()
                .unwrap()
                .owner_agent
                .as_deref(),
            Some("bot-a")
        );
        assert!(store.assign_task_owner(first, None).await.unwrap());
        assert!(store
            .get_task(first)
            .await
            .unwrap()
            .unwrap()
            .owner_agent
            .is_none());
        assert!(!store
            .assign_task_owner(TaskId::new(), Some("nobody"))
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn task_plan_is_atomic_and_persists_dag() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Plan graph".into(),
                description: None,
                state: GoalState::Draft.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let first = TaskId::new();
        let second = TaskId::new();
        let make_task = |id: TaskId, title: &str| TaskRow {
            id: id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: title.into(),
            description: None,
            role: Some("coder".into()),
            state: TaskState::Pending.as_str().into(),
            priority: 0,
            acceptance: None,
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 2,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
        };
        let rows = vec![make_task(first, "Implement"), make_task(second, "Review")];
        assert!(store
            .apply_goal_task_plan(
                goal_id,
                "{}".into(),
                rows.clone(),
                vec![(first, vec![second]), (second, vec![first])],
            )
            .await
            .is_err());
        assert!(store.list_tasks_by_goal(goal_id).await.unwrap().is_empty());
        store
            .apply_goal_task_plan(
                goal_id,
                r#"{"version":1}"#.into(),
                rows,
                vec![(first, vec![]), (second, vec![first])],
            )
            .await
            .unwrap();
        let tasks = store.list_tasks_by_goal(goal_id).await.unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(
            tasks
                .iter()
                .filter(|task| task.state == "waiting_dependency")
                .count(),
            1
        );
        assert_eq!(
            store.list_task_dependencies(second).await.unwrap(),
            vec![first]
        );
        assert_eq!(
            store
                .list_goal_task_dependency_edges(goal_id)
                .await
                .unwrap(),
            vec![(second.to_string(), first.to_string())]
        );
        assert_eq!(
            store
                .get_goal(goal_id)
                .await
                .unwrap()
                .unwrap()
                .plan
                .as_deref(),
            Some(r#"{"version":1}"#)
        );
    }

    #[tokio::test]
    async fn conditional_routes_select_one_branch_and_skip_the_other() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Conditional workflow".into(),
                description: None,
                state: GoalState::Draft.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let source = TaskId::new();
        let secondary_source = TaskId::new();
        let selected = TaskId::new();
        let rejected = TaskId::new();
        let mut secondary = test_task(secondary_source, goal_id, "Optional branch input");
        secondary.max_attempts = 1;
        let rows = vec![
            test_task(source, goal_id, "Classify"),
            secondary,
            test_task(selected, goal_id, "Selected branch"),
            test_task(rejected, goal_id, "Rejected branch"),
        ];
        store
            .apply_goal_task_plan_with_routes(
                goal_id,
                r#"{"version":2}"#.into(),
                rows,
                vec![
                    (source, vec![]),
                    (secondary_source, vec![]),
                    (selected, vec![source, secondary_source]),
                    (rejected, vec![source]),
                ],
                vec![
                    TaskRoute {
                        source,
                        target: selected,
                        condition: TaskRouteCondition::Contains {
                            value: "continue".into(),
                        },
                    },
                    TaskRoute {
                        source,
                        target: rejected,
                        condition: TaskRouteCondition::NotContains {
                            value: "continue".into(),
                        },
                    },
                    TaskRoute {
                        source: secondary_source,
                        target: selected,
                        condition: TaskRouteCondition::Always,
                    },
                ],
            )
            .await
            .unwrap();
        store
            .update_goal_state(goal_id, GoalState::Active)
            .await
            .unwrap();
        let claim = store
            .claim_next_task("route-worker", 2, 60)
            .await
            .unwrap()
            .unwrap();
        let second_claim = store
            .claim_next_task("route-worker", 2, 60)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(claim.task.id, second_claim.task.id);
        let claimed_ids = [claim.task.id.clone(), second_claim.task.id.clone()];
        assert!(claimed_ids.contains(&source.to_string()));
        assert!(claimed_ids.contains(&secondary_source.to_string()));
        store
            .complete_task_claim(
                source,
                "route-worker",
                "continue with the implementation",
                serde_json::json!({"verified": true}),
            )
            .await
            .unwrap();

        let tasks = store.list_tasks_by_goal(goal_id).await.unwrap();
        assert_eq!(
            tasks
                .iter()
                .find(|task| task.id == selected.to_string())
                .unwrap()
                .state,
            "waiting_dependency"
        );
        assert_eq!(
            tasks
                .iter()
                .find(|task| task.id == rejected.to_string())
                .unwrap()
                .state,
            "skipped"
        );
        assert_eq!(
            tasks
                .iter()
                .find(|task| task.id == selected.to_string())
                .unwrap()
                .state,
            "waiting_dependency",
            "a join waits for every incoming route to resolve"
        );
        store
            .fail_task_claim(
                secondary_source,
                "route-worker",
                "secondary input unavailable",
            )
            .await
            .unwrap();
        let next = store
            .claim_next_task("route-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.task.id, selected.to_string());
        let events = store.list_task_events(rejected, 10).await.unwrap();
        assert!(events
            .iter()
            .any(|event| event.kind == "task.route_skipped"));
    }

    #[tokio::test]
    async fn persisted_plan_routes_are_listed_with_their_decision() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Route inspection".into(),
                description: None,
                state: GoalState::Draft.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let source = TaskId::new();
        let selected = TaskId::new();
        let rows = vec![
            test_task(source, goal_id, "Classify"),
            test_task(selected, goal_id, "Selected branch"),
        ];
        store
            .apply_goal_task_plan_with_routes(
                goal_id,
                r#"{"version":3}"#.into(),
                rows,
                vec![(source, vec![]), (selected, vec![source])],
                vec![TaskRoute {
                    source,
                    target: selected,
                    condition: TaskRouteCondition::Contains {
                        value: "continue".into(),
                    },
                }],
            )
            .await
            .unwrap();

        let undecided = store.list_goal_task_routes(goal_id).await.unwrap();
        assert_eq!(undecided.len(), 1);
        assert_eq!(undecided[0].source, source.to_string());
        assert_eq!(undecided[0].target, selected.to_string());
        assert_eq!(
            undecided[0].condition,
            TaskRouteCondition::Contains {
                value: "continue".into()
            }
        );
        assert!(!undecided[0].resolved);
        assert_eq!(undecided[0].taken, None);
        assert_eq!(
            undecided[0].condition.describe(),
            "contains:continue".to_string()
        );

        store
            .update_goal_state(goal_id, GoalState::Active)
            .await
            .unwrap();
        let claim = store
            .claim_next_task("inspect-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, source.to_string());
        store
            .complete_task_claim(
                source,
                "inspect-worker",
                "continue with the implementation",
                serde_json::json!({"verified": true}),
            )
            .await
            .unwrap();

        let decided = store.list_goal_task_routes(goal_id).await.unwrap();
        assert_eq!(decided.len(), 1);
        assert!(decided[0].resolved);
        assert_eq!(decided[0].taken, Some(true));
        assert!(decided[0].evaluated_at.is_some());
    }

    #[tokio::test]
    async fn scheduler_does_not_claim_tasks_until_goal_is_active() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Activation gate".into(),
                description: None,
                state: GoalState::Draft.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let task_id = TaskId::new();
        store
            .insert_task(&test_task(task_id, goal_id, "Must wait for approval"))
            .await
            .unwrap();
        assert!(store
            .claim_next_task("gate-worker", 1, 60)
            .await
            .unwrap()
            .is_none());
        store
            .update_goal_state(goal_id, GoalState::Planning)
            .await
            .unwrap();
        assert!(store
            .claim_next_task("gate-worker", 1, 60)
            .await
            .unwrap()
            .is_none());
        store
            .update_goal_state(goal_id, GoalState::Active)
            .await
            .unwrap();
        let claim = store
            .claim_next_task("gate-worker", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, task_id.to_string());
    }

    #[tokio::test]
    async fn dependencies_reject_cycles_and_gate_ready_state_until_success() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Dependency graph".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let first = TaskId::new();
        let second = TaskId::new();
        let third = TaskId::new();
        for (id, title) in [(first, "first"), (second, "second"), (third, "third")] {
            store
                .insert_task(&test_task(id, goal_id, title))
                .await
                .unwrap();
        }
        store
            .set_task_dependencies(first, vec![second])
            .await
            .unwrap();
        store
            .set_task_dependencies(second, vec![third])
            .await
            .unwrap();
        assert!(store
            .set_task_dependencies(third, vec![first])
            .await
            .is_err());
        assert!(store
            .list_task_dependencies(third)
            .await
            .unwrap()
            .is_empty());
        assert!(store
            .update_task_state(first, TaskState::Ready)
            .await
            .is_err());

        for (task, worker) in [
            (third, "worker-third"),
            (second, "worker-second"),
            (first, "worker-first"),
        ] {
            let claim = store.claim_next_task(worker, 1, 60).await.unwrap().unwrap();
            assert_eq!(claim.task.id, task.to_string());
            store
                .complete_task_claim(
                    task,
                    worker,
                    "completed after dependencies",
                    serde_json::json!({"verified": true}),
                )
                .await
                .unwrap();
        }
        assert_eq!(
            store.get_task(first).await.unwrap().unwrap().state,
            "completed"
        );
    }

    #[tokio::test]
    async fn task_claims_enforce_capacity_worker_fencing_and_retry_budget() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Scheduled work".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let task_id = TaskId::new();
        let mut task = test_task(task_id, goal_id, "retryable job");
        task.max_attempts = 3;
        store.insert_task(&task).await.unwrap();

        let mut claims = tokio::task::JoinSet::new();
        for worker in ["worker-a", "worker-b"] {
            let store = store.clone();
            claims.spawn(async move { store.claim_next_task(worker, 1, 60).await.unwrap() });
        }
        let first = claims.join_next().await.unwrap().unwrap();
        let second = claims.join_next().await.unwrap().unwrap();
        assert!(first.is_some() ^ second.is_some());
        let claim = first.or(second).expect("one worker should claim the task");
        assert_eq!(claim.task.id, task_id.to_string());
        assert_eq!(claim.task.attempts, 1);
        let owner = claim.task.owner_agent.as_deref().unwrap().to_string();
        assert!(store
            .renew_task_lease(task_id, "impostor", 60)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .renew_task_lease(task_id, &owner, 60)
            .await
            .unwrap()
            .is_some());
        assert_eq!(
            store
                .fail_task_claim(task_id, &owner, "temporary upstream failure")
                .await
                .unwrap(),
            TaskState::Retrying
        );
        assert!(store
            .fail_task_claim(task_id, &owner, "stale worker report")
            .await
            .is_err());
        let retry = store
            .claim_next_task("worker-c", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(retry.task.id, task_id.to_string());
        assert_eq!(retry.task.attempts, 2);
        store
            .pool
            .with_conn(|connection| {
                connection
                    .execute(
                        "UPDATE tasks SET lease_expires_at = '2000-01-01T00:00:00+00:00' WHERE id = ?1",
                        params![task_id.to_string()],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
            .unwrap();
        let recovered = store
            .claim_next_task("worker-d", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.task.attempts, 3);
        assert!(store
            .fail_task_claim(task_id, "worker-c", "stale after lease recovery")
            .await
            .is_err());
        assert_eq!(
            store
                .fail_task_claim(task_id, "worker-d", "retry budget exhausted")
                .await
                .unwrap(),
            TaskState::Failed
        );
        assert_eq!(
            store.get_task(task_id).await.unwrap().unwrap().state,
            "failed"
        );
        let events = store.list_task_events(task_id, 50).await.unwrap();
        assert_eq!(
            events
                .iter()
                .map(|event| event.kind.as_str())
                .collect::<Vec<_>>(),
            vec![
                "task.ready",
                "task.claimed",
                "task.attempt_failed",
                "task.claimed",
                "task.lease_expired",
                "task.claimed",
                "task.attempt_failed"
            ]
        );
    }

    #[tokio::test]
    async fn successful_task_completion_is_fenced_and_records_evidence() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Verified completion".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        let task_id = TaskId::new();
        store
            .insert_task(&test_task(task_id, goal_id, "produce a verified result"))
            .await
            .unwrap();
        let claim = store
            .claim_next_task("worker-success", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, task_id.to_string());
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let run_id = RunId::new();
        store
            .create_run(run_id, thread_id, "task execution")
            .await
            .unwrap();
        assert!(store
            .link_task_run_claim(task_id, "impostor", run_id)
            .await
            .is_err());
        store
            .link_task_run_claim(task_id, "worker-success", run_id)
            .await
            .unwrap();
        let evidence = serde_json::json!({"checks": ["artifact exists", "validation passed"]});
        assert!(store
            .complete_task_claim(task_id, "impostor", "done", evidence.clone())
            .await
            .is_err());
        store
            .complete_task_claim(
                task_id,
                "worker-success",
                "artifact created",
                evidence.clone(),
            )
            .await
            .unwrap();
        let task = store.get_task(task_id).await.unwrap().unwrap();
        assert_eq!(task.state, "completed");
        assert_eq!(task.result.as_deref(), Some("artifact created"));
        assert_eq!(task.owner_agent, None);
        let events = store.list_task_events(task_id, 10).await.unwrap();
        assert_eq!(events.len(), 5);
        assert_eq!(events[2].kind, "task.run_linked");
        assert_eq!(events[3].kind, "task.verifying");
        let completion: serde_json::Value = serde_json::from_str(&events[4].detail).unwrap();
        assert_eq!(completion["verification_evidence"], evidence);
    }

    #[tokio::test]
    async fn operator_review_accepts_or_returns_parked_tasks_with_audit_events() {
        let store = memory_store().await;
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Review resolution".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();

        // Accepted review completes the task and preserves its recorded result.
        let accepted_id = TaskId::new();
        let mut accepted = test_task(accepted_id, goal_id, "accept me");
        accepted.max_attempts = 2;
        store.insert_task(&accepted).await.unwrap();
        let claim = store
            .claim_next_task("worker-review", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, accepted_id.to_string());
        store
            .park_task_claim_for_verification(
                accepted_id,
                "worker-review",
                "verified artifact",
                serde_json::json!({"collector":"no_evidence","status":"parked"}),
            )
            .await
            .unwrap();
        assert!(store
            .resolve_task_review(
                accepted_id,
                TaskReviewDecision::Reject,
                "operator-1",
                "",
                serde_json::json!({"note":"missing reason"}),
            )
            .await
            .is_err());
        let next = store
            .resolve_task_review(
                accepted_id,
                TaskReviewDecision::Accept,
                "operator-1",
                "checked the artifact",
                serde_json::json!({"note":"matches acceptance criteria"}),
            )
            .await
            .unwrap();
        assert_eq!(next, TaskState::Completed);
        let accepted_row = store.get_task(accepted_id).await.unwrap().unwrap();
        assert_eq!(accepted_row.state, "completed");
        assert_eq!(accepted_row.result.as_deref(), Some("verified artifact"));
        assert!(accepted_row.ended_at.is_some());
        let accepted_events = store.list_task_events(accepted_id, 20).await.unwrap();
        let resolution = accepted_events
            .iter()
            .find(|event| event.kind == "task.review_resolved")
            .expect("review must be audited");
        assert_eq!(resolution.worker_id.as_deref(), Some("operator-1"));
        let detail: serde_json::Value = serde_json::from_str(&resolution.detail).unwrap();
        assert_eq!(detail["decision"], "accept");
        assert_eq!(detail["evidence"]["note"], "matches acceptance criteria");
        // A resolved task cannot be resolved twice.
        assert!(store
            .resolve_task_review(
                accepted_id,
                TaskReviewDecision::Accept,
                "operator-1",
                "again",
                serde_json::json!({}),
            )
            .await
            .is_err());

        // Rejected review with attempts left schedules a retry through the scheduler.
        let rejected_id = TaskId::new();
        let mut rejected = test_task(rejected_id, goal_id, "reject me");
        rejected.max_attempts = 2;
        store.insert_task(&rejected).await.unwrap();
        let claim = store
            .claim_next_task("worker-review", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, rejected_id.to_string());
        store
            .park_task_claim_for_verification(
                rejected_id,
                "worker-review",
                "draft output",
                serde_json::json!({"collector":"no_evidence","status":"parked"}),
            )
            .await
            .unwrap();
        let next = store
            .resolve_task_review(
                rejected_id,
                TaskReviewDecision::Reject,
                "operator-1",
                "result did not address the acceptance criteria",
                serde_json::json!({"note":"retry with narrower scope"}),
            )
            .await
            .unwrap();
        assert_eq!(next, TaskState::Retrying);
        let rejected_row = store.get_task(rejected_id).await.unwrap().unwrap();
        assert_eq!(rejected_row.state, "retrying");
        assert_eq!(rejected_row.attempts, 1);

        // The retry is claimed again and a second rejection exhausts the budget into failure.
        let claim = store
            .claim_next_task("worker-review", 1, 60)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(claim.task.id, rejected_id.to_string());
        assert_eq!(claim.task.attempts, 2);
        store
            .park_task_claim_for_verification(
                rejected_id,
                "worker-review",
                "draft output again",
                serde_json::json!({"collector":"no_evidence","status":"parked"}),
            )
            .await
            .unwrap();
        let next = store
            .resolve_task_review(
                rejected_id,
                TaskReviewDecision::Reject,
                "operator-1",
                "still incomplete",
                serde_json::json!({"note":"give up"}),
            )
            .await
            .unwrap();
        assert_eq!(next, TaskState::Failed);
        let rejected_row = store.get_task(rejected_id).await.unwrap().unwrap();
        assert_eq!(rejected_row.state, "failed");
        assert_eq!(rejected_row.error.as_deref(), Some("still incomplete"));
        assert!(rejected_row.ended_at.is_some());
    }

    #[tokio::test]
    async fn task_goal_relation_migration_preserves_existing_tasks_and_dependencies() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("legacy_tasks.db");
        let thread = ThreadId::new();
        let run = RunId::new();
        let parent = TaskId::new();
        let child = TaskId::new();
        {
            let connection = Connection::open(&database).unwrap();
            connection
                .execute_batch(include_str!("../../../migrations/0001_init.sql"))
                .unwrap();
            connection
                .execute_batch(include_str!(
                    "../../../migrations/0002_atomic_run_events.sql"
                ))
                .unwrap();
            connection
                .execute_batch(
                    "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL DEFAULT (datetime('now')));
                     INSERT INTO schema_migrations(version, name) VALUES (1, '0001_init'), (2, '0002_atomic_run_events');",
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO threads(id) VALUES (?1)",
                    params![thread.to_string()],
                )
                .unwrap();
            connection
                .execute("INSERT INTO runs(id, thread_id, state, input) VALUES (?1, ?2, 'running', 'legacy')", params![run.to_string(), thread.to_string()])
                .unwrap();
            for id in [parent, child] {
                connection
                    .execute(
                        "INSERT INTO tasks(id, goal_id, title) VALUES (?1, ?2, ?1)",
                        params![id.to_string(), run.to_string()],
                    )
                    .unwrap();
            }
            connection
                .execute(
                    "INSERT INTO task_deps(task_id, depends_on) VALUES (?1, ?2)",
                    params![child.to_string(), parent.to_string()],
                )
                .unwrap();
        }
        let store = Store::new(&database).unwrap();
        let migrated = store.get_task(child).await.unwrap().unwrap();
        assert_eq!(migrated.goal_id, run.to_string());
        let dependency_count = store
            .pool
            .with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT COUNT(*) FROM task_deps WHERE task_id = ?1 AND depends_on = ?2",
                        params![child.to_string(), parent.to_string()],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .unwrap();
        assert_eq!(dependency_count, 1);
        let violations = store
            .pool
            .with_conn(|connection| {
                connection
                    .prepare("PRAGMA foreign_key_check")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .query_map([], |_| Ok(()))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
            .unwrap();
        assert!(violations.is_empty());
    }

    #[tokio::test]
    async fn memory_search_by_keyword() {
        let store = memory_store().await;
        let mut item = memory_row(
            &MemoryId::new().to_string(),
            "Important details about the project architecture",
        );
        item.summary = Some("architecture notes".into());
        item.source_kind = Some("conversation".into());
        item.confidence = 0.9;
        item.salience = 1.0;
        item.tags = "rust,design".into();
        store.insert_memory(&item).await.unwrap();
        let results = store.search_memory("architecture", None, 10).await.unwrap();
        assert_eq!(results.len(), 1);
    }

    #[tokio::test]
    async fn memory_search_ignores_expired_superseded_and_like_wildcards() {
        let store = memory_store().await;
        let live = memory_row("live", "SQLite memory stays current");
        let mut expired = memory_row("expired", "SQLite memory expired");
        expired.expires_at = Some("2000-01-01T00:00:00Z".into());
        let mut superseded = memory_row("superseded", "SQLite memory replaced");
        superseded.superseded_by = Some("live".into());
        let unrelated = memory_row("unrelated", "ordinary note");
        for row in [&live, &expired, &superseded, &unrelated] {
            store.insert_memory(row).await.unwrap();
        }

        let hits = store
            .search_memory("SQLite", Some("workspace"), 20)
            .await
            .unwrap();
        assert_eq!(
            hits.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["live"]
        );
        assert!(store
            .search_memory("%", Some("workspace"), 20)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(store.prune_expired_memories().await.unwrap(), 1);
        assert!(store.get_memory("expired").await.unwrap().is_none());
        assert_eq!(
            store.get_memory("unrelated").await.unwrap().unwrap().id,
            "unrelated"
        );
    }

    #[tokio::test]
    async fn threads_can_be_archived_restored_and_deleted() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        store
            .create_thread(thread, Some("a session"), None)
            .await
            .unwrap();

        assert!(store.archive_thread(thread).await.unwrap());
        let archived = store.get_thread(thread).await.unwrap().unwrap();
        assert!(archived
            .title
            .as_deref()
            .unwrap_or_default()
            .starts_with("[archived] "));

        assert!(store.unarchive_thread(thread).await.unwrap());
        let restored = store.get_thread(thread).await.unwrap().unwrap();
        assert_eq!(restored.title.as_deref(), Some("a session"));

        // Archiving twice does not stack the marker.
        store.archive_thread(thread).await.unwrap();
        store.archive_thread(thread).await.unwrap();
        let archived = store.get_thread(thread).await.unwrap().unwrap();
        assert_eq!(
            archived.title.as_deref(),
            Some("[archived] a session"),
            "the archive marker must not be applied twice"
        );

        assert!(store.delete_thread(thread).await.unwrap());
        assert!(store.get_thread(thread).await.unwrap().is_none());
        // Deleting a thread that is gone is not an error, it just reports "not found".
        assert!(!store.delete_thread(thread).await.unwrap());
    }

    #[tokio::test]
    async fn list_messages_returns_most_recent_in_chronological_order() {
        let store = memory_store().await;
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        for index in 0..3 {
            let message = MessageRow {
                id: format!("msg-{index}"),
                thread_id: thread.to_string(),
                role: "user".into(),
                parts: format!("[{{\"type\":\"text\",\"text\":\"{index}\"}}]"),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                created_at: format!("2026-01-01T00:00:0{index}Z"),
                run_id: None,
            };
            store.insert_message(&message).await.unwrap();
        }
        let messages = store.list_messages(thread, 2).await.unwrap();
        assert_eq!(
            messages
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            vec!["msg-1", "msg-2"]
        );
    }
    #[tokio::test]
    async fn kv_round_trip() {
        let store = memory_store().await;
        store.kv_set("key1", "val1").await.unwrap();
        assert_eq!(
            store.kv_get("key1").await.unwrap(),
            Some("val1".to_string())
        );
        store.kv_set("key1", "val2").await.unwrap();
        assert_eq!(
            store.kv_get("key1").await.unwrap(),
            Some("val2".to_string())
        );
    }
}

#[cfg(test)]
mod failure_class_tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_failed_run_carries_the_class_of_its_failure() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "the work").await.unwrap();
        store
            .transition_run_state_with_error(
                run,
                RunState::Failed,
                Some("the provider rejected the credential".into()),
            )
            .await
            .unwrap();
        assert!(store.set_run_failure_class(run, "auth").await.unwrap());

        let row = store.get_run(run).await.unwrap().expect("the run exists");
        assert_eq!(row.failure_class.as_deref(), Some("auth"));
    }

    #[tokio::test]
    async fn a_class_is_only_recorded_for_a_stopped_run() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let thread = ThreadId::new();
        store.create_thread(thread, None, None).await.unwrap();
        let run = RunId::new();
        store.create_run(run, thread, "the work").await.unwrap();
        assert!(!store.set_run_failure_class(run, "auth").await.unwrap());
    }
}
