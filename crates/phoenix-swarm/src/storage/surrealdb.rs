//! SurrealDB-backed implementation of the [`SwarmStore`] trait.
//!
//! SurrealDB understands `serde` natively, so the [`crate::types`] structures are stored
//! as records directly (no JSON-column encoding needed). Records are keyed as
//! `table:<id>` and the SurrealQL `UPSERT`/`UPDATE ... RETURN AFTER` statements give us
//! idempotent writes and atomic compare-and-set respectively.
//!
//! Atomicity:
//! * `claim_lease` issues an `UPDATE ... WHERE state = 'available' RETURN AFTER`; SurrealDB
//!   applies record updates atomically, so if the filter matches zero rows (another worker
//!   already claimed/reassigned) we observe an empty result and return
//!   [`SwarmError::ClaimRaceLost`].
//! * `append_event` computes the next `seq` as `max(seq) + 1` inside a `BEGIN/COMMIT`
//!   transaction and persists before returning, satisfying the strictly-increasing contract.

#![cfg(feature = "surrealdb")]

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::Serialize;
use surrealdb::engine::any::Any;
use surrealdb::engine::local::Db;
use surrealdb::engine::remote::ws::Ws;
use surrealdb::Surreal;

use crate::error::{Result, SwarmError};
use crate::types::*;
use crate::storage::SwarmStore;

const DB_NAME: &str = "swarm";

#[derive(serde::Deserialize)]
struct SchemaVersionRecord {
    version: u32,
}

/// A SurrealDB-backed durable store, generic over the engine (`Db` in-memory by default,
/// `Ws` for a remote endpoint).
pub struct SurrealSwarmStore<E = Db> {
    db: Surreal<E>,
    /// Prefix used only when the store is sharing Phoenix's primary database.
    /// Standalone legacy stores retain their original record names.
    table_prefix: &'static str,
}

impl<E> SurrealSwarmStore<E> {
    fn table(&self, name: &str) -> String {
        format!("{}{}", self.table_prefix, name)
    }

    fn index(&self, name: &str) -> String {
        format!("{}{}", self.table_prefix, name)
    }
}

impl<E> std::fmt::Debug for SurrealSwarmStore<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealSwarmStore").finish()
    }
}

/// Map a native SurrealDB error into [`SwarmError::Surreal`].
fn surr(e: surrealdb::Error) -> SwarmError {
    SwarmError::Surreal(e.to_string())
}

/// Run a query and collect its first result set.
async fn many<E, T: DeserializeOwned>(resp: surrealdb::Response) -> Result<Vec<T>> {
    let mut resp = resp;
    resp.check().map_err(surr)?;
    let v: Vec<T> = resp.take(0).map_err(surr)?;
    Ok(v)
}

/// Run a query and return at most one row.
async fn one<E, T: DeserializeOwned>(resp: surrealdb::Response) -> Result<Option<T>> {
    Ok(many::<E, T>(resp).await?.into_iter().next())
}

/// Idempotent create-or-replace of a single record under `table:<id>`.
async fn upsert<E, T: Serialize>(db: &Surreal<E>, table: &str, id: &str, data: &T) -> Result<()> {
    let mut resp = db
        .query("UPSERT type::thing($t, $id) CONTENT $data RETURN AFTER")
        .bind(("t", table))
        .bind(("id", id))
        .bind(("data", data))
        .await
        .map_err(surr)?;
    resp.check().map_err(surr)?;
    Ok(())
}

impl SurrealSwarmStore<Db> {
    /// Connect to an in-memory SurrealDB store (the documented development path). When
    /// `endpoint` is `None` this uses the local `Db` engine; a remote endpoint is served
    /// by [`SurrealSwarmStore::<Ws>::connect_remote`].
    pub async fn connect(endpoint: Option<&str>, namespace: &str) -> Result<Self> {
        if endpoint.is_some() {
            // The requested field type is `Surreal<Db>`; a remote Ws engine is a distinct
            // type. Callers wanting a remote endpoint should use `connect_remote`, which
            // returns `SurrealSwarmStore<Ws>`.
            return Err(SwarmError::Surreal(
                "remote endpoint requires connect_remote() -> SurrealSwarmStore<Ws>".into(),
            ));
        }
        let db = Surreal::new::<Db>(()).await.map_err(surr)?;
        db.use_ns(namespace).await.map_err(surr)?;
        db.use_db(DB_NAME).await.map_err(surr)?;
        Ok(SurrealSwarmStore { db, table_prefix: "" })
    }

    /// Connect to a remote SurrealDB server over WebSocket.
    pub async fn connect_remote(endpoint: &str, namespace: &str) -> Result<SurrealSwarmStore<Ws>> {
        let db = Surreal::new::<Ws>(endpoint.to_string()).await.map_err(surr)?;
        db.use_ns(namespace).await.map_err(surr)?;
        db.use_db(DB_NAME).await.map_err(surr)?;
        Ok(SurrealSwarmStore { db, table_prefix: "" })
    }
}

impl SurrealSwarmStore<Any> {
    /// Build the swarm adapter over an already-selected SurrealDB database handle.
    ///
    /// Phoenix's primary storage composition owns database connection, namespace and
    /// database selection. This constructor deliberately performs none of those actions;
    /// it shares that configured handle and stores swarm records in the same primary DB.
    pub fn from_shared_database(db: Surreal<Any>) -> Self {
        Self {
            db,
            table_prefix: "phoenix_swarm_",
        }
    }
}

/// The SwarmStore implementation, shared verbatim across engine types via a macro.
macro_rules! impl_swarm_store_for {
    ($engine:ty) => {
        #[async_trait]
        impl SwarmStore for SurrealSwarmStore<$engine> {
            async fn migrate(&self) -> Result<()> {
                // Tables are lazily created on first write; we still define them (and a few
                // lookup indexes) idempotently so the schema is explicit.
                let credential = self.table("credential");
                let session = self.table("session");
                let lease = self.table("task_lease");
                let message = self.table("message");
                let event = self.table("swarm_event");
                let schema_version = self.table("schema_version");
                let note = self.table("note");
                let proposal = self.table("proposal");
                // Define the tiny metadata table first, then refuse a newer revision
                // before touching the domain schema. A missing marker is an older legacy
                // database and remains eligible for additive setup.
                let mut response = self
                    .db
                    .query(format!("DEFINE TABLE IF NOT EXISTS {schema_version} SCHEMALESS;"))
                    .await
                    .map_err(surr)?;
                response.check().map_err(surr)?;
                let mut response = self
                    .db
                    .query(format!("SELECT * FROM {schema_version}:current;"))
                    .await
                    .map_err(surr)?;
                response.check().map_err(surr)?;
                let versions: Vec<SchemaVersionRecord> = response.take(0).map_err(surr)?;
                if let Some(version) = versions.first().map(|record| record.version) {
                    if version > crate::storage::migrate::CURRENT_SCHEMA_VERSION {
                        return Err(SwarmError::Storage(format!(
                            "database Swarm schema revision {version} is newer than this Phoenix build supports ({})",
                            crate::storage::migrate::CURRENT_SCHEMA_VERSION
                        )));
                    }
                }
                let stmts = [
                    format!("DEFINE TABLE IF NOT EXISTS {credential} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {session} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {lease} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {message} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {event} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {note} SCHEMALESS;"),
                    format!("DEFINE TABLE IF NOT EXISTS {proposal} SCHEMALESS;"),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {credential} FIELDS swarm_id;", self.index("cred_swarm")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {session} FIELDS swarm_id, worker_id;", self.index("sess_worker")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {lease} FIELDS task_id;", self.index("lease_task")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {event} FIELDS seq;", self.index("event_seq")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {event} FIELDS swarm_id, seq;", self.index("event_swarm_seq")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {note} FIELDS swarm_id;", self.index("note_swarm")),
                    format!("DEFINE INDEX IF NOT EXISTS {} ON TABLE {proposal} FIELDS swarm_id;", self.index("prop_swarm")),
                ];
                for s in stmts {
                    // Do not report the storage plugin as active when schema setup failed.
                    // `IF NOT EXISTS` makes these definitions safe to retry during recovery.
                    let mut response = self.db.query(s).await.map_err(surr)?;
                    response.check().map_err(surr)?;
                }
                // Publish the revision only after the idempotent table/index setup
                // succeeded. Use a prefixed record so shared-database tenants cannot
                // overwrite Phoenix's other migration ledgers.
                let version_statement = format!(
                    "UPSERT {schema_version}:current CONTENT {{ version: {}, applied_at: time::now() }}",
                    crate::storage::migrate::CURRENT_SCHEMA_VERSION,
                );
                let mut response = self.db.query(version_statement).await.map_err(surr)?;
                response.check().map_err(surr)?;
                Ok(())
            }

            // --- Credentials -----------------------------------------------

            async fn put_credential(&self, c: &Credential) -> Result<()> {
                upsert(&self.db, &self.table("credential"), &c.id, c).await
            }

            async fn get_credential(&self, id: &str) -> Result<Option<Credential>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::thing($table, $id)")
                    .bind(("table", self.table("credential")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<$engine, Credential>(resp).await
            }

            async fn revoke_credential(&self, id: &str, at: &str, reason: &str) -> Result<()> {
                let mut resp = self
                    .db
                    .query(
                        "UPDATE type::thing($table, $id) SET revoked_at = $at, revoke_reason = $r RETURN AFTER",
                    )
                    .bind(("table", self.table("credential")))
                    .bind(("id", id))
                    .bind(("at", at))
                    .bind(("r", reason))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let updated: Vec<Credential> = resp.take(0).map_err(surr)?;
                if updated.is_empty() {
                    return Err(SwarmError::NotFound(id.into()));
                }
                Ok(())
            }

            // --- Sessions ---------------------------------------------------

            async fn put_session(&self, s: &WorkerSession) -> Result<()> {
                upsert(&self.db, &self.table("session"), &s.session_id, s).await
            }

            async fn get_session(&self, id: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::thing($table, $id)")
                    .bind(("table", self.table("session")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<$engine, WorkerSession>(resp).await
            }

            async fn session_by_worker(&self, swarm_id: &str, worker_id: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s AND worker_id = $w LIMIT 1", self.table("session")))
                    .bind(("s", swarm_id))
                    .bind(("w", worker_id))
                    .await
                    .map_err(surr)?;
                one::<$engine, WorkerSession>(resp).await
            }

            async fn active_sessions(&self, swarm_id: &str) -> Result<Vec<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("session")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                let all: Vec<WorkerSession> = many::<$engine, WorkerSession>(resp).await?;
                Ok(all.into_iter().filter(|s| s.status.accepts_work()).collect())
            }

            async fn session_by_reconnect_token(&self, token: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE reconnect_token = $t LIMIT 1", self.table("session")))
                    .bind(("t", token))
                    .await
                    .map_err(surr)?;
                one::<$engine, WorkerSession>(resp).await
            }

            // --- Leases -----------------------------------------------------

            async fn put_lease(&self, l: &TaskLease) -> Result<()> {
                upsert(&self.db, &self.table("task_lease"), &l.lease_id, l).await
            }

            async fn get_lease(&self, id: &str) -> Result<Option<TaskLease>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::thing($table, $id)")
                    .bind(("table", self.table("task_lease")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<$engine, TaskLease>(resp).await
            }

            async fn lease_for_task(&self, task_id: &str) -> Result<Option<TaskLease>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE task_id = $t LIMIT 1", self.table("task_lease")))
                    .bind(("t", task_id))
                    .await
                    .map_err(surr)?;
                one::<$engine, TaskLease>(resp).await
            }

            async fn claim_lease(
                &self,
                task_id: &str,
                worker_id: &str,
                fence: FencingToken,
                generation: u64,
                now: &str,
                ttl_secs: u64,
            ) -> Result<TaskLease> {
                let expires_at = crate::storage::add_secs_rfc3339_pub(now, ttl_secs);
                let mut resp = self
                    .db
                    .query(
                        format!("UPDATE {} SET state = 'claimed', worker_id = $w, fence = $f,
                         generation = $g, claimed_at = $now, expires_at = $exp
                         WHERE task_id = $t AND state = 'available' RETURN AFTER", self.table("task_lease")),
                    )
                    .bind(("t", task_id))
                    .bind(("w", worker_id))
                    .bind(("f", fence.as_u64()))
                    .bind(("g", generation))
                    .bind(("now", now))
                    .bind(("exp", expires_at))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let updated: Vec<TaskLease> = resp.take(0).map_err(surr)?;
                match updated.into_iter().next() {
                    Some(l) => Ok(l),
                    None => Err(SwarmError::ClaimRaceLost(task_id.into())),
                }
            }

            async fn complete_lease(
                &self,
                lease_id: &str,
                partial: Option<serde_json::Value>,
                reason: Option<&str>,
            ) -> Result<()> {
                let mut resp = self
                    .db
                    .query(
                        "UPDATE type::thing($table, $id) SET state = 'completed',
                         partial_result = $p, reclaim_reason = $r RETURN AFTER",
                    )
                    .bind(("table", self.table("task_lease")))
                    .bind(("id", lease_id))
                    .bind(("p", partial))
                    .bind(("r", reason))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let updated: Vec<TaskLease> = resp.take(0).map_err(surr)?;
                if updated.is_empty() {
                    return Err(SwarmError::NotFound(lease_id.into()));
                }
                Ok(())
            }

            async fn reclaim_lease(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease> {
                let expires_at = crate::storage::add_secs_rfc3339_pub(now, 0);
                let mut resp = self
                    .db
                    .query(
                        "UPDATE type::thing($table, $id)
                         SET state = 'reclaimed', worker_id = NONE, generation = generation + 1,
                             fence = fence + 1, reclaim_reason = $r, expires_at = $now
                         WHERE state != 'completed' AND state != 'reclaimed' RETURN AFTER",
                    )
                    .bind(("table", self.table("task_lease")))
                    .bind(("id", lease_id))
                    .bind(("r", reason))
                    .bind(("now", expires_at))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let updated: Vec<TaskLease> = resp.take(0).map_err(surr)?;
                if let Some(lease) = updated.into_iter().next() {
                    return Ok(lease);
                }
                match self.get_lease(lease_id).await? {
                    Some(lease) => Err(SwarmError::LeaseStateInvalid(
                        lease_id.into(),
                        lease.state.as_str().into(),
                    )),
                    None => Err(SwarmError::NotFound(lease_id.into())),
                }
            }

            async fn expired_leases(&self, now: &str) -> Result<Vec<TaskLease>> {
                let resp = self
                    .db
                    .query(
                        format!("SELECT * FROM {} WHERE (state = 'claimed' OR state = 'held')
                         AND expires_at IS NOT NONE AND expires_at <= $now",
                            self.table("task_lease")),
                    )
                    .bind(("now", now))
                    .await
                    .map_err(surr)?;
                many::<$engine, TaskLease>(resp).await
            }

            async fn all_leases(&self) -> Result<Vec<TaskLease>> {
                let resp = self.db.query(format!("SELECT * FROM {}", self.table("task_lease"))).await.map_err(surr)?;
                many::<$engine, TaskLease>(resp).await
            }

            async fn active_leases(&self, swarm_id: &str) -> Result<Vec<TaskLease>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("task_lease")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                many::<$engine, TaskLease>(resp).await
            }

            // --- Messaging --------------------------------------------------

            async fn append_message(&self, m: &PeerMessage) -> Result<()> {
                upsert(&self.db, &self.table("message"), &m.id, m).await
            }

            async fn ack_message(&self, id: &str, at: &str) -> Result<()> {
                let mut resp = self
                    .db
                    .query(
                        "UPDATE type::thing($table, $id) SET acked = true, acked_at = $at RETURN AFTER",
                    )
                    .bind(("table", self.table("message")))
                    .bind(("id", id))
                    .bind(("at", at))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let updated: Vec<PeerMessage> = resp.take(0).map_err(surr)?;
                if updated.is_empty() {
                    return Err(SwarmError::NotFound(id.into()));
                }
                Ok(())
            }

            async fn messages_for_worker(&self, worker_id: &str, limit: usize) -> Result<Vec<PeerMessage>> {
                let resp = self
                    .db
                    .query(
                        format!("SELECT * FROM {} WHERE target.type = 'worker' AND target.value = $w
                         ORDER BY created_at DESC LIMIT $limit",
                            self.table("message")),
                    )
                    .bind(("w", worker_id))
                    .bind(("limit", limit as i64))
                    .await
                    .map_err(surr)?;
                many::<$engine, PeerMessage>(resp).await
            }

            async fn messages_for_topic(&self, topic: &str, limit: usize) -> Result<Vec<PeerMessage>> {
                let resp = self
                    .db
                    .query(
                        format!("SELECT * FROM {} WHERE target.type = 'topic' AND target.value = $t
                         ORDER BY created_at DESC LIMIT $limit",
                            self.table("message")),
                    )
                    .bind(("t", topic))
                    .bind(("limit", limit as i64))
                    .await
                    .map_err(surr)?;
                many::<$engine, PeerMessage>(resp).await
            }

            // --- Event log --------------------------------------------------

            async fn append_event(&self, e: &SwarmEvent) -> Result<EventSeq> {
                let mut resp = self
                    .db
                    .query(
                        format!("BEGIN TRANSACTION;
                         LET $m = SELECT VALUE max(seq) FROM {event};
                         LET $seq = IF array::len($m) = 0 OR $m[0] IS NONE THEN 1 ELSE $m[0] + 1 END;
                         CREATE {event} CONTENT {{
                             seq: $seq, id: $id, swarm_id: $swarm_id, task_id: $task_id,
                             worker_id: $worker_id, kind: $kind, payload: $payload, ts: $ts
                         }} RETURN AFTER;
                         COMMIT TRANSACTION;", event = self.table("swarm_event")),
                    )
                    .bind(("id", e.id.clone()))
                    .bind(("swarm_id", e.swarm_id.clone()))
                    .bind(("task_id", e.task_id.clone()))
                    .bind(("worker_id", e.worker_id.clone()))
                    .bind(("kind", e.kind.as_str()))
                    .bind(("payload", e.payload.clone()))
                    .bind(("ts", e.ts.clone()))
                    .await
                    .map_err(surr)?;
                resp.check().map_err(surr)?;
                let created: Vec<SwarmEvent> = resp.take(0).map_err(surr)?;
                created
                    .into_iter()
                    .next()
                    .map(|ev| ev.seq)
                    .ok_or_else(|| SwarmError::Surreal("append_event produced no record".into()))
            }

            async fn replay_events(&self, after_seq: EventSeq, limit: usize) -> Result<Vec<SwarmEvent>> {
                let resp = self
                    .db
                    .query(
                        format!("SELECT * FROM {} WHERE seq > $after ORDER BY seq ASC LIMIT $limit", self.table("swarm_event")),
                    )
                    .bind(("after", after_seq))
                    .bind(("limit", limit as i64))
                    .await
                    .map_err(surr)?;
                many::<$engine, SwarmEvent>(resp).await
            }

            async fn replay_events_for_swarm(&self, swarm_id: &str, after_seq: EventSeq, limit: usize) -> Result<Vec<SwarmEvent>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $swarm AND seq > $after ORDER BY seq ASC LIMIT $limit", self.table("swarm_event")))
                    .bind(("swarm", swarm_id))
                    .bind(("after", after_seq))
                    .bind(("limit", limit as i64))
                    .await
                    .map_err(surr)?;
                many::<$engine, SwarmEvent>(resp).await
            }

            async fn next_event_seq(&self) -> Result<EventSeq> {
                let resp = self
                    .db
                    .query(format!("SELECT VALUE max(seq) FROM {}", self.table("swarm_event")))
                    .await
                    .map_err(surr)?;
                let v: Vec<u64> = many::<$engine, u64>(resp).await?;
                Ok(v.into_iter().next().unwrap_or(0))
            }

            // --- Shared context (blackboard) --------------------------------

            async fn append_note(&self, n: &BlackboardNote) -> Result<()> {
                upsert(&self.db, &self.table("note"), &n.id, n).await
            }

            async fn notes(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("note")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                let all: Vec<BlackboardNote> = many::<$engine, BlackboardNote>(resp).await?;
                Ok(if scope == "*" {
                    all
                } else {
                    all.into_iter().filter(|n| n.tags.iter().any(|t| t == scope)).collect()
                })
            }

            async fn note_conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("note")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                let all: Vec<BlackboardNote> = many::<$engine, BlackboardNote>(resp).await?;
                Ok(all
                    .into_iter()
                    .filter(|n| !n.supersedes.is_empty())
                    .map(|n| (n.id, n.supersedes))
                    .collect())
            }

            // --- Planning ---------------------------------------------------

            async fn put_proposal(&self, p: &PlanProposal) -> Result<()> {
                upsert(&self.db, &self.table("proposal"), &p.id, p).await
            }

            async fn get_proposal(&self, id: &str) -> Result<Option<PlanProposal>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::thing($table, $id)")
                    .bind(("table", self.table("proposal")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<$engine, PlanProposal>(resp).await
            }

            async fn proposals_for_swarm(&self, swarm_id: &str) -> Result<Vec<PlanProposal>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("proposal")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                many::<$engine, PlanProposal>(resp).await
            }
        }
    };
}

impl_swarm_store_for!(Db);
impl_swarm_store_for!(Any);
impl_swarm_store_for!(Ws);
