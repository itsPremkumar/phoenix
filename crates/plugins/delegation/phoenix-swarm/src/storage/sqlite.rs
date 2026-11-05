//! SQLite-backed implementation of the [`SwarmStore`] trait.
//!
//! Complex, non-scalar fields (scopes, payloads, targets, tags, supersedes, edges,
//! tasks, evidence, …) are serialized to JSON text columns and round-tripped through
//! `serde_json`, so the exact [`crate::types`] structures survive a round trip. Scalar
//! fields are stored natively.
//!
//! Atomicity:
//! * `claim_lease` runs entirely inside a `BEGIN IMMEDIATE` transaction and performs a
//!   compare-and-set on `state = 'available'`; a lost race rolls back and returns
//!   [`SwarmError::ClaimRaceLost`].
//! * `append_event` uses an `INTEGER PRIMARY KEY` (rowid) so `seq` is strictly increasing
//!   and persisted before the call returns.

#![cfg(feature = "sqlite")]

use std::sync::Mutex;

use async_trait::async_trait;
use rusqlite::{params, OptionalExtension};

use crate::error::{Result, SwarmError};
use crate::storage::SwarmStore;
use crate::types::*;

/// A SQLite-backed durable store.
///
/// `Connection` is `Send` but not `Sync`; wrapping it in a `Mutex` makes the store
/// `Sync` (required by the trait) and serializes all writes so the CAS/sequence
/// guarantees hold.
pub struct SqliteSwarmStore {
    conn: Mutex<rusqlite::Connection>,
}

impl std::fmt::Debug for SqliteSwarmStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqliteSwarmStore").finish()
    }
}

impl SqliteSwarmStore {
    /// Open (or create) a SQLite database at `path`. Use `:memory:` for an in-process store.
    pub fn open(path: &str) -> Result<Self> {
        let conn = rusqlite::Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn get_conn(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        self.conn.lock().expect("sqlite mutex poisoned")
    }
}

// --- enum <-> str helpers (types.rs exposes only `as_str`, not parsing) --------

fn invalid_enum(field: &'static str, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("unknown persisted {field} value {value:?}"),
        )),
    )
}

fn lease_state_from(s: &str) -> rusqlite::Result<LeaseState> {
    match s {
        "available" => Ok(LeaseState::Available),
        "claimed" => Ok(LeaseState::Claimed),
        "held" => Ok(LeaseState::Held),
        "completed" => Ok(LeaseState::Completed),
        "expired" => Ok(LeaseState::Expired),
        "reclaimed" => Ok(LeaseState::Reclaimed),
        _ => Err(invalid_enum("lease state", s)),
    }
}

fn session_status_from(s: &str) -> rusqlite::Result<SessionStatus> {
    match s {
        "registered" => Ok(SessionStatus::Registered),
        "active" => Ok(SessionStatus::Active),
        "idle" => Ok(SessionStatus::Idle),
        "draining" => Ok(SessionStatus::Draining),
        "disconnected" => Ok(SessionStatus::Disconnected),
        "revoked" => Ok(SessionStatus::Revoked),
        _ => Err(invalid_enum("session status", s)),
    }
}

fn event_kind_from(s: &str) -> rusqlite::Result<SwarmEventKind> {
    match s {
        "credential_issued" => Ok(SwarmEventKind::CredentialIssued),
        "credential_rotated" => Ok(SwarmEventKind::CredentialRotated),
        "credential_revoked" => Ok(SwarmEventKind::CredentialRevoked),
        "worker_registered" => Ok(SwarmEventKind::WorkerRegistered),
        "heartbeat" => Ok(SwarmEventKind::Heartbeat),
        "worker_disconnected" => Ok(SwarmEventKind::WorkerDisconnected),
        "lease_claimed" => Ok(SwarmEventKind::LeaseClaimed),
        "lease_expired" => Ok(SwarmEventKind::LeaseExpired),
        "lease_reclaimed" => Ok(SwarmEventKind::LeaseReclaimed),
        "task_completed" => Ok(SwarmEventKind::TaskCompleted),
        "message_sent" => Ok(SwarmEventKind::MessageSent),
        "message_acked" => Ok(SwarmEventKind::MessageAcked),
        "note_posted" => Ok(SwarmEventKind::NotePosted),
        "plan_proposed" => Ok(SwarmEventKind::PlanProposed),
        "plan_validated" => Ok(SwarmEventKind::PlanValidated),
        "plan_activated" => Ok(SwarmEventKind::PlanActivated),
        "capacity_changed" => Ok(SwarmEventKind::CapacityChanged),
        "dead_letter" => Ok(SwarmEventKind::DeadLetter),
        "recovery_action" => Ok(SwarmEventKind::RecoveryAction),
        _ => Err(invalid_enum("event kind", s)),
    }
}

fn trust_from(s: &str) -> rusqlite::Result<TrustClass> {
    match s {
        "unverified" => Ok(TrustClass::Unverified),
        "corroborated" => Ok(TrustClass::Corroborated),
        "attested" => Ok(TrustClass::Attested),
        "contested" => Ok(TrustClass::Contested),
        _ => Err(invalid_enum("trust class", s)),
    }
}

fn proposal_status_from(s: &str) -> rusqlite::Result<ProposalStatus> {
    match s {
        "draft" => Ok(ProposalStatus::Draft),
        "proposed" => Ok(ProposalStatus::Proposed),
        "validated" => Ok(ProposalStatus::Validated),
        "activated" => Ok(ProposalStatus::Activated),
        "rejected" => Ok(ProposalStatus::Rejected),
        "superseded" => Ok(ProposalStatus::Superseded),
        _ => Err(invalid_enum("proposal status", s)),
    }
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

// ---------------------------------------------------------------------------
// SwarmStore implementation
// ---------------------------------------------------------------------------

#[async_trait]
impl SwarmStore for SqliteSwarmStore {
    async fn migrate(&self) -> Result<()> {
        // Refuse a database created by newer Phoenix code before issuing any DDL.
        // The marker table may not exist for older installations, so inspect SQLite's
        // catalog first and treat an unmarked database as the legacy starting point.
        {
            let conn = self.get_conn();
            let has_version_table = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='_schema_version')",
                [],
                |row| row.get::<_, bool>(0),
            )?;
            if has_version_table {
                let version =
                    conn.query_row("SELECT MAX(version) FROM _schema_version", [], |row| {
                        row.get::<_, Option<i64>>(0)
                    })?;
                if let Some(version) = version {
                    if version < 0 {
                        return Err(SwarmError::Storage(format!(
                            "invalid negative Swarm schema revision {version}"
                        )));
                    }
                    if version as u64 > crate::storage::migrate::CURRENT_SCHEMA_VERSION as u64 {
                        return Err(SwarmError::Storage(format!(
                            "database Swarm schema revision {version} is newer than this Phoenix build supports ({})",
                            crate::storage::migrate::CURRENT_SCHEMA_VERSION
                        )));
                    }
                }
            }
        }
        // Idempotent: each statement uses CREATE TABLE IF NOT EXISTS / CREATE INDEX IF NOT EXISTS.
        self.get_conn().execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS _schema_version (version INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS credentials (
                id TEXT PRIMARY KEY,
                owner_id TEXT NOT NULL,
                worker_id TEXT NOT NULL,
                swarm_id TEXT NOT NULL,
                token_hash TEXT NOT NULL,
                scopes TEXT NOT NULL,
                issued_at TEXT NOT NULL,
                expires_at TEXT NOT NULL,
                rotated_from TEXT,
                revoked_at TEXT,
                revoke_reason TEXT
            );
            CREATE TABLE IF NOT EXISTS sessions (
                session_id TEXT PRIMARY KEY,
                worker_id TEXT NOT NULL,
                owner_id TEXT NOT NULL,
                swarm_id TEXT NOT NULL,
                credential_id TEXT NOT NULL,
                fence INTEGER NOT NULL,
                status TEXT NOT NULL,
                registered_at TEXT NOT NULL,
                last_heartbeat TEXT NOT NULL,
                label TEXT,
                reconnect_token TEXT
            );
            CREATE TABLE IF NOT EXISTS leases (
                lease_id TEXT PRIMARY KEY,
                task_id TEXT NOT NULL UNIQUE,
                swarm_id TEXT NOT NULL,
                owner_id TEXT NOT NULL,
                worker_id TEXT,
                fence INTEGER NOT NULL,
                generation INTEGER NOT NULL,
                state TEXT NOT NULL,
                claimed_at TEXT,
                expires_at TEXT,
                partial_result TEXT,
                reclaim_reason TEXT,
                retries INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                correlation_id TEXT,
                from_worker TEXT NOT NULL,
                target_type TEXT NOT NULL,
                target_worker TEXT,
                target_topic TEXT,
                target_swarm TEXT,
                target_json TEXT NOT NULL,
                body_json TEXT NOT NULL,
                ttl_secs INTEGER,
                created_at TEXT NOT NULL,
                expires_at TEXT,
                acked INTEGER NOT NULL DEFAULT 0,
                acked_at TEXT,
                payload_size INTEGER NOT NULL,
                signature TEXT
            );
            CREATE TABLE IF NOT EXISTS events (
                seq INTEGER PRIMARY KEY,
                id TEXT NOT NULL,
                swarm_id TEXT,
                task_id TEXT,
                worker_id TEXT,
                kind TEXT NOT NULL,
                payload TEXT NOT NULL,
                ts TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS notes (
                id TEXT PRIMARY KEY,
                swarm_id TEXT NOT NULL,
                task_id TEXT,
                run_id TEXT,
                author TEXT NOT NULL,
                body TEXT NOT NULL,
                evidence TEXT NOT NULL,
                confidence REAL NOT NULL,
                trust TEXT NOT NULL,
                revision_of TEXT,
                supersedes TEXT NOT NULL,
                tags TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS proposals (
                id TEXT PRIMARY KEY,
                swarm_id TEXT NOT NULL,
                owner_id TEXT NOT NULL,
                parent_plan_id TEXT,
                tasks TEXT NOT NULL,
                edges TEXT NOT NULL,
                requested_roles TEXT NOT NULL,
                budget TEXT NOT NULL,
                acceptance TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                validated_at TEXT,
                activated_at TEXT,
                activated_by TEXT,
                reject_reason TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_cred_swarm ON credentials(swarm_id);
            CREATE INDEX IF NOT EXISTS idx_sess_worker ON sessions(swarm_id, worker_id);
            CREATE INDEX IF NOT EXISTS idx_sess_status ON sessions(swarm_id, status);
            CREATE INDEX IF NOT EXISTS idx_lease_task ON leases(task_id);
            CREATE INDEX IF NOT EXISTS idx_lease_state ON leases(state, expires_at);
            CREATE INDEX IF NOT EXISTS idx_msg_worker ON messages(target_type, target_worker);
            CREATE INDEX IF NOT EXISTS idx_msg_topic ON messages(target_type, target_topic);
            CREATE INDEX IF NOT EXISTS idx_event_seq ON events(seq);
            CREATE INDEX IF NOT EXISTS idx_event_swarm_seq ON events(swarm_id, seq);
            CREATE INDEX IF NOT EXISTS idx_note_swarm ON notes(swarm_id);
            CREATE INDEX IF NOT EXISTS idx_prop_swarm ON proposals(swarm_id);
            "#,
        )?;
        // Record the installed schema only after every idempotent DDL statement has
        // succeeded. Existing data tables are untouched; the marker is metadata only.
        let mut conn = self.get_conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM _schema_version", [])?;
        tx.execute(
            "INSERT INTO _schema_version (version) VALUES (?1)",
            [crate::storage::migrate::CURRENT_SCHEMA_VERSION as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    // --- Credentials -------------------------------------------------------

    async fn put_credential(&self, c: &Credential) -> Result<()> {
        self.get_conn().execute(
            "INSERT OR REPLACE INTO credentials
             (id, owner_id, worker_id, swarm_id, token_hash, scopes, issued_at, expires_at,
              rotated_from, revoked_at, revoke_reason)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                c.id,
                c.owner_id,
                c.worker_id,
                c.swarm_id,
                c.token_hash,
                to_json(&c.scopes)?,
                c.issued_at,
                c.expires_at,
                c.rotated_from,
                c.revoked_at,
                c.revoke_reason,
            ],
        )?;
        Ok(())
    }

    async fn get_credential(&self, id: &str) -> Result<Option<Credential>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, owner_id, worker_id, swarm_id, token_hash, scopes, issued_at, expires_at,
                    rotated_from, revoked_at, revoke_reason FROM credentials WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![id], |r| credential_from_row(r))
            .optional()?;
        Ok(row)
    }

    async fn revoke_credential(&self, id: &str, at: &str, reason: &str) -> Result<()> {
        let n = self.get_conn().execute(
            "UPDATE credentials SET revoked_at = ?1, revoke_reason = ?2 WHERE id = ?3",
            params![at, reason, id],
        )?;
        if n == 0 {
            return Err(SwarmError::NotFound(id.into()));
        }
        Ok(())
    }

    // --- Sessions ----------------------------------------------------------

    async fn put_session(&self, s: &WorkerSession) -> Result<()> {
        self.get_conn().execute(
            "INSERT OR REPLACE INTO sessions
             (session_id, worker_id, owner_id, swarm_id, credential_id, fence, status,
              registered_at, last_heartbeat, label, reconnect_token)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                s.session_id,
                s.worker_id,
                s.owner_id,
                s.swarm_id,
                s.credential_id,
                s.fence.as_u64(),
                s.status.as_str(),
                s.registered_at,
                s.last_heartbeat,
                s.label,
                s.reconnect_token,
            ],
        )?;
        Ok(())
    }

    async fn get_session(&self, id: &str) -> Result<Option<WorkerSession>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT session_id, worker_id, owner_id, swarm_id, credential_id, fence, status,
                    registered_at, last_heartbeat, label, reconnect_token FROM sessions WHERE session_id = ?1",
        )?;
        Ok(stmt
            .query_row(params![id], |r| session_from_row(r))
            .optional()?)
    }

    async fn session_by_worker(
        &self,
        swarm_id: &str,
        worker_id: &str,
    ) -> Result<Option<WorkerSession>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT session_id, worker_id, owner_id, swarm_id, credential_id, fence, status,
                    registered_at, last_heartbeat, label, reconnect_token
             FROM sessions WHERE swarm_id = ?1 AND worker_id = ?2",
        )?;
        Ok(stmt
            .query_row(params![swarm_id, worker_id], |r| session_from_row(r))
            .optional()?)
    }

    async fn active_sessions(&self, swarm_id: &str) -> Result<Vec<WorkerSession>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT session_id, worker_id, owner_id, swarm_id, credential_id, fence, status,
                    registered_at, last_heartbeat, label, reconnect_token
             FROM sessions WHERE swarm_id = ?1",
        )?;
        let rows = stmt.query_map(params![swarm_id], |r| session_from_row(r))?;
        let mut out = Vec::new();
        for r in rows {
            let s = r?;
            if s.status.accepts_work() {
                out.push(s);
            }
        }
        Ok(out)
    }

    async fn session_by_reconnect_token(&self, token: &str) -> Result<Option<WorkerSession>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT session_id, worker_id, owner_id, swarm_id, credential_id, fence, status,
                    registered_at, last_heartbeat, label, reconnect_token
             FROM sessions WHERE reconnect_token = ?1 LIMIT 1",
        )?;
        let mut rows = stmt.query_map(params![token], |r| session_from_row(r))?;
        Ok(rows.next().transpose()?)
    }

    // --- Leases ------------------------------------------------------------

    async fn put_lease(&self, l: &TaskLease) -> Result<()> {
        self.get_conn().execute(
            "INSERT OR REPLACE INTO leases
             (lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
              claimed_at, expires_at, partial_result, reclaim_reason, retries)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                l.lease_id,
                l.task_id,
                l.swarm_id,
                l.owner_id,
                l.worker_id,
                l.fence.as_u64(),
                l.generation,
                l.state.as_str(),
                l.claimed_at,
                l.expires_at,
                l.partial_result.as_ref().map(to_json).transpose()?,
                l.reclaim_reason,
                l.retries,
            ],
        )?;
        Ok(())
    }

    async fn get_lease(&self, id: &str) -> Result<Option<TaskLease>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries FROM leases WHERE lease_id = ?1",
        )?;
        Ok(stmt
            .query_row(params![id], |r| lease_from_row(r))
            .optional()?)
    }

    async fn lease_for_task(&self, task_id: &str) -> Result<Option<TaskLease>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries FROM leases WHERE task_id = ?1",
        )?;
        Ok(stmt
            .query_row(params![task_id], |r| lease_from_row(r))
            .optional()?)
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
        let mut conn = self.get_conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;

        // Find the lease for the task. Absent lease => lost race.
        let found: Option<(String, String)> = tx
            .query_row(
                "SELECT lease_id, state FROM leases WHERE task_id = ?1",
                params![task_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        let (lease_id, state) = match found {
            Some(v) => v,
            None => {
                tx.rollback()?;
                return Err(SwarmError::ClaimRaceLost(task_id.into()));
            }
        };
        // Compare-and-set precondition: only an Available lease may be claimed.
        if state != LeaseState::Available.as_str() {
            tx.rollback()?;
            return Err(SwarmError::ClaimRaceLost(task_id.into()));
        }

        let expires_at = crate::storage::add_secs_rfc3339_pub(now, ttl_secs);
        tx.execute(
            "UPDATE leases SET state = 'claimed', worker_id = ?1, fence = ?2, generation = ?3,
             claimed_at = ?4, expires_at = ?5 WHERE lease_id = ?6 AND state = 'available'",
            params![
                worker_id,
                fence.as_u64(),
                generation,
                now,
                expires_at,
                lease_id
            ],
        )?;

        let lease = tx.query_row(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries FROM leases WHERE lease_id = ?1",
            params![lease_id],
            |r| lease_from_row(r),
        )?;
        tx.commit()?;
        Ok(lease)
    }

    async fn complete_lease(
        &self,
        lease_id: &str,
        partial: Option<serde_json::Value>,
        reason: Option<&str>,
    ) -> Result<()> {
        let n = self.get_conn().execute(
            "UPDATE leases SET state = 'completed', partial_result = ?1, reclaim_reason = ?2 WHERE lease_id = ?3",
            params![partial.as_ref().map(to_json).transpose()?, reason, lease_id],
        )?;
        if n == 0 {
            return Err(SwarmError::NotFound(lease_id.into()));
        }
        Ok(())
    }

    async fn reclaim_lease(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease> {
        let mut conn = self.get_conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let cur: Option<(u64, u64, String)> = tx
            .query_row(
                "SELECT fence, generation, state FROM leases WHERE lease_id = ?1",
                params![lease_id],
                |r| {
                    Ok((
                        r.get::<_, u64>(0)?,
                        r.get::<_, u64>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        let (fence, generation, state) =
            cur.ok_or_else(|| SwarmError::NotFound(lease_id.into()))?;
        let state = lease_state_from(&state)?;
        if state.is_terminal() {
            return Err(SwarmError::LeaseStateInvalid(
                lease_id.into(),
                state.as_str().into(),
            ));
        }
        let new_fence = FencingToken(fence).next().as_u64();
        let new_gen = generation + 1;
        let expires_at = crate::storage::add_secs_rfc3339_pub(now, 0);
        tx.execute(
            "UPDATE leases SET state = 'reclaimed', worker_id = NULL, generation = ?1, fence = ?2,
             reclaim_reason = ?3, expires_at = ?4 WHERE lease_id = ?5",
            params![new_gen, new_fence, reason, expires_at, lease_id],
        )?;
        let lease = tx.query_row(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries FROM leases WHERE lease_id = ?1",
            params![lease_id],
            |r| lease_from_row(r),
        )?;
        tx.commit()?;
        Ok(lease)
    }

    async fn expired_leases(&self, now: &str) -> Result<Vec<TaskLease>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries
             FROM leases WHERE (state = 'claimed' OR state = 'held') AND expires_at IS NOT NULL AND expires_at <= ?1",
        )?;
        let rows = stmt.query_map(params![now], |r| lease_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    // --- Messaging ---------------------------------------------------------

    async fn append_message(&self, m: &PeerMessage) -> Result<()> {
        let (ttype, tw, tt, ts) = match &m.target {
            MessageTarget::Worker(w) => ("worker", Some(w.clone()), None, None),
            MessageTarget::Topic(t) => ("topic", None, Some(t.clone()), None),
            MessageTarget::Swarm(s) => ("swarm", None, None, Some(s.clone())),
        };
        self.get_conn().execute(
            "INSERT OR REPLACE INTO messages
             (id, correlation_id, from_worker, target_type, target_worker, target_topic, target_swarm,
              target_json, body_json, ttl_secs, created_at, expires_at, acked, acked_at, payload_size, signature)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                m.id, m.correlation_id, m.from_worker, ttype, tw, tt, ts,
                to_json(&m.target)?, to_json(&m.body)?, m.ttl_secs, m.created_at, m.expires_at,
                m.acked as i64, m.acked_at, m.payload_size, m.signature,
            ],
        )?;
        Ok(())
    }

    async fn ack_message(&self, id: &str, at: &str) -> Result<()> {
        let n = self.get_conn().execute(
            "UPDATE messages SET acked = 1, acked_at = ?1 WHERE id = ?2",
            params![at, id],
        )?;
        if n == 0 {
            return Err(SwarmError::NotFound(id.into()));
        }
        Ok(())
    }

    async fn messages_for_worker(&self, worker_id: &str, limit: usize) -> Result<Vec<PeerMessage>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, correlation_id, from_worker, target_json, body_json, ttl_secs, created_at,
                    expires_at, acked, acked_at, payload_size, signature
             FROM messages WHERE target_type = 'worker' AND target_worker = ?1
             ORDER BY rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![worker_id, limit as i64], |r| message_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    async fn messages_for_topic(&self, topic: &str, limit: usize) -> Result<Vec<PeerMessage>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, correlation_id, from_worker, target_json, body_json, ttl_secs, created_at,
                    expires_at, acked, acked_at, payload_size, signature
             FROM messages WHERE target_type = 'topic' AND target_topic = ?1
             ORDER BY rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![topic, limit as i64], |r| message_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    // --- Event log ---------------------------------------------------------

    async fn append_event(&self, e: &SwarmEvent) -> Result<EventSeq> {
        let mut conn = self.get_conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO events (seq, id, swarm_id, task_id, worker_id, kind, payload, ts)
             VALUES (NULL, ?1,?2,?3,?4,?5,?6,?7)",
            params![
                e.id,
                e.swarm_id,
                e.task_id,
                e.worker_id,
                e.kind.as_str(),
                to_json(&e.payload)?,
                e.ts,
            ],
        )?;
        let seq = tx.last_insert_rowid() as u64;
        tx.commit()?;
        Ok(seq)
    }

    async fn replay_events(&self, after_seq: EventSeq, limit: usize) -> Result<Vec<SwarmEvent>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT seq, id, swarm_id, task_id, worker_id, kind, payload, ts
             FROM events WHERE seq > ?1 ORDER BY seq ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_seq, limit as i64], |r| event_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    async fn replay_events_for_swarm(
        &self,
        swarm_id: &str,
        after_seq: EventSeq,
        limit: usize,
    ) -> Result<Vec<SwarmEvent>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT seq, id, swarm_id, task_id, worker_id, kind, payload, ts
             FROM events WHERE swarm_id = ?1 AND seq > ?2 ORDER BY seq ASC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![swarm_id, after_seq, limit as i64], |r| {
            event_from_row(r)
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    async fn next_event_seq(&self) -> Result<EventSeq> {
        let conn = self.get_conn();
        let seq: Option<u64> =
            conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |r| r.get(0))?;
        Ok(seq.unwrap_or(0))
    }

    // --- Shared context (blackboard) --------------------------------------

    async fn append_note(&self, n: &BlackboardNote) -> Result<()> {
        self.get_conn().execute(
            "INSERT OR REPLACE INTO notes
             (id, swarm_id, task_id, run_id, author, body, evidence, confidence, trust,
              revision_of, supersedes, tags, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                n.id,
                n.swarm_id,
                n.task_id,
                n.run_id,
                n.author,
                n.body,
                to_json(&n.evidence)?,
                n.confidence,
                n.trust.as_str(),
                n.revision_of,
                to_json(&n.supersedes)?,
                to_json(&n.tags)?,
                n.created_at,
            ],
        )?;
        Ok(())
    }

    async fn notes(&self, swarm_id: &str, scope: &str) -> Result<Vec<BlackboardNote>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, swarm_id, task_id, run_id, author, body, evidence, confidence, trust,
                    revision_of, supersedes, tags, created_at FROM notes WHERE swarm_id = ?1",
        )?;
        let rows = stmt.query_map(params![swarm_id], |r| note_from_row(r))?;
        let all = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(if scope == "*" {
            all
        } else {
            all.into_iter()
                .filter(|n| n.tags.iter().any(|t| t == scope))
                .collect()
        })
    }

    async fn note_conflicts(&self, swarm_id: &str) -> Result<Vec<(NoteId, Vec<NoteId>)>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare("SELECT id, supersedes FROM notes WHERE swarm_id = ?1")?;
        let rows = stmt.query_map(params![swarm_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, sup) = r?;
            let supersedes: Vec<NoteId> = serde_json::from_str(&sup)?;
            if !supersedes.is_empty() {
                out.push((id, supersedes));
            }
        }
        Ok(out)
    }

    // --- Planning ----------------------------------------------------------

    async fn put_proposal(&self, p: &PlanProposal) -> Result<()> {
        self.get_conn().execute(
            "INSERT OR REPLACE INTO proposals
             (id, swarm_id, owner_id, parent_plan_id, tasks, edges, requested_roles, budget,
              acceptance, status, created_at, validated_at, activated_at, activated_by, reject_reason)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                p.id, p.swarm_id, p.owner_id, p.parent_plan_id, to_json(&p.tasks)?, to_json(&p.edges)?,
                to_json(&p.requested_roles)?, to_json(&p.budget)?, to_json(&p.acceptance)?,
                p.status.as_str(), p.created_at, p.validated_at, p.activated_at, p.activated_by, p.reject_reason,
            ],
        )?;
        Ok(())
    }

    async fn get_proposal(&self, id: &str) -> Result<Option<PlanProposal>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, swarm_id, owner_id, parent_plan_id, tasks, edges, requested_roles, budget,
                    acceptance, status, created_at, validated_at, activated_at, activated_by, reject_reason
             FROM proposals WHERE id = ?1",
        )?;
        Ok(stmt
            .query_row(params![id], |r| proposal_from_row(r))
            .optional()?)
    }

    async fn proposals_for_swarm(&self, swarm_id: &str) -> Result<Vec<PlanProposal>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT id, swarm_id, owner_id, parent_plan_id, tasks, edges, requested_roles, budget,
                    acceptance, status, created_at, validated_at, activated_at, activated_by, reject_reason
             FROM proposals WHERE swarm_id = ?1",
        )?;
        let rows = stmt.query_map(params![swarm_id], |r| proposal_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    async fn all_leases(&self) -> Result<Vec<TaskLease>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries
             FROM leases",
        )?;
        let rows = stmt.query_map([], |r| lease_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    async fn active_leases(&self, swarm_id: &str) -> Result<Vec<TaskLease>> {
        let conn = self.get_conn();
        let mut stmt = conn.prepare(
            "SELECT lease_id, task_id, swarm_id, owner_id, worker_id, fence, generation, state,
                    claimed_at, expires_at, partial_result, reclaim_reason, retries
             FROM leases WHERE swarm_id = ?1",
        )?;
        let rows = stmt.query_map(params![swarm_id], |r| lease_from_row(r))?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }
}

// ---------------------------------------------------------------------------
// Row mappers
// ---------------------------------------------------------------------------

type R<'a> = &'a rusqlite::Row<'a>;

fn credential_from_row(r: R<'_>) -> rusqlite::Result<Credential> {
    Ok(Credential {
        id: r.get(0)?,
        owner_id: r.get(1)?,
        worker_id: r.get(2)?,
        swarm_id: r.get(3)?,
        token_hash: r.get(4)?,
        scopes: serde_json::from_str(&r.get::<_, String>(5)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        issued_at: r.get(6)?,
        expires_at: r.get(7)?,
        rotated_from: r.get(8)?,
        revoked_at: r.get(9)?,
        revoke_reason: r.get(10)?,
    })
}

fn session_from_row(r: R<'_>) -> rusqlite::Result<WorkerSession> {
    Ok(WorkerSession {
        session_id: r.get(0)?,
        worker_id: r.get(1)?,
        owner_id: r.get(2)?,
        swarm_id: r.get(3)?,
        credential_id: r.get(4)?,
        fence: FencingToken(r.get::<_, u64>(5)?),
        status: session_status_from(&r.get::<_, String>(6)?)?,
        registered_at: r.get(7)?,
        last_heartbeat: r.get(8)?,
        label: r.get(9)?,
        reconnect_token: r.get(10)?,
    })
}

fn lease_from_row(r: R<'_>) -> rusqlite::Result<TaskLease> {
    Ok(TaskLease {
        lease_id: r.get(0)?,
        task_id: r.get(1)?,
        swarm_id: r.get(2)?,
        owner_id: r.get(3)?,
        worker_id: r.get(4)?,
        fence: FencingToken(r.get::<_, u64>(5)?),
        generation: r.get(6)?,
        state: lease_state_from(&r.get::<_, String>(7)?)?,
        claimed_at: r.get(8)?,
        expires_at: r.get(9)?,
        partial_result: match r.get::<_, Option<String>>(10)? {
            Some(s) => Some(serde_json::from_str(&s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?),
            None => None,
        },
        reclaim_reason: r.get(11)?,
        retries: r.get(12)?,
    })
}

fn message_from_row(r: R<'_>) -> rusqlite::Result<PeerMessage> {
    Ok(PeerMessage {
        id: r.get(0)?,
        correlation_id: r.get(1)?,
        from_worker: r.get(2)?,
        target: serde_json::from_str(&r.get::<_, String>(3)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        body: serde_json::from_str(&r.get::<_, String>(4)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        ttl_secs: r.get(5)?,
        created_at: r.get(6)?,
        expires_at: r.get(7)?,
        acked: r.get::<_, i64>(8)? != 0,
        acked_at: r.get(9)?,
        payload_size: r.get(10)?,
        signature: r.get(11)?,
    })
}

fn event_from_row(r: R<'_>) -> rusqlite::Result<SwarmEvent> {
    Ok(SwarmEvent {
        seq: r.get(0)?,
        id: r.get(1)?,
        swarm_id: r.get(2)?,
        task_id: r.get(3)?,
        worker_id: r.get(4)?,
        kind: event_kind_from(&r.get::<_, String>(5)?)?,
        payload: serde_json::from_str(&r.get::<_, String>(6)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        ts: r.get(7)?,
    })
}

fn note_from_row(r: R<'_>) -> rusqlite::Result<BlackboardNote> {
    Ok(BlackboardNote {
        id: r.get(0)?,
        swarm_id: r.get(1)?,
        task_id: r.get(2)?,
        run_id: r.get(3)?,
        author: r.get(4)?,
        body: r.get(5)?,
        evidence: serde_json::from_str(&r.get::<_, String>(6)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        confidence: r.get(7)?,
        trust: trust_from(&r.get::<_, String>(8)?)?,
        revision_of: r.get(9)?,
        supersedes: serde_json::from_str(&r.get::<_, String>(10)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        tags: serde_json::from_str(&r.get::<_, String>(11)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        created_at: r.get(12)?,
    })
}

fn proposal_from_row(r: R<'_>) -> rusqlite::Result<PlanProposal> {
    Ok(PlanProposal {
        id: r.get(0)?,
        swarm_id: r.get(1)?,
        owner_id: r.get(2)?,
        parent_plan_id: r.get(3)?,
        tasks: serde_json::from_str(&r.get::<_, String>(4)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        edges: serde_json::from_str(&r.get::<_, String>(5)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        requested_roles: serde_json::from_str(&r.get::<_, String>(6)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        budget: serde_json::from_str(&r.get::<_, String>(7)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        acceptance: serde_json::from_str(&r.get::<_, String>(8)?).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?,
        status: proposal_status_from(&r.get::<_, String>(9)?)?,
        created_at: r.get(10)?,
        validated_at: r.get(11)?,
        activated_at: r.get(12)?,
        activated_by: r.get(13)?,
        reject_reason: r.get(14)?,
    })
}

#[cfg(test)]
mod persisted_enum_tests {
    use crate::storage::SwarmStore;
    use super::{
        event_kind_from, lease_state_from, proposal_status_from, session_status_from, trust_from,
    };

    #[test]
    fn every_known_persisted_enum_value_round_trips() {
        for value in [
            "available",
            "claimed",
            "held",
            "completed",
            "expired",
            "reclaimed",
        ] {
            assert!(lease_state_from(value).is_ok(), "lease state {value}");
        }
        for value in [
            "registered",
            "active",
            "idle",
            "draining",
            "disconnected",
            "revoked",
        ] {
            assert!(session_status_from(value).is_ok(), "session status {value}");
        }
        for value in [
            "credential_issued",
            "credential_rotated",
            "credential_revoked",
            "worker_registered",
            "heartbeat",
            "worker_disconnected",
            "lease_claimed",
            "lease_expired",
            "lease_reclaimed",
            "task_completed",
            "message_sent",
            "message_acked",
            "note_posted",
            "plan_proposed",
            "plan_validated",
            "plan_activated",
            "capacity_changed",
            "dead_letter",
            "recovery_action",
        ] {
            assert!(event_kind_from(value).is_ok(), "event kind {value}");
        }
        for value in ["unverified", "corroborated", "attested", "contested"] {
            assert!(trust_from(value).is_ok(), "trust class {value}");
        }
        for value in [
            "draft",
            "proposed",
            "validated",
            "activated",
            "rejected",
            "superseded",
        ] {
            assert!(
                proposal_status_from(value).is_ok(),
                "proposal status {value}"
            );
        }
    }

    #[test]
    fn unknown_persisted_enum_values_fail_instead_of_becoming_valid_states() {
        assert!(lease_state_from("future_state").is_err());
        assert!(session_status_from("future_status").is_err());
        assert!(event_kind_from("future_event").is_err());
        assert!(trust_from("future_trust").is_err());
        assert!(proposal_status_from("future_proposal").is_err());
    }

    #[tokio::test]
    async fn migration_records_current_revision_after_idempotent_setup() {
        let store = super::SqliteSwarmStore::open(":memory:").unwrap();
        store.migrate().await.unwrap();
        store.migrate().await.unwrap();

        let conn = store.get_conn();
        let version: i64 = conn
            .query_row("SELECT version FROM _schema_version", [], |row| row.get(0))
            .unwrap();
        let event_scope_index: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_event_swarm_seq'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            version as u32,
            crate::storage::migrate::CURRENT_SCHEMA_VERSION
        );
        assert_eq!(event_scope_index, 1);
    }

    #[tokio::test]
    async fn migration_refuses_newer_schema_without_touching_domain_tables() {
        let store = super::SqliteSwarmStore::open(":memory:").unwrap();
        store
            .get_conn()
            .execute_batch(
                "CREATE TABLE _schema_version (version INTEGER NOT NULL); INSERT INTO _schema_version(version) VALUES (999);",
            )
            .unwrap();

        let error = store.migrate().await.unwrap_err().to_string();
        assert!(error.contains("newer than this Phoenix build supports"));
        let conn = store.get_conn();
        let domain_table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='credentials'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(domain_table_count, 0);
    }
}
