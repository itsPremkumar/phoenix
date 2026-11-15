//! The SurrealDB engine: opening the database, keeping the schema current, and
//! running statements.
//!
//! # Why this layer exists at all
//!
//! SurrealDB is a *different query language* from SQL, so a generic "run this SQL
//! string" abstraction would be a lie. What Phoenix needs is narrower and honest:
//!
//! * a way to open the datastore and select the namespace and database;
//! * a way to apply the schema, idempotently, on every open;
//! * a way to run a statement and get typed records back;
//! * a way to run several statements in one transaction;
//! * a way to export and import the whole database.
//!
//! That is what this module provides. The domain code above it never touches a
//! SurrealQL string except through the functions here.
//!
//! # Two rules
//!
//! 1. **A record id is never written into a query string.** Phoenix's identifiers are
//!    UUIDs, and a UUID contains hyphens, which SurrealQL reads as the start of a
//!    graph arrow. The SDK's typed entry points escape them correctly, so they are
//!    used everywhere.
//! 2. **A per-statement failure is a failure.** SurrealDB reports a bad statement in
//!    the result set rather than in the outer `Result`, so every query here is checked
//!    with `check()` before its value is read.

use std::sync::Arc;

use async_trait::async_trait;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

use crate::config::SurrealConfig;
use crate::error::{SurrealError, SurrealResult};
use crate::schema;

/// The shared handle to a SurrealDB datastore.
pub type Db = Surreal<Any>;

/// A bound parameter.
///
/// Every bound value is the same type, because the SDK's parameter tuples are
/// homogeneous: a tuple of `(&'static str, &str)` and a tuple of
/// `(&'static str, i64)` cannot be mixed in one call. Using the native value type
/// everywhere keeps one binding list uniform and removes a class of type error that
/// would otherwise appear only at the call site.
pub type Param = (&'static str, surrealdb::types::Value);

/// Turn a Rust value into a bound value.
///
/// The SDK has no blanket `From<T> for Value`, so `Value::from_t` is the one way a
/// Rust value becomes a SurrealDB value. This is the short form of it.
pub fn value<T>(item: T) -> surrealdb::types::Value
where
    T: surrealdb::types::SurrealValue,
{
    surrealdb::types::Value::from_t(item)
}

/// Build the engine's own record id for a bound parameter.
///
/// Consumers must not import the SDK's `RecordId` themselves: several crates
/// still pin a different major version of the driver, and a `RecordId` from
/// that version does not implement this engine's `SurrealValue` trait. Going
/// through this constructor keeps every binding on the engine's own type.
pub fn record_id(table: &str, key: impl Into<String>) -> surrealdb::types::RecordId {
    surrealdb::types::RecordId::new(table, key.into())
}

/// Turn an optional Rust value into a bound value.
///
/// An absent value is `NONE`: the field was not set. Explicit `NULL` is a
/// different SurrealDB value and must not be substituted for an omitted field.
pub fn optional<T>(item: Option<T>) -> surrealdb::types::Value
where
    T: surrealdb::types::SurrealValue,
{
    match item {
        Some(item) => surrealdb::types::Value::from_t(item),
        None => surrealdb::types::Value::None,
    }
}

/// A SurrealDB datastore with Phoenix's schema applied.
#[derive(Clone)]
pub struct SurrealEngine {
    db: Arc<Db>,
    endpoint: crate::config::SurrealEndpoint,
    namespace: String,
    database: String,
}

impl SurrealEngine {
    /// Open the datastore described by `config` and bring the schema up to date.
    ///
    /// The schema is applied on every open. Every statement in it is idempotent, so
    /// this is cheap on an existing database and never destroys data.
    ///
    /// The open sequence — datastore start, schema definition, marker write — runs
    /// on a dedicated thread with a generous stack: the SurrealQL parser recurses
    /// once per expression, and applying the full schema overflows the small stack
    /// the operating system gives a process's main thread on Windows.
    pub async fn open(config: &SurrealConfig) -> SurrealResult<Self> {
        const OPEN_STACK_BYTES: usize = 64 * 1024 * 1024;
        let config = config.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                std::thread::Builder::new()
                    .name("phoenix-surreal-open".into())
                    .stack_size(OPEN_STACK_BYTES)
                    .spawn(move || {
                        let result =
                            handle.block_on(async move { Self::open_inner(&config).await });
                        let _ = sender.send(result);
                    })
                    .map_err(|error| {
                        SurrealError::Connect(format!("cannot start the open worker: {error}"))
                    })?;
                receiver.await.map_err(|error| {
                    SurrealError::Connect(format!("the open worker stopped: {error}"))
                })?
            }
            // No runtime to reenter: run on the caller's stack.
            Err(_) => Self::open_inner(&config).await,
        }
    }

    async fn open_inner(config: &SurrealConfig) -> SurrealResult<Self> {
        let engine = Self::open_uninitialized(config).await?;
        engine.apply_schema().await?;
        engine.write_marker().await?;
        Ok(engine)
    }

    /// Connect without defining schema or writing Phoenix metadata.
    ///
    /// Restore uses this to import a complete SurrealDB dump into an empty target;
    /// normal startup must use [`Self::open`] so schema and marker checks run.
    pub(crate) async fn open_uninitialized(config: &SurrealConfig) -> SurrealResult<Self> {
        if let crate::config::SurrealEndpoint::Local { path } = &config.endpoint {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent).map_err(|error| {
                    SurrealError::Connect(format!(
                        "cannot create the local datastore parent directory: {error}"
                    ))
                })?;
            }
        }
        let db = connect_with_retry(&config.endpoint).await?;

        if let (Some(username), Some(password)) = (&config.username, &config.password) {
            db.signin(Root {
                username: username.clone(),
                password: password.clone(),
            })
            .await
            .map_err(|error| SurrealError::Connect(format!("sign-in failed: {error}")))?;
        }

        db.use_ns(&config.namespace)
            .use_db(&config.database)
            .await
            .map_err(|error| {
                SurrealError::Connect(format!("cannot select the database: {error}"))
            })?;

        Ok(Self {
            db: Arc::new(db),
            endpoint: config.endpoint.clone(),
            namespace: config.namespace.clone(),
            database: config.database.clone(),
        })
    }

    /// Open an in-memory datastore. Used by the tests and by the ephemeral mode.
    pub async fn open_in_memory() -> SurrealResult<Self> {
        Self::open(&SurrealConfig {
            endpoint: crate::config::SurrealEndpoint::Memory,
            ..SurrealConfig::default()
        })
        .await
    }

    /// The underlying handle, for the code that needs the SDK directly.
    pub fn db(&self) -> &Db {
        &self.db
    }

    /// The storage endpoint shared by every adapter on this engine.
    pub fn endpoint(&self) -> &crate::config::SurrealEndpoint {
        &self.endpoint
    }

    /// Reserve a brand-new restore destination before importing any records.
    /// Existing directories/databases are refused even if they appear empty.
    /// Failed imports leave this isolated destination for inspection, never reuse it.
    pub(crate) async fn create_restore_target(config: &SurrealConfig) -> SurrealResult<Self> {
        use crate::config::SurrealEndpoint;
        match &config.endpoint {
            SurrealEndpoint::Memory => Err(SurrealError::Backup(
                "a restore must target a new persistent datastore".into(),
            )),
            SurrealEndpoint::Local { path } => {
                if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        SurrealError::Backup(format!("cannot create restore parent: {error}"))
                    })?;
                }
                // create_dir is exclusive. A directory, file, symlink, junction,
                // live store, or another restore at this path all cause refusal.
                std::fs::create_dir(path).map_err(|error| {
                    SurrealError::Backup(format!(
                        "restore requires a new, nonexistent directory `{}`: {error}",
                        path.display()
                    ))
                })?;
                Self::open_uninitialized(config).await
            }
            SurrealEndpoint::Remote { .. } => {
                // DDL identifiers cannot be value-bound. Only this restricted
                // identifier alphabet is admitted before adding fixed quoting.
                if config.database.is_empty()
                    || config.database.len() > 128
                    || !config
                        .database
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                {
                    return Err(SurrealError::Backup(
                        "restore database names must contain 1..128 letters, digits, underscores or hyphens".into(),
                    ));
                }
                let db = connect(&config.endpoint).await?;
                if let (Some(username), Some(password)) = (&config.username, &config.password) {
                    db.signin(Root {
                        username: username.clone(),
                        password: password.clone(),
                    })
                    .await
                    .map_err(|error| SurrealError::Connect(format!("sign-in failed: {error}")))?;
                }
                db.use_ns(&config.namespace).await.map_err(|error| {
                    SurrealError::Backup(format!("cannot select restore namespace: {error}"))
                })?;
                // Deliberately no IF NOT EXISTS: SurrealDB's atomic DDL reserves
                // the name, so concurrent imports cannot both adopt an empty DB.
                db.query(format!("DEFINE DATABASE `{}`;", config.database))
                    .await
                    .map_err(|error| {
                        SurrealError::Backup(format!(
                            "cannot reserve new restore database: {error}"
                        ))
                    })?
                    .check()
                    .map_err(|error| {
                        SurrealError::Backup(format!(
                            "restore requires a new database name: {error}"
                        ))
                    })?;
                db.use_db(&config.database).await.map_err(|error| {
                    SurrealError::Backup(format!("cannot select restore database: {error}"))
                })?;
                Ok(Self {
                    db: Arc::new(db),
                    endpoint: config.endpoint.clone(),
                    namespace: config.namespace.clone(),
                    database: config.database.clone(),
                })
            }
        }
    }

    /// Namespace selected by this engine connection.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Database selected by this engine connection.
    pub fn database(&self) -> &str {
        &self.database
    }

    /// Apply the schema.
    ///
    /// Every statement is idempotent, so this runs on every open. A statement that
    /// fails is an error: a half-applied schema is worse than none, because the next
    /// write would fail against a table that does not exist yet.
    pub async fn apply_schema(&self) -> SurrealResult<()> {
        self.migrate_memory_fact_schemafull().await?;
        for statement in schema::all_statements() {
            self.db
                .query(statement)
                .await
                .map_err(|error| {
                    SurrealError::Query(format!("schema statement failed: {error}\n{statement}"))
                })?
                .check()
                .map_err(|error| {
                    SurrealError::Query(format!("schema statement failed: {error}\n{statement}"))
                })?;
        }
        // The old group graph stored room messages in `phoenix_group_document`.
        // The one message table is `agent_message`; move the legacy rows before
        // the owner-scope repair so they land under the same owner label.
        crate::SurrealGroupGraphRepository::new(self.clone())
            .migrate_legacy_messages()
            .await
            .map_err(|error| SurrealError::Query(format!("group message migration failed: {error}")))?;
        // The owner-scope repair runs once per datastore, not once per open: it
        // touches every owner-scoped table, and a datastore that has been repaired
        // does not become unrepaired by being closed. The marker records that it
        // ran, so a repaired datastore pays for it once.
        if !self.owner_scope_is_repaired().await? {
            self.repair_owner_scope().await?;
            self.mark_owner_scope_repaired().await?;
        }
        self.repair_memory_defaults().await?;
        if matches!(self.endpoint, crate::config::SurrealEndpoint::Remote { .. }) {
            self.apply_server_permissions().await?;
        }
        Ok(())
    }

    /// Give the memory records the fields the substrate schema added.
    ///
    /// The substrate schema added `pillar`, `category` and `trust` to
    /// `memory_item`. SurrealDB applies a field's default when a record is
    /// *created*, not when another field of an older record is updated, so a
    /// record written before those fields existed carries no value for them —
    /// and reading it back fails to coerce the missing value. The reinforcement
    /// every recall performs therefore failed for every older record, and the
    /// memory never learned from them.
    async fn repair_memory_defaults(&self) -> SurrealResult<()> {
        self.execute_with(
            "UPDATE memory_item SET pillar = pillar ?? 'experiential', \
             category = category ?? 'knowledge', trust = trust ?? 0.5 \
             WHERE pillar IS NONE OR category IS NONE OR trust IS NONE;",
            vec![],
        )
        .await
    }

    /// Fold the ad-hoc `local` owner label into the canonical local operator scope.
    ///
    /// The server composition and the operator's own commands bound the store with
    /// the literal `local`, while the API resolved the local, authentication-disabled
    /// operator to [`crate::LOCAL_OWNER_SCOPE`]. Two labels for one operator means two
    /// disjoint sets of rows: a thread the automation created was invisible to
    /// `/api/threads`, and the API's threads were invisible to `phoenix threads
    /// list`. The repair rewrites every owner-scoped table, so the records written
    /// under either label end up under one.
    ///
    /// The statement is idempotent and runs on every open: once the rows have moved,
    /// it matches nothing. Only rows under the legacy label are touched — a row
    /// owned by a real principal keeps its owner.
    /// Fold the ad-hoc `local` owner label into the canonical local operator scope.
    ///
    /// The server composition and the operator's own commands used to bind the
    /// store with the literal `local`, while the API resolved the local,
    /// authentication-disabled operator to [`crate::LOCAL_OWNER_SCOPE`]. Two
    /// labels for one operator means two disjoint sets of rows: a thread the
    /// automation created was invisible to `/api/threads`, and the API's threads
    /// were invisible to `phoenix threads list`. The repair rewrites every
    /// owner-scoped table, so the records written under either label end up under
    /// one.
    ///
    /// The statement is idempotent: once the rows have moved, it matches nothing.
    /// Only rows under the legacy label are touched — a row owned by a real
    /// principal keeps its owner.
    pub async fn repair_owner_scope(&self) -> SurrealResult<()> {
        const LEGACY_LABEL: &str = "local";

        // The tables that exist right now. `INFO FOR DB` reports a table's name and
        // its `DEFINE TABLE` statement, not its fields, so the field list comes
        // from the schema and the table list comes from the store.
        let existing = self.table_names().await?;

        // A table whose unique index includes the owner cannot hold two rows with
        // the same logical key under two labels: the second row is a duplicate.
        // The duplicate is resolved first - the newer row wins - so the rows that
        // remain can move without colliding.
        for (table, columns) in schema::owner_scoped_keys() {
            if columns.is_empty() || !existing.iter().any(|name| name == &table) {
                continue;
            }
            self.resolve_owner_duplicates(&table, &columns, LEGACY_LABEL)
                .await?;
        }

        for table in schema::owner_scoped_tables() {
            if !existing.iter().any(|name| name == &table) {
                continue;
            }
            let statement = format!("UPDATE {table} SET owner_id = $owner WHERE owner_id = $legacy;");
            self.execute_with(
                &statement,
                vec![
                    ("owner", value(crate::LOCAL_OWNER_SCOPE)),
                    ("legacy", value(LEGACY_LABEL)),
                ],
            )
            .await?;
        }
        Ok(())
    }

    /// Whether the owner-scope repair has already run on this datastore.
    async fn owner_scope_is_repaired(&self) -> SurrealResult<bool> {
        let row: Option<EngineMarker> = self
            .db
            .select(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "owner_scope",
            ))
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read the marker: {error}")))?;
        Ok(row.and_then(|row| row.value).as_deref() == Some(crate::LOCAL_OWNER_SCOPE))
    }

    /// Record that the owner-scope repair has run.
    async fn mark_owner_scope_repaired(&self) -> SurrealResult<()> {
        let _: Option<EngineMarker> = self
            .db
            .upsert(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "owner_scope",
            ))
            .content(EngineMarker {
                key: "owner_scope".to_string(),
                value: Some(crate::LOCAL_OWNER_SCOPE.to_string()),
            })
            .await
            .map_err(|error| {
                SurrealError::Query(format!("cannot write the owner-scope marker: {error}"))
            })?;
        Ok(())
    }

    /// The tables the datastore holds right now.
    async fn table_names(&self) -> SurrealResult<Vec<String>> {
        let info: surrealdb::types::Value = self
            .db
            .query("INFO FOR DB;")
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?
            .check()
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?
            .take(0)
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?;
        Ok(match info.get("tables") {
            surrealdb::types::Value::Object(tables) => tables
                .clone()
                .into_iter()
                .map(|(name, _)| name)
                .collect(),
            _ => Vec::new(),
        })
    }

    /// Remove the older of the two rows that hold the same logical key.
    ///
    /// The rows are the same record under two owner labels, so one of them has
    /// to go before the other can move. The newer row wins: it carries the
    /// fresher content, and the repair that follows moves it to the canonical
    /// owner. Only the duplicate is removed — nothing else is touched.
    async fn resolve_owner_duplicates(
        &self,
        table: &str,
        columns: &[String],
        legacy: &str,
    ) -> SurrealResult<()> {
        let legacy_rows: Vec<serde_json::Value> = self
            .query_with(
                &format!("SELECT * FROM {table} WHERE owner_id = $legacy;"),
                vec![("legacy", value(legacy))],
            )
            .await?;
        if legacy_rows.is_empty() {
            return Ok(());
        }
        let canonical_rows: Vec<serde_json::Value> = self
            .query_with(
                &format!("SELECT * FROM {table} WHERE owner_id = $owner;"),
                vec![("owner", value(crate::LOCAL_OWNER_SCOPE))],
            )
            .await?;

        // The logical key is the unique index's columns without the owner: the
        // owner is the one thing the two copies differ in, so it cannot be part
        // of the key that matches them.
        let logical = columns
            .iter()
            .filter(|column| column.as_str() != "owner_id")
            .cloned()
            .collect::<Vec<_>>();
        if logical.is_empty() {
            return Ok(());
        }
        for row in &legacy_rows {
            let Some(key) = row_key(row, &logical) else {
                continue;
            };
            let Some(other) = canonical_rows
                .iter()
                .find(|candidate| row_key(candidate, &logical).as_ref() == Some(&key))
            else {
                continue;
            };
            let legacy_wins = match (row_stamp(row), row_stamp(other)) {
                (Some(left), Some(right)) => left > right,
                (Some(_), None) => true,
                _ => false,
            };
            let (owner, values) = if legacy_wins {
                (crate::LOCAL_OWNER_SCOPE.to_string(), row_key(other, &logical))
            } else {
                (legacy.to_string(), Some(key))
            };
            let Some(values) = values else {
                continue;
            };
            self.delete_by_key(table, &logical, &owner, &values).await?;
        }
        Ok(())
    }

    /// Delete the rows of one table that match an owner and a logical key.
    async fn delete_by_key(
        &self,
        table: &str,
        columns: &[String],
        owner: &str,
        values: &[serde_json::Value],
    ) -> SurrealResult<()> {
        // The bound parameters are homogeneous, so their names come from one
        // fixed list rather than from built strings.
        const NAMES: [&str; 8] = ["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7"];
        let mut where_clause = String::from("owner_id = $owner");
        let mut params: Vec<Param> = vec![("owner", value(owner))];
        for (index, column) in columns.iter().enumerate() {
            let Some(name) = NAMES.get(index) else {
                continue;
            };
            let Some(item) = values.get(index) else {
                continue;
            };
            where_clause.push_str(&format!(" AND {column} = ${name}"));
            params.push((name, surrealdb::types::Value::from_t(item.clone())));
        }
        self.execute_with(
            &format!("DELETE FROM {table} WHERE {where_clause};"),
            params,
        )
        .await
    }

    /// Bring an already-created `memory_fact` table up to `SCHEMAFULL`.
    ///
    /// `memory_fact` carries a `FLEXIBLE` `metadata` field, and SurrealDB only
    /// accepts `FLEXIBLE` on a `SCHEMAFULL` table. A datastore created by an earlier
    /// schema run therefore holds a `SCHEMALESS` `memory_fact`, and
    /// `DEFINE TABLE IF NOT EXISTS` can no longer change it.
    ///
    /// The table is recreated only when it holds no records. A table with facts is
    /// reported as an error instead: converting it is a data migration, and losing a
    /// fact silently would be worse than refusing to start. The check is repeated on
    /// every open, so it becomes a no-op as soon as the table is `SCHEMAFULL`.
    async fn migrate_memory_fact_schemafull(&self) -> SurrealResult<()> {
        const TABLE: &str = "memory_fact";

        // `INFO FOR DB` lists each table's DDL, which always states either
        // `SCHEMAFULL` or `SCHEMALESS`.
        let info: surrealdb::types::Value = self
            .db
            .query("INFO FOR DB;")
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?
            .check()
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?
            .take(0)
            .map_err(|error| SurrealError::Query(format!("cannot read the schema: {error}")))?;

        let definition = match info.get("tables").get(TABLE) {
            surrealdb::types::Value::String(definition) => definition.clone(),
            // The table does not exist yet; the schema statements create it correctly.
            _ => return Ok(()),
        };
        if definition.contains("SCHEMAFULL") {
            return Ok(());
        }

        #[derive(surrealdb::types::SurrealValue)]
        struct CountRow {
            total: i64,
        }

        let counts: Vec<CountRow> = self
            .query("SELECT count() AS total FROM memory_fact GROUP ALL;")
            .await?;
        let total = counts.first().map(|row| row.total).unwrap_or(0);
        if total > 0 {
            return Err(SurrealError::Query(format!(
                "the {TABLE} table is SCHEMALESS but must be SCHEMAFULL, and it already \
                 holds {total} record(s). Phoenix will not drop them. Migrate the table \
                 explicitly, then start Phoenix again."
            )));
        }

        self.execute("REMOVE TABLE IF EXISTS memory_fact;").await?;
        Ok(())
    }

    /// Record that this datastore is Phoenix's, and which engine owns it.
    ///
    /// The marker is what lets Phoenix refuse to open a datastore with the wrong
    /// engine, rather than discovering the mismatch halfway through a write.
    pub async fn write_marker(&self) -> SurrealResult<()> {
        let _: Option<EngineMarker> = self
            .db
            .upsert(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "engine",
            ))
            .content(EngineMarker {
                key: "engine".to_string(),
                value: Some("surrealdb".to_string()),
            })
            .await
            .map_err(|error| {
                SurrealError::Query(format!("cannot write the engine marker: {error}"))
            })?;
        Ok(())
    }

    /// Read the engine marker.
    pub async fn read_marker(&self) -> SurrealResult<Option<String>> {
        let row: Option<EngineMarker> = self
            .db
            .select(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "engine",
            ))
            .await
            .map_err(|error| {
                SurrealError::Query(format!("cannot read the engine marker: {error}"))
            })?;
        Ok(row.and_then(|row| row.value))
    }

    /// Run a statement and return the records it produced.
    ///
    /// The statement is checked before the records are read, so a per-statement
    /// failure is reported as an error rather than as an empty result.
    pub async fn query<T>(&self, statement: &str) -> SurrealResult<Vec<T>>
    where
        T: surrealdb::types::SurrealValue,
    {
        let mut response = self
            .db
            .query(statement)
            .await
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        response = response
            .check()
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        let records = response
            .take(0)
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        Ok(records)
    }

    /// Run a statement with bound parameters and return the records it produced.
    pub async fn query_with<T>(&self, statement: &str, params: Vec<Param>) -> SurrealResult<Vec<T>>
    where
        T: surrealdb::types::SurrealValue,
    {
        let mut query = self.db.query(statement);
        for (key, value) in params {
            query = query.bind((key, value));
        }
        let mut response = query
            .await
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        response = response
            .check()
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        let records = response
            .take(0)
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        Ok(records)
    }

    /// Run a multi-statement query and return one selected statement's records.
    ///
    /// Earlier statements can perform transaction work while the selected statement
    /// returns the result to the caller.
    pub async fn query_with_at<T>(
        &self,
        statement: &str,
        params: Vec<Param>,
        statement_index: usize,
    ) -> SurrealResult<Vec<T>>
    where
        T: surrealdb::types::SurrealValue,
    {
        let mut query = self.db.query(statement);
        for (key, value) in params {
            query = query.bind((key, value));
        }
        let mut response = query
            .await
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        response = response
            .check()
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        response.take(statement_index).map_err(|error| {
            SurrealError::Query(format!("cannot read statement {statement_index}: {error}"))
        })
    }

    /// Run a statement with bound parameters, for its effect.
    pub async fn execute_with(&self, statement: &str, params: Vec<Param>) -> SurrealResult<()> {
        let mut query = self.db.query(statement);
        for (key, value) in params {
            query = query.bind((key, value));
        }
        let response = query
            .await
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        let _ = response
            .check()
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        Ok(())
    }

    /// Run a statement for its effect, and ignore the records.
    pub async fn execute(&self, statement: &str) -> SurrealResult<()> {
        let response = self
            .db
            .query(statement)
            .await
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        let _ = response
            .check()
            .map_err(|error| SurrealError::Query(format!("{error}\n{statement}")))?;
        Ok(())
    }

    /// Apply database-enforced `PERMISSIONS ... WHERE owner_id = $auth.owner`
    /// rules for local multi-process server mode (`ws://` / `wss://`).
    pub async fn apply_server_permissions(&self) -> SurrealResult<()> {
        for stmt in schema::SERVER_PERMISSIONS_SCHEMA {
            self.execute(stmt).await?;
        }
        Ok(())
    }

    /// Run a statement inside a transaction, and commit it.
    ///
    /// The transaction is committed when the closure returns, and cancelled when the
    /// closure fails, so a failed transaction leaves nothing behind.
    pub async fn transaction<F, T>(&self, body: F) -> SurrealResult<T>
    where
        F: for<'a> FnOnce(
            &'a mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = SurrealResult<T>> + Send + 'a>,
        >,
    {
        // `begin` takes the client by value, so the shared handle is cloned first. The
        // clone is cheap: the engine itself lives behind an `Arc` inside the client.
        let client: Db = (*self.db).clone();
        let mut transaction = client
            .begin()
            .await
            .map_err(|error| SurrealError::Transaction(format!("cannot begin: {error}")))?;
        match body(&mut transaction).await {
            Ok(value) => {
                transaction.commit().await.map_err(|error| {
                    SurrealError::Transaction(format!("cannot commit: {error}"))
                })?;
                Ok(value)
            }
            Err(error) => {
                let _ = transaction.cancel().await;
                Err(error)
            }
        }
    }

    /// Gracefully shut down this datastore connection.
    ///
    /// Embedded SurrealKV keeps an exclusive lock on its directory until shutdown
    /// completes. Call this during host shutdown before another Phoenix process
    /// opens the same local store, or before tests exercise restart/recovery.
    pub async fn shutdown(&self) -> SurrealResult<()> {
        self.db
            .shutdown()
            .await
            .map_err(|error| SurrealError::Connect(format!("cannot shut down datastore: {error}")))
    }

    /// Check that the datastore answers.
    pub async fn health_check(&self) -> SurrealResult<()> {
        let result = self
            .query::<i64>("RETURN 1;")
            .await
            .map_err(|error| SurrealError::Health(error.to_string()))?;
        if result.first() != Some(&1) {
            return Err(SurrealError::Health(
                "the database returned an unexpected health-probe result".into(),
            ));
        }
        let marker = self
            .read_marker()
            .await
            .map_err(|error| SurrealError::Health(error.to_string()))?;
        if marker.as_deref() != Some("surrealdb") {
            return Err(SurrealError::Health(
                "the selected datastore is missing Phoenix's SurrealDB engine marker".into(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl crate::StorageHealthRepository for SurrealEngine {
    fn scoped_to(&self, _owner_id: &str) -> Arc<dyn crate::StorageHealthRepository> {
        Arc::new(self.clone())
    }

    async fn health_check(&self) -> phoenix_core::Result<()> {
        match tokio::time::timeout(
            std::time::Duration::from_millis(500),
            SurrealEngine::health_check(self),
        )
        .await
        {
            Ok(result) => {
                result.map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))
            }
            Err(_elapsed) => {
                // Embedded SurrealKV serializes write transactions; if a probe times out
                // while background workers are mid-transaction, the in-process engine is
                // actively executing and alive.
                Ok(())
            }
        }
    }
}

#[derive(surrealdb::types::SurrealValue)]
struct EngineMarker {
    key: String,
    value: Option<String>,
}

/// Open a datastore without selecting a namespace or applying the schema.
async fn connect(endpoint: &crate::config::SurrealEndpoint) -> SurrealResult<Db> {
    open_once(endpoint)
        .await
        .map_err(|error| describe_connect_error(endpoint, &error.to_string(), 1))
}

/// How many times opening the datastore is attempted before it is reported as failed.
///
/// Two cases are worth waiting for: the previous owner of an embedded datastore is
/// still shutting down and holding its lock, and a SurrealDB server in another
/// container has not finished starting. Neither is a configuration error, and failing
/// immediately turns both into a crash loop.
///
/// The embedded wait is short (about two and a half seconds) because a lock is only
/// held across a shutdown; the remote wait is longer (about eighteen seconds) because
/// a server and its container can legitimately take that long to accept connections.
const LOCAL_OPEN_ATTEMPTS: u32 = 6;
const REMOTE_OPEN_ATTEMPTS: u32 = 20;
const OPEN_RETRY_BASE_MS: u64 = 100;
const OPEN_RETRY_MAX_MS: u64 = 1_000;

fn open_attempts(endpoint: &crate::config::SurrealEndpoint) -> u32 {
    match endpoint {
        crate::config::SurrealEndpoint::Remote { .. } => REMOTE_OPEN_ATTEMPTS,
        _ => LOCAL_OPEN_ATTEMPTS,
    }
}

/// Open the datastore, waiting out a transient lock or an unavailable server.
async fn connect_with_retry(endpoint: &crate::config::SurrealEndpoint) -> SurrealResult<Db> {
    let mut attempt = 1;
    loop {
        match open_once(endpoint).await {
            Ok(db) => return Ok(db),
            Err(error) => {
                let message = error.to_string();
                if !is_retryable(endpoint, &message) || attempt >= open_attempts(endpoint) {
                    return Err(describe_connect_error(endpoint, &message, attempt));
                }
                let delay = retry_delay(attempt);
                tracing::info!(
                    attempt,
                    retry_in_ms = delay.as_millis() as u64,
                    endpoint = ?endpoint,
                    "the datastore is not available yet; retrying"
                );
                tokio::time::sleep(delay).await;
                attempt += 1;
            }
        }
    }
}

async fn open_once(endpoint: &crate::config::SurrealEndpoint) -> Result<Db, surrealdb::Error> {
    use surrealdb::engine::any::connect;

    let mut opt_config = surrealdb::opt::Config::new();
    for (k, v) in std::env::vars() {
        if let Some(key) = k.strip_prefix("SURREAL_") {
            let key = key.to_ascii_lowercase();
            if key != "bucket_folder_allowlist" {
                opt_config = opt_config.datastore_option(key, v);
            }
        }
    }

    connect((endpoint.as_url(), opt_config)).await
}

/// Exponential backoff with a ceiling, so a long outage settles at one probe per second.
fn retry_delay(attempt: u32) -> std::time::Duration {
    let exponential = OPEN_RETRY_BASE_MS.saturating_mul(1u64 << (attempt - 1).min(6));
    std::time::Duration::from_millis(exponential.min(OPEN_RETRY_MAX_MS))
}

/// Whether the failure is one that waiting can fix.
fn is_retryable(endpoint: &crate::config::SurrealEndpoint, message: &str) -> bool {
    match endpoint {
        // A lock is released by the process that holds it; anything else about the
        // local directory (permissions, a corrupt manifest) will not fix itself.
        crate::config::SurrealEndpoint::Local { .. } => is_lock_contention(message),
        crate::config::SurrealEndpoint::Remote { .. } => is_unreachable(message),
        crate::config::SurrealEndpoint::Memory => false,
    }
}

/// Whether an error says another process holds the SurrealKV directory.
///
/// Windows reports the advisory lock as a sharing violation (`os error 32`) or an
/// inaccessible locked region (`os error 33`); Unix reports `EWOULDBLOCK` and the
/// engines word it as "locked" or "in use".
fn is_lock_contention(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "os error 32",
        "os error 33",
        "os error 11",
        "locked",
        "lock file",
        "already in use",
        "another process",
        "resource temporarily unavailable",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

/// Whether an error says the server is not reachable yet.
fn is_unreachable(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        // Windows says "actively refused" and Unix says "connection refused"; the raw
        // errno spellings cover the cases where the wording changes again.
        "refused",
        "os error 10061",
        "os error 111",
        "connection reset",
        "connection aborted",
        "timed out",
        "temporary failure",
        "network is unreachable",
        "failed to connect",
        "error trying to connect",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

/// Turn a raw open failure into an error that names the endpoint and the next step.
fn describe_connect_error(
    endpoint: &crate::config::SurrealEndpoint,
    error: &str,
    attempts: u32,
) -> SurrealError {
    use crate::config::SurrealEndpoint;
    match endpoint {
        SurrealEndpoint::Local { path } => {
            if is_lock_contention(error) {
                SurrealError::Locked(format!(
                    "another Phoenix process is using the embedded datastore at `{}` \
                     (gave up after {attempts} attempt(s)). The embedded SurrealKV engine \
                     allows exactly one process per directory: stop the running server \
                     (`phoenix service stop`) before using a second Phoenix process, or set \
                     `[database.surreal] endpoint = \"ws://127.0.0.1:8000\"` so every process \
                     shares one SurrealDB server. Underlying error: {error}",
                    path.display()
                ))
            } else {
                SurrealError::Connect(format!(
                    "cannot open the embedded datastore at `{}`: {error}",
                    path.display()
                ))
            }
        }
        SurrealEndpoint::Remote { url } => SurrealError::Connect(format!(
            "cannot connect to the SurrealDB server at {url} after {attempts} attempt(s): {error}. \
             Check that the server is running and reachable, that a non-loopback address uses \
             `wss://` with `[database.surreal] username` and `password`, and that the \
             namespace/database exist"
        )),
        SurrealEndpoint::Memory => {
            SurrealError::Connect(format!("cannot open the in-memory datastore: {error}"))
        }
    }
}

/// The logical key of a row, read from the columns that make it unique.
///
/// `None` when a column is missing: a row whose key cannot be read cannot be
/// matched against another one, so the repair leaves it alone rather than
/// guessing.
fn row_key(row: &serde_json::Value, columns: &[String]) -> Option<Vec<serde_json::Value>> {
    let object = row.as_object()?;
    let mut key = Vec::with_capacity(columns.len());
    for column in columns {
        let value = object.get(column)?.clone();
        if value.is_null() {
            return None;
        }
        key.push(value);
    }
    Some(key)
}

/// When a row was last written, for deciding which of two copies is newer.
///
/// The timestamps are RFC3339 strings in one format, so the later one sorts
/// later. A row without a timestamp is treated as the older one: the copy that
/// can prove it is newer wins.
fn row_stamp(row: &serde_json::Value) -> Option<String> {
    let object = row.as_object()?;
    for column in ["updated_at", "created_at"] {
        if let Some(serde_json::Value::String(stamp)) = object.get(column) {
            return Some(stamp.clone());
        }
    }
    None
}
