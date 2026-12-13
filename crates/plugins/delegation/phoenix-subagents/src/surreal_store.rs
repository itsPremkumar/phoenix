use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use surrealdb::engine::any::Any;
use surrealdb::types::Datetime;
use surrealdb::Surreal;

use crate::error::{SubagentError, SubagentResult};
use crate::events::{EventSink, JournalEntry, SubagentEvent};
use crate::state::SubagentState;
use crate::store::{StoredResult, SubagentRunRecord, SubagentRunStore};
use phoenix_surreal_engine::config::{DEFAULT_DATABASE, DEFAULT_NAMESPACE};

const TABLE: &str = "phoenix_subagent_run";
const EVENT_TABLE: &str = "phoenix_subagent_event";

pub struct SurrealSubagentStore {
    db: Surreal<Any>,
    scope: Option<String>,
}

impl SurrealSubagentStore {
    pub async fn connect(endpoint: &str) -> SubagentResult<Self> {
        let config = phoenix_surreal_engine::SurrealConfig {
            endpoint: phoenix_surreal_engine::SurrealEndpoint::Remote {
                url: endpoint.to_string(),
            },
            namespace: DEFAULT_NAMESPACE.to_string(),
            database: DEFAULT_DATABASE.to_string(),
            username: None,
            password: None,
            tuning: phoenix_surreal_engine::ConnectionTuning::default(),
        };
        let db = phoenix_surreal_engine::SurrealEngine::connect_client(&config)
            .await
            .map_err(surreal_failure)?;
        Ok(Self { db, scope: None })
    }

    pub fn wrap(db: Surreal<Any>) -> Self {
        Self { db, scope: None }
    }

    pub fn from_primary_database(db: Surreal<Any>) -> Self {
        Self::wrap(db)
    }

    /// The durable subagent schema is owned by the central migration ledger
    /// (`phoenix-storage-schema` 0114) and applied when the primary database
    /// opens, so there is no plugin-local DDL left to install here.
    pub async fn migrate(&self) -> SubagentResult<()> {
        Ok(())
    }

    pub fn event_sink(&self) -> Arc<SurrealSubagentEventSink> {
        Arc::new(SurrealSubagentEventSink {
            db: self.db.clone(),
            scope: self.scope.clone(),
        })
    }

    async fn query_rows(
        &self,
        sql: String,
        binds: Vec<(&str, serde_json::Value)>,
    ) -> SubagentResult<Vec<serde_json::Value>> {
        let mut sql = sql;
        let mut binds = binds;
        if sql.contains("$scope_filter") {
            let scope_filter = match self.scope.as_deref() {
                Some(_) => " AND owner = $scope_owner",
                None => "",
            };
            sql = sql.replace("$scope_filter", scope_filter);
            if let Some(owner) = self.scope.as_deref() {
                binds.push(("scope_owner", owner.into()));
            }
        }
        let mut query = self.db.query(sql);
        for (key, value) in binds {
            query = query.bind((key, value));
        }
        let mut response = query.await.map_err(surreal_failure)?;
        response.take(0).map_err(surreal_failure)
    }

    async fn execute(
        &self,
        sql: &str,
        binds: Vec<(&str, serde_json::Value)>,
    ) -> SubagentResult<()> {
        let mut query = self.db.query(sql);
        for (key, value) in binds {
            query = query.bind((key, value));
        }
        query
            .await
            .map_err(surreal_failure)?
            .check()
            .map_err(surreal_failure)?;
        Ok(())
    }

    fn decode(&self, mut row: serde_json::Value) -> SubagentResult<Option<SubagentRunRecord>> {
        if let Some(object) = row.as_object_mut() {
            object.remove("id");
        }
        let record: SubagentRunRecord = serde_json::from_value(row).map_err(|error| {
            SubagentError::Store(format!("a stored run is unreadable: {error}"))
        })?;
        let visible = self
            .scope
            .as_deref()
            .map(|owner| record.owner == owner)
            .unwrap_or(true);
        Ok(visible.then_some(record))
    }

    fn decode_all(&self, rows: Vec<serde_json::Value>) -> SubagentResult<Vec<SubagentRunRecord>> {
        rows.into_iter()
            .filter_map(|row| self.decode(row).transpose())
            .collect()
    }

    async fn fetch(&self, run_id: &str) -> SubagentResult<Option<SubagentRunRecord>> {
        let rows = self
            .query_rows(
                "SELECT * FROM type::record($table, $id) LIMIT 1;".to_string(),
                vec![("table", TABLE.into()), ("id", run_id.into())],
            )
            .await?;
        match rows.into_iter().next() {
            Some(row) => self.decode(row),
            None => Ok(None),
        }
    }

    async fn mutate_one(
        &self,
        run_id: &str,
        sql: String,
        binds: Vec<(&str, serde_json::Value)>,
    ) -> SubagentResult<SubagentRunRecord> {
        let rows = self.query_rows(sql, binds).await?;
        match rows.into_iter().next() {
            Some(row) => self.decode(row)?.ok_or_else(|| {
                SubagentError::Store(format!("run {run_id} is outside this store's scope"))
            }),
            None => Err(SubagentError::InvalidState(
                run_id.to_string(),
                "the record changed, disappeared, or is outside this store's scope".into(),
            )),
        }
    }
}

#[derive(Clone)]
pub struct SurrealSubagentEventSink {
    db: Surreal<Any>,
    scope: Option<String>,
}

impl SurrealSubagentEventSink {
    pub fn from_primary_database(db: Surreal<Any>) -> Self {
        Self { db, scope: None }
    }

    pub fn scoped_to(&self, owner: &str) -> Self {
        Self {
            db: self.db.clone(),
            scope: Some(owner.to_string()),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> SubagentError {
        SubagentError::Store(format!("subagent event journal: {error}"))
    }

    fn owner_clause(&self) -> &'static str {
        if self.scope.is_some() {
            " AND owner = $scope_owner"
        } else {
            ""
        }
    }
}

#[async_trait]
impl EventSink for SurrealSubagentEventSink {
    async fn append(&self, event: SubagentEvent) -> SubagentResult<u64> {
        let run_id = event.run_id().to_string();
        let event_id = crate::RunId::new().to_string();
        let owner_clause = self.owner_clause();
        let sql = format!(
            "BEGIN TRANSACTION;
             LET $run = SELECT * FROM type::record($run_table, $run_id)
               WHERE true{owner_clause};
             IF array::len($run) = 0 {{ THROW 'subagent run is missing or outside the event journal scope'; }};
             LET $cursor = UPSERT type::record($cursor_table, $run_id)
               SET run = type::record($run_table, $run_id),
                   owner = $run[0].owner,
                   seq = (seq ?? 0) + 1
               RETURN AFTER;
             CREATE type::record($event_table, $event_id) CONTENT {{
               run: type::record($run_table, $run_id),
               owner: $run[0].owner,
               seq: $cursor[0].seq,
               event: $event,
               recorded_at: $recorded_at
             }};
             COMMIT TRANSACTION;"
        );
        let payload =
            serde_json::to_value(event).map_err(|error| Self::storage_error(error.to_string()))?;
        let mut query = self.db.query(sql);
        query = query
            .bind(("run_table", TABLE.to_string()))
            .bind(("cursor_table", "phoenix_subagent_event_cursor".to_string()))
            .bind(("event_table", EVENT_TABLE.to_string()))
            .bind(("run_id", run_id.clone()))
            .bind(("event_id", event_id.clone()))
            .bind(("event", payload))
            .bind(("recorded_at", Datetime::from(chrono::Utc::now())));
        if let Some(owner) = &self.scope {
            query = query.bind(("scope_owner", owner.clone()));
        }
        query
            .await
            .map_err(Self::storage_error)?
            .check()
            .map_err(Self::storage_error)?;

        let mut query = self
            .db
            .query("SELECT seq FROM type::record($event_table, $event_id) LIMIT 1;");
        query = query
            .bind(("event_table", EVENT_TABLE.to_string()))
            .bind(("event_id", event_id));
        let mut response = query.await.map_err(Self::storage_error)?;
        let rows: Vec<serde_json::Value> = response.take(0).map_err(Self::storage_error)?;
        rows.first()
            .and_then(|row| row.get("seq").and_then(serde_json::Value::as_u64))
            .ok_or_else(|| {
                Self::storage_error(format!(
                    "event for run {run_id} was not readable after commit"
                ))
            })
    }

    async fn list(&self, run_id: &str) -> SubagentResult<Vec<JournalEntry>> {
        self.list_after(run_id, 0).await
    }

    async fn list_after(&self, run_id: &str, after_seq: u64) -> SubagentResult<Vec<JournalEntry>> {
        let owner_clause = self.owner_clause();
        let sql = format!(
            "SELECT seq, event, recorded_at FROM {EVENT_TABLE}
             WHERE run = type::record($run_table, $run_id){owner_clause} AND seq > $after
             ORDER BY seq ASC;"
        );
        let mut query = self.db.query(sql);
        let after = i64::try_from(after_seq)
            .map_err(|_| Self::storage_error("journal cursor exceeds SurrealDB number range"))?;
        query = query
            .bind(("run_table", TABLE.to_string()))
            .bind(("run_id", run_id.to_string()))
            .bind(("after", after));
        if let Some(owner) = &self.scope {
            query = query.bind(("scope_owner", owner.clone()));
        }
        let mut response = query.await.map_err(Self::storage_error)?;
        let rows: Vec<serde_json::Value> = response.take(0).map_err(Self::storage_error)?;
        rows.into_iter()
            .map(|row| {
                serde_json::from_value(row).map_err(|error| Self::storage_error(error.to_string()))
            })
            .collect()
    }
}

fn surreal_failure(error: impl std::fmt::Display) -> SubagentError {
    SubagentError::Store(error.to_string())
}

#[async_trait]
impl SubagentRunStore for SurrealSubagentStore {
    async fn create(&self, record: SubagentRunRecord) -> SubagentResult<()> {
        if let Some(owner) = self.scope.as_deref() {
            if owner != record.owner.as_str() {
                return Err(SubagentError::Store(format!(
                    "owner '{}' does not match this store's scope",
                    record.owner
                )));
            }
        }
        let run_id = record.run_id.clone();
        let payload = serde_json::to_value(&record)
            .map_err(|error| SubagentError::Store(error.to_string()))?;
        self.execute(
            "CREATE type::record($table, $id) CONTENT $record;",
            vec![
                ("table", TABLE.into()),
                ("id", run_id.into()),
                ("record", payload),
            ],
        )
        .await
    }

    async fn transition(
        &self,
        run_id: &str,
        next: SubagentState,
        error: Option<&str>,
    ) -> SubagentResult<SubagentRunRecord> {
        let record = self
            .fetch(run_id)
            .await?
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        let next = record.state.transition(next)?;
        self.mutate_one(
            run_id,
            "UPDATE type::record($table, $id) MERGE $patch WHERE state = $expected$scope_filter RETURN AFTER;".into(),
            vec![
                ("table", TABLE.into()),
                ("id", run_id.into()),
                ("expected", record.state.as_str().into()),
                ("patch", serde_json::json!({"state": next, "error": error, "updated_at": chrono::Utc::now()})),
            ],
        )
        .await
    }

    async fn complete(
        &self,
        run_id: &str,
        result: StoredResult,
        verdict: Option<crate::verifier::Verdict>,
    ) -> SubagentResult<SubagentRunRecord> {
        let record = self
            .fetch(run_id)
            .await?
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        let next = record.state.transition(SubagentState::Completed)?;
        self.mutate_one(
            run_id,
            "UPDATE type::record($table, $id) MERGE $patch WHERE state = $expected$scope_filter RETURN AFTER;".into(),
            vec![
                ("table", TABLE.into()),
                ("id", run_id.into()),
                ("expected", record.state.as_str().into()),
                ("patch", serde_json::json!({"state": next, "error": Option::<String>::None, "result": result, "verdict": verdict, "updated_at": chrono::Utc::now()})),
            ],
        )
        .await
    }

    async fn get(&self, run_id: &str) -> SubagentResult<Option<SubagentRunRecord>> {
        self.fetch(run_id).await
    }

    async fn list_children(
        &self,
        parent_run_id: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        let rows = self
            .query_rows(
                format!(
                    "SELECT * FROM {TABLE} WHERE parent_run_id = $parent$scope_filter \
                     ORDER BY created_at DESC LIMIT $limit;"
                ),
                vec![
                    ("parent", parent_run_id.into()),
                    ("limit", (limit as i64).into()),
                ],
            )
            .await?;
        self.decode_all(rows)
    }

    async fn list_live(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
        let rows = self
            .query_rows(
                format!(
                    "SELECT * FROM {TABLE} WHERE state INSIDE $states$scope_filter \
                     ORDER BY updated_at DESC LIMIT $limit;"
                ),
                vec![
                    ("states", states_value(live_states())),
                    ("limit", (limit as i64).into()),
                ],
            )
            .await?;
        self.decode_all(rows)
    }

    async fn list_resumable(&self, limit: usize) -> SubagentResult<Vec<SubagentRunRecord>> {
        let rows = self
            .query_rows(
                format!(
                    "SELECT * FROM {TABLE} WHERE state INSIDE $states$scope_filter \
                     ORDER BY updated_at DESC LIMIT $limit;"
                ),
                vec![
                    ("states", states_value(resumable_states())),
                    ("limit", (limit as i64).into()),
                ],
            )
            .await?;
        self.decode_all(rows)
    }

    async fn list_by_owner(
        &self,
        owner: &str,
        limit: usize,
    ) -> SubagentResult<Vec<SubagentRunRecord>> {
        let rows = self
            .query_rows(
                format!(
                    "SELECT * FROM {TABLE} WHERE owner = $owner$scope_filter \
                     ORDER BY created_at DESC LIMIT $limit;"
                ),
                vec![("owner", owner.into()), ("limit", (limit as i64).into())],
            )
            .await?;
        self.decode_all(rows)
    }

    async fn count_live(&self) -> SubagentResult<usize> {
        let rows = self
            .query_rows(
                format!(
                    "SELECT count() AS count FROM {TABLE} \
                     WHERE state INSIDE $states$scope_filter GROUP ALL;"
                ),
                vec![("states", states_value(live_states()))],
            )
            .await?;
        Ok(rows
            .first()
            .and_then(|row| row.get("count").and_then(serde_json::Value::as_u64))
            .unwrap_or(0) as usize)
    }

    async fn record_resume(&self, run_id: &str) -> SubagentResult<SubagentRunRecord> {
        self.fetch(run_id)
            .await?
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        self.mutate_one(
            run_id,
            "UPDATE type::record($table, $id) SET attempts = attempts + 1, updated_at = $updated WHERE true$scope_filter RETURN AFTER;".into(),
            vec![("table", TABLE.into()), ("id", run_id.into()), ("updated", serde_json::to_value(chrono::Utc::now()).unwrap_or_default())],
        )
        .await
    }

    async fn merge_metadata(
        &self,
        run_id: &str,
        metadata: BTreeMap<String, serde_json::Value>,
    ) -> SubagentResult<SubagentRunRecord> {
        self.fetch(run_id)
            .await?
            .ok_or_else(|| SubagentError::Store(format!("run {run_id} was not found")))?;
        self.mutate_one(
            run_id,
            "UPDATE type::record($table, $id) SET metadata = object::extend(metadata, $metadata), updated_at = $updated WHERE true$scope_filter RETURN AFTER;".into(),
            vec![
                ("table", TABLE.into()),
                ("id", run_id.into()),
                ("metadata", serde_json::to_value(metadata).map_err(|e| SubagentError::Store(e.to_string()))?),
                ("updated", serde_json::to_value(chrono::Utc::now()).unwrap_or_default()),
            ],
        )
        .await
    }

    fn scoped_to(&self, owner: &str) -> Arc<dyn SubagentRunStore> {
        Arc::new(SurrealSubagentStore {
            db: self.db.clone(),
            scope: Some(owner.to_string()),
        })
    }
}

fn live_states() -> Vec<&'static str> {
    [
        SubagentState::Created,
        SubagentState::Routed,
        SubagentState::Authorized,
        SubagentState::Ready,
        SubagentState::Running,
        SubagentState::Verifying,
        SubagentState::Resumed,
    ]
    .iter()
    .map(|state| state.as_str())
    .collect()
}

fn resumable_states() -> Vec<&'static str> {
    [
        SubagentState::Completed,
        SubagentState::Failed,
        SubagentState::Cancelled,
        SubagentState::Paused,
    ]
    .iter()
    .map(|state| state.as_str())
    .collect()
}

fn states_value(states: Vec<&'static str>) -> serde_json::Value {
    serde_json::to_value(states).unwrap_or_default()
}

#[cfg(all(test, feature = "surreal"))]
mod tests {
    use super::*;
    use crate::budget::Budget;
    use crate::lineage::Lineage;

    const CURSOR_TABLE: &str = "phoenix_subagent_event_cursor";

    async fn store() -> SurrealSubagentStore {
        let engine = phoenix_surreal_engine::SurrealEngine::open_isolated()
            .await
            .expect("the isolated engine opens");
        let store = SurrealSubagentStore::from_primary_database(engine.db().clone());
        store
            .migrate()
            .await
            .expect("the schema check against the primary database passes");
        store
    }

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
        for table in [TABLE, EVENT_TABLE, CURSOR_TABLE] {
            snapshot.push(table_definition(engine, table).await);
        }
        snapshot
    }

    #[tokio::test]
    async fn subagent_tables_come_from_the_central_migration_set() {
        let engine = phoenix_surreal_engine::SurrealEngine::open_isolated()
            .await
            .expect("the isolated engine opens");
        let store = SurrealSubagentStore::from_primary_database(engine.db().clone());

        for table in [TABLE, EVENT_TABLE, CURSOR_TABLE] {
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
            .expect("the schema check against the primary database passes");
        assert_eq!(
            schema_snapshot(&engine).await,
            before,
            "migrate() must not install schema: the central migration ledger owns it"
        );

        engine
            .db()
            .query(format!(
                "REMOVE INDEX IF EXISTS phoenix_subagent_run_owner ON TABLE {TABLE};"
            ))
            .await
            .expect("the index removal runs")
            .check()
            .expect("the index removal succeeds");
        store
            .migrate()
            .await
            .expect("the schema check against the primary database passes");
        let index = info(
            &engine,
            &format!("RETURN (INFO FOR TABLE {TABLE}).indexes.phoenix_subagent_run_owner;"),
        )
        .await;
        assert!(
            index.is_none(),
            "migrate() recreated an index the central migration ledger owns: {index:?}"
        );
    }

    /// The plugin used to create these tables itself, so a deployed database can
    /// already hold them with FULL permissions (the implicit/default posture of
    /// older servers). 0114 uses `DEFINE TABLE OVERWRITE` to replace that
    /// posture; a from-scratch store cannot prove it. The pre-state is created
    /// explicitly with `PERMISSIONS FULL` because 4.1's own default for an
    /// explicit DEFINE is NONE, then the real central migration set runs on the
    /// same database.
    #[tokio::test]
    async fn the_central_migration_overwrites_legacy_subagent_tables_to_permissions_none() {
        let config = phoenix_surreal_engine::SurrealConfig::isolated_for_tests()
            .expect("the isolated test configuration resolves");
        let legacy = phoenix_surreal_engine::SurrealEngine::open_for_verification(&config)
            .await
            .expect("the un-migrated database opens");
        legacy
            .db()
            .query(
                "DEFINE TABLE OVERWRITE phoenix_subagent_run SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_subagent_event SCHEMALESS PERMISSIONS FULL;
                 DEFINE TABLE OVERWRITE phoenix_subagent_event_cursor SCHEMALESS PERMISSIONS FULL;",
            )
            .await
            .expect("the legacy tables are created")
            .check()
            .expect("the legacy tables are created");
        for table in [TABLE, EVENT_TABLE, CURSOR_TABLE] {
            let definition = table_definition(&legacy, table).await;
            assert!(
                definition.contains("PERMISSIONS FULL"),
                "the simulation must start with the legacy posture: {definition}"
            );
        }

        let upgraded = phoenix_surreal_engine::SurrealEngine::open(&config)
            .await
            .expect("the central migration set applies");
        for table in [TABLE, EVENT_TABLE, CURSOR_TABLE] {
            let definition = table_definition(&upgraded, table).await;
            assert!(
                definition.contains("PERMISSIONS NONE"),
                "{table} kept the legacy permissions: {definition}"
            );
        }
    }

    fn sample(run_id: &str, owner: &str) -> SubagentRunRecord {
        SubagentRunRecord::new(
            &phoenix_core::RunId::new(),
            Lineage::root(&phoenix_core::RunId::new()),
            owner,
            "surreal round trip",
            "delegate",
            Budget::default(),
        )
        .with_id(run_id)
    }

    #[tokio::test]
    async fn records_round_trip_through_the_engine() {
        let store = store().await;
        let record = sample("sr-1", "owner-a");
        store.create(record).await.unwrap();

        let read = store.get("sr-1").await.unwrap().unwrap();
        assert_eq!(read.goal, "surreal round trip");
        assert_eq!(read.state, SubagentState::Created);

        for state in [
            SubagentState::Routed,
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
        ] {
            store.transition("sr-1", state, None).await.unwrap();
        }

        let completed = store
            .complete(
                "sr-1",
                StoredResult {
                    answer: "done".into(),
                    structured: None,
                    route_report: None,
                    worktree: None,
                    group: None,
                    usage: Default::default(),
                    truncated: false,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(completed.state, SubagentState::Completed);
        assert!(store
            .list_resumable(10)
            .await
            .unwrap()
            .iter()
            .any(|record| record.run_id == "sr-1"));
    }

    #[tokio::test]
    async fn owner_queries_and_scoping_work() {
        let store = store().await;
        store.create(sample("sr-a", "owner-a")).await.unwrap();
        store.create(sample("sr-b", "owner-b")).await.unwrap();

        assert_eq!(store.list_by_owner("owner-a", 10).await.unwrap().len(), 1);
        let scoped = store.scoped_to("owner-a");
        assert!(scoped.get("sr-a").await.unwrap().is_some());
        assert!(scoped.get("sr-b").await.unwrap().is_none());
        assert_eq!(scoped.count_live().await.unwrap(), 1);
        assert_eq!(scoped.list_live(1).await.unwrap().len(), 1);
        assert_eq!(scoped.list_by_owner("owner-b", 10).await.unwrap().len(), 0);
        assert!(scoped.create(sample("sr-c", "owner-b")).await.is_err());
    }

    #[tokio::test]
    async fn concurrent_state_changes_use_compare_and_set() {
        let store = store().await;
        store.create(sample("sr-cas", "owner-a")).await.unwrap();
        let (routed, cancelled) = tokio::join!(
            store.transition("sr-cas", SubagentState::Routed, None),
            store.transition("sr-cas", SubagentState::Cancelled, None),
        );
        assert_ne!(routed.is_ok(), cancelled.is_ok());
        let final_record = store.get("sr-cas").await.unwrap().unwrap();
        assert!(matches!(
            final_record.state,
            SubagentState::Routed | SubagentState::Cancelled
        ));
    }

    #[tokio::test]
    async fn completion_persists_result_with_terminal_state_in_one_mutation() {
        let store = store().await;
        store
            .create(sample("sr-complete", "owner-a"))
            .await
            .unwrap();
        for state in [
            SubagentState::Routed,
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
        ] {
            store.transition("sr-complete", state, None).await.unwrap();
        }
        let completed = store
            .complete(
                "sr-complete",
                StoredResult {
                    answer: "done".into(),
                    ..Default::default()
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(completed.state, SubagentState::Completed);
        assert_eq!(completed.result.unwrap().answer, "done");
    }

    #[tokio::test]
    async fn concurrent_metadata_merges_preserve_distinct_keys_and_attempts() {
        let store = store().await;
        store.create(sample("sr-merge", "owner-a")).await.unwrap();
        let (left, right) = tokio::join!(
            store.merge_metadata(
                "sr-merge",
                BTreeMap::from([("left".into(), serde_json::json!(1))])
            ),
            store.merge_metadata(
                "sr-merge",
                BTreeMap::from([("right".into(), serde_json::json!(2))])
            ),
        );
        left.unwrap();
        right.unwrap();
        let (first, second) = tokio::join!(
            store.record_resume("sr-merge"),
            store.record_resume("sr-merge")
        );
        first.unwrap();
        second.unwrap();
        let final_record = store.get("sr-merge").await.unwrap().unwrap();
        assert_eq!(final_record.metadata["left"], serde_json::json!(1));
        assert_eq!(final_record.metadata["right"], serde_json::json!(2));
        assert_eq!(final_record.attempts, 3);
    }

    #[tokio::test]
    async fn durable_events_are_sequenced_atomically_and_replay_in_order() {
        let store = store().await;
        store.create(sample("sr-events", "owner-a")).await.unwrap();
        let sink = store.event_sink();
        let (first, second) = tokio::join!(
            sink.append(SubagentEvent::Progress {
                run_id: "sr-events".into(),
                note: "first concurrent note".into()
            }),
            sink.append(SubagentEvent::Progress {
                run_id: "sr-events".into(),
                note: "second concurrent note".into()
            }),
        );
        let mut sequences = [first.unwrap(), second.unwrap()];
        sequences.sort_unstable();
        assert_eq!(sequences, [1, 2]);

        let entries = sink.list("sr-events").await.unwrap();
        assert_eq!(
            entries.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(entries[0].event.run_id(), "sr-events");
        assert_eq!(sink.list_after("sr-events", 1).await.unwrap().len(), 1);
        assert_eq!(sink.list_after("sr-events", 0).await.unwrap()[1].seq, 2);
    }

    #[tokio::test]
    async fn durable_event_journal_obeys_owner_scope() {
        let store = store().await;
        store.create(sample("sr-event-a", "owner-a")).await.unwrap();
        store.create(sample("sr-event-b", "owner-b")).await.unwrap();
        let scoped = store.event_sink().scoped_to("owner-a");

        scoped
            .append(SubagentEvent::Progress {
                run_id: "sr-event-a".into(),
                note: "visible".into(),
            })
            .await
            .unwrap();
        assert_eq!(scoped.list("sr-event-b").await.unwrap().len(), 0);
        assert!(scoped
            .append(SubagentEvent::Progress {
                run_id: "sr-event-b".into(),
                note: "hidden".into()
            })
            .await
            .is_err());
        assert_eq!(
            store.event_sink().list("sr-event-b").await.unwrap().len(),
            0
        );
    }
}
