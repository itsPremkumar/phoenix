#![cfg(feature = "surrealdb")]

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::Serialize;
use surrealdb::engine::any::Any;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

use crate::error::{Result, SwarmError};
use crate::identity::SWARM_STORAGE_DATABASE;
use crate::storage::surreal_common::SchemaVersionRecord;
use crate::storage::SwarmStore;
use crate::types::*;

pub struct SurrealSwarmStore {
    db: Surreal<Any>,
    table_prefix: &'static str,
}

impl SurrealSwarmStore {
    fn table(&self, name: &str) -> String {
        super::surreal_common::prefixed(self.table_prefix, name)
    }
}

impl std::fmt::Debug for SurrealSwarmStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealSwarmStore").finish()
    }
}

fn surr(e: surrealdb::Error) -> SwarmError {
    SwarmError::Surreal(e.to_string())
}

async fn many<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> Result<Vec<T>> {
    super::surreal_common::many_raw(resp).await.map_err(surr)
}

async fn one<T: DeserializeOwned + SurrealValue>(
    resp: surrealdb::IndexedResults,
) -> Result<Option<T>> {
    super::surreal_common::one_raw(resp).await.map_err(surr)
}

async fn upsert<T: Serialize + Clone + SurrealValue>(
    db: &Surreal<Any>,
    table: &str,
    id: &str,
    data: &T,
) -> Result<()> {
    super::surreal_common::upsert_raw(db, table, id, data)
        .await
        .map_err(surr)
}

impl SurrealSwarmStore {
    pub async fn connect(endpoint: Option<&str>, namespace: &str) -> Result<Self> {
        let endpoint = endpoint.ok_or_else(|| {
            SwarmError::Surreal(
                "no external SurrealDB endpoint configured for swarm storage".into(),
            )
        })?;
        Self::connect_remote(endpoint, namespace).await
    }

    pub async fn connect_remote(endpoint: &str, namespace: &str) -> Result<SurrealSwarmStore> {
        let config = phoenix_surreal_engine::SurrealConfig {
            endpoint: phoenix_surreal_engine::SurrealEndpoint::Remote {
                url: endpoint.to_string(),
            },
            namespace: namespace.to_string(),
            database: SWARM_STORAGE_DATABASE.to_string(),
            username: None,
            password: None,
            tuning: phoenix_surreal_engine::ConnectionTuning::default(),
        };
        let db = phoenix_surreal_engine::SurrealEngine::connect_client(&config)
            .await
            .map_err(|error| SwarmError::Surreal(error.to_string()))?;
        Ok(SurrealSwarmStore {
            db,
            table_prefix: "",
        })
    }
}

impl SurrealSwarmStore {
    pub fn from_shared_database(db: Surreal<Any>) -> Self {
        Self {
            db,
            table_prefix: "phoenix_swarm_",
        }
    }
}

macro_rules! impl_swarm_store_for {
    ($engine:ty) => {
        #[async_trait]
        impl SwarmStore for SurrealSwarmStore {
            async fn migrate(&self) -> Result<()> {
                // The durable schema is owned by the central migration ledger
                // (`phoenix-storage-schema` 0115); only the downgrade guard is
                // kept here.
                let schema_version = self.table("schema_version");
                let response = self
                    .db
                    .query(format!("SELECT * FROM {schema_version}:current;"))
                    .await
                    .map_err(surr)?;
                let mut response = response.check().map_err(surr)?;
                let versions: Vec<SchemaVersionRecord> = response.take(0).map_err(surr)?;
                if let Some(version) = versions.first().map(|record| record.version) {
                    if version > crate::storage::migrate::CURRENT_SCHEMA_VERSION {
                        return Err(SwarmError::Storage(format!(
                            "database Swarm schema revision {version} is newer than this Phoenix build supports ({})",
                            crate::storage::migrate::CURRENT_SCHEMA_VERSION
                        )));
                    }
                }
                Ok(())
            }

            async fn put_credential(&self, c: &Credential) -> Result<()> {
                upsert(&self.db, &self.table("credential"), &c.id, c).await
            }

            async fn get_credential(&self, id: &str) -> Result<Option<Credential>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::record($table, $id)")
                    .bind(("table", self.table("credential")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<Credential>(resp).await
            }

            async fn revoke_credential(&self, id: &str, at: &str, reason: &str) -> Result<()> {
                let resp = self
                    .db
                    .query(
                        "UPDATE type::record($table, $id) SET revoked_at = $at, revoke_reason = $r RETURN AFTER",
                    )
                    .bind(("table", self.table("credential")))
                    .bind(("id", id))
                    .bind(("at", at))
                    .bind(("r", reason))
                    .await
                    .map_err(surr)?;
                let mut resp = resp.check().map_err(surr)?;
                let updated: Vec<Credential> = resp.take(0).map_err(surr)?;
                if updated.is_empty() {
                    return Err(SwarmError::NotFound(id.into()));
                }
                Ok(())
            }

            async fn put_session(&self, s: &WorkerSession) -> Result<()> {
                upsert(&self.db, &self.table("session"), &s.session_id, s).await
            }

            async fn get_session(&self, id: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::record($table, $id)")
                    .bind(("table", self.table("session")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<WorkerSession>(resp).await
            }

            async fn session_by_worker(&self, swarm_id: &str, worker_id: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s AND worker_id = $w LIMIT 1", self.table("session")))
                    .bind(("s", swarm_id))
                    .bind(("w", worker_id))
                    .await
                    .map_err(surr)?;
                one::<WorkerSession>(resp).await
            }

            async fn active_sessions(&self, swarm_id: &str) -> Result<Vec<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("session")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                let all: Vec<WorkerSession> = many::<WorkerSession>(resp).await?;
                Ok(all.into_iter().filter(|s| s.status.accepts_work()).collect())
            }

            async fn session_by_reconnect_token(&self, token: &str) -> Result<Option<WorkerSession>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE reconnect_token = $t LIMIT 1", self.table("session")))
                    .bind(("t", token))
                    .await
                    .map_err(surr)?;
                one::<WorkerSession>(resp).await
            }

            async fn put_lease(&self, l: &TaskLease) -> Result<()> {
                upsert(&self.db, &self.table("task_lease"), &l.lease_id, l).await
            }

            async fn get_lease(&self, id: &str) -> Result<Option<TaskLease>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::record($table, $id)")
                    .bind(("table", self.table("task_lease")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<TaskLease>(resp).await
            }

            async fn lease_for_task(&self, task_id: &str) -> Result<Option<TaskLease>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE task_id = $t LIMIT 1", self.table("task_lease")))
                    .bind(("t", task_id))
                    .await
                    .map_err(surr)?;
                one::<TaskLease>(resp).await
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
                let expires_at = crate::types::add_secs_rfc3339(now, ttl_secs);
                let resp = self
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
                let mut resp = resp.check().map_err(surr)?;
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
                let resp = self
                    .db
                    .query(
                        "UPDATE type::record($table, $id) SET state = 'completed',
                         partial_result = $p, reclaim_reason = $r RETURN AFTER",
                    )
                    .bind(("table", self.table("task_lease")))
                    .bind(("id", lease_id))
                    .bind(("p", partial))
                    .bind(("r", reason))
                    .await
                    .map_err(surr)?;
                let mut resp = resp.check().map_err(surr)?;
                let updated: Vec<TaskLease> = resp.take(0).map_err(surr)?;
                if updated.is_empty() {
                    return Err(SwarmError::NotFound(lease_id.into()));
                }
                Ok(())
            }

            async fn reclaim_lease(&self, lease_id: &str, reason: &str, now: &str) -> Result<TaskLease> {
                let expires_at = crate::types::add_secs_rfc3339(now, 0);
                let resp = self
                    .db
                    .query(
                        "UPDATE type::record($table, $id)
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
                let mut resp = resp.check().map_err(surr)?;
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
                many::<TaskLease>(resp).await
            }

            async fn all_leases(&self) -> Result<Vec<TaskLease>> {
                let resp = self.db.query(format!("SELECT * FROM {}", self.table("task_lease"))).await.map_err(surr)?;
                many::<TaskLease>(resp).await
            }

            async fn active_leases(&self, swarm_id: &str) -> Result<Vec<TaskLease>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("task_lease")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                many::<TaskLease>(resp).await
            }

            async fn append_message(&self, m: &PeerMessage) -> Result<()> {
                upsert(&self.db, &self.table("message"), &m.id, m).await
            }

            async fn ack_message(&self, id: &str, at: &str) -> Result<()> {
                let resp = self
                    .db
                    .query(
                        "UPDATE type::record($table, $id) SET acked = true, acked_at = $at RETURN AFTER",
                    )
                    .bind(("table", self.table("message")))
                    .bind(("id", id))
                    .bind(("at", at))
                    .await
                    .map_err(surr)?;
                let mut resp = resp.check().map_err(surr)?;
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
                many::<PeerMessage>(resp).await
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
                many::<PeerMessage>(resp).await
            }

            async fn append_event(&self, e: &SwarmEvent) -> Result<EventSeq> {
                let resp = self
                    .db
                    .query(
                        format!("BEGIN TRANSACTION;
                         LET $m = SELECT VALUE seq FROM {event} ORDER BY seq DESC LIMIT 1;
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
                let mut resp = resp.check().map_err(surr)?;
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
                many::<SwarmEvent>(resp).await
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
                many::<SwarmEvent>(resp).await
            }

            async fn next_event_seq(&self) -> Result<EventSeq> {
                let resp = self
                    .db
                    .query(format!("SELECT VALUE seq FROM {} ORDER BY seq DESC LIMIT 1", self.table("swarm_event")))
                    .await
                    .map_err(surr)?;
                let v: Vec<u64> = many::<u64>(resp).await?;
                Ok(v.into_iter().next().unwrap_or(0))
            }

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
                let all: Vec<BlackboardNote> = many::<BlackboardNote>(resp).await?;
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
                let all: Vec<BlackboardNote> = many::<BlackboardNote>(resp).await?;
                Ok(all
                    .into_iter()
                    .filter(|n| !n.supersedes.is_empty())
                    .map(|n| (n.id, n.supersedes))
                    .collect())
            }

            async fn put_proposal(&self, p: &PlanProposal) -> Result<()> {
                upsert(&self.db, &self.table("proposal"), &p.id, p).await
            }

            async fn get_proposal(&self, id: &str) -> Result<Option<PlanProposal>> {
                let resp = self
                    .db
                    .query("SELECT * FROM type::record($table, $id)")
                    .bind(("table", self.table("proposal")))
                    .bind(("id", id))
                    .await
                    .map_err(surr)?;
                one::<PlanProposal>(resp).await
            }

            async fn proposals_for_swarm(&self, swarm_id: &str) -> Result<Vec<PlanProposal>> {
                let resp = self
                    .db
                    .query(format!("SELECT * FROM {} WHERE swarm_id = $s", self.table("proposal")))
                    .bind(("s", swarm_id))
                    .await
                    .map_err(surr)?;
                many::<PlanProposal>(resp).await
            }
        }
    };
}

impl_swarm_store_for!(Any);

#[cfg(test)]
mod tests {
    use super::*;

    const SWARM_TABLES: [&str; 8] = [
        "phoenix_swarm_credential",
        "phoenix_swarm_session",
        "phoenix_swarm_task_lease",
        "phoenix_swarm_message",
        "phoenix_swarm_swarm_event",
        "phoenix_swarm_note",
        "phoenix_swarm_proposal",
        "phoenix_swarm_schema_version",
    ];

    async fn info(
        engine: &phoenix_surreal_engine::SurrealEngine,
        statement: &str,
    ) -> Option<String> {
        let mut response = engine
            .db()
            .query(statement)
            .await
            .expect("the info query runs")
            .check()
            .expect("the info query succeeds");
        response.take(0).expect("the info query returns a value")
    }

    async fn table_definition(
        engine: &phoenix_surreal_engine::SurrealEngine,
        table: &str,
    ) -> String {
        info(engine, &format!("RETURN (INFO FOR DB).tables.{table};"))
            .await
            .unwrap_or_default()
    }

    async fn schema_snapshot(engine: &phoenix_surreal_engine::SurrealEngine) -> Vec<String> {
        let mut snapshot = Vec::new();
        for table in SWARM_TABLES {
            snapshot.push(table_definition(engine, table).await);
        }
        snapshot
    }

    #[tokio::test]
    async fn swarm_tables_come_from_the_central_migration_set() {
        let engine = phoenix_surreal_engine::SurrealEngine::open_isolated()
            .await
            .expect("the isolated engine opens");
        let store = SurrealSwarmStore::from_shared_database(engine.db().clone());

        for table in SWARM_TABLES {
            let definition = table_definition(&engine, table).await;
            assert!(
                definition.contains("PERMISSIONS NONE"),
                "{table} is not defined with PERMISSIONS NONE: {definition}"
            );
        }

        let before = schema_snapshot(&engine).await;
        store
            .migrate()
            .await
            .expect("the schema version check against the primary database passes");
        assert_eq!(
            schema_snapshot(&engine).await,
            before,
            "migrate() must not install schema: the central migration ledger owns it"
        );

        engine
            .db()
            .query(
                "REMOVE INDEX IF EXISTS phoenix_swarm_event_seq ON TABLE phoenix_swarm_swarm_event;",
            )
            .await
            .expect("the index removal runs")
            .check()
            .expect("the index removal succeeds");
        store
            .migrate()
            .await
            .expect("the schema version check against the primary database passes");
        let index = info(
            &engine,
            "RETURN (INFO FOR TABLE phoenix_swarm_swarm_event).indexes.phoenix_swarm_event_seq;",
        )
        .await;
        assert!(
            index.is_none(),
            "migrate() recreated an index the central migration ledger owns: {index:?}"
        );
    }

    /// The plugin used to create these tables itself with FULL permissions
    /// (the implicit/default posture of older servers), so 0115 must use
    /// `DEFINE TABLE OVERWRITE` to replace it on an already-deployed database.
    /// The pre-state is created explicitly with `PERMISSIONS FULL` because
    /// 4.1's own default for an explicit DEFINE is NONE, then the real central
    /// migration set runs on the same database.
    #[tokio::test]
    async fn the_central_migration_overwrites_legacy_swarm_tables_to_permissions_none() {
        let config = phoenix_surreal_engine::SurrealConfig::isolated_for_tests()
            .expect("the isolated test configuration resolves");
        let legacy = phoenix_surreal_engine::SurrealEngine::open_for_verification(&config)
            .await
            .expect("the un-migrated database opens");
        legacy
            .db()
            .query(
                "DEFINE TABLE OVERWRITE phoenix_swarm_credential SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_session SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_task_lease SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_message SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_swarm_event SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_note SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_proposal SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_swarm_schema_version SCHEMALESS PERMISSIONS FULL;",
            )
            .await
            .expect("the legacy tables are created")
            .check()
            .expect("the legacy tables are created");
        for table in SWARM_TABLES {
            let definition = table_definition(&legacy, table).await;
            assert!(
                definition.contains("PERMISSIONS FULL"),
                "the simulation must start with the legacy posture: {definition}"
            );
        }

        let upgraded = phoenix_surreal_engine::SurrealEngine::open(&config)
            .await
            .expect("the central migration set applies");
        for table in SWARM_TABLES {
            let definition = table_definition(&upgraded, table).await;
            assert!(
                definition.contains("PERMISSIONS NONE"),
                "{table} kept the legacy permissions: {definition}"
            );
        }
    }
}
