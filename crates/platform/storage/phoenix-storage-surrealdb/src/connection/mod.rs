use std::sync::Arc;

use async_trait::async_trait;
use surrealdb::engine::any::Any;
use surrealdb::opt::auth::Root;
use surrealdb::types::SurrealValue;
use surrealdb::Surreal;

use crate::config::SurrealConfig;
use crate::error::{SurrealError, SurrealResult};
use crate::schema;

pub type Db = Surreal<Any>;

pub type Param = (&'static str, surrealdb::types::Value);

pub fn value<T>(item: T) -> surrealdb::types::Value
where
    T: surrealdb::types::SurrealValue,
{
    surrealdb::types::Value::from_t(item)
}

pub fn record_id(table: &str, key: impl Into<String>) -> surrealdb::types::RecordId {
    surrealdb::types::RecordId::new(table, key.into())
}

pub fn optional<T>(item: Option<T>) -> surrealdb::types::Value
where
    T: surrealdb::types::SurrealValue,
{
    match item {
        Some(item) => surrealdb::types::Value::from_t(item),
        None => surrealdb::types::Value::None,
    }
}

#[derive(Clone)]
pub struct SurrealEngine {
    db: Arc<Db>,
    endpoint: crate::config::SurrealEndpoint,
    namespace: String,
    database: String,
}

impl SurrealEngine {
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
            Err(_) => Self::open_inner(&config).await,
        }
    }

    async fn open_inner(config: &SurrealConfig) -> SurrealResult<Self> {
        let engine = Self::open_uninitialized(config).await?;
        engine.apply_schema().await?;
        engine.write_marker().await?;
        Ok(engine)
    }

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

    pub async fn open_in_memory() -> SurrealResult<Self> {
        Self::open(&SurrealConfig {
            endpoint: crate::config::SurrealEndpoint::Memory,
            ..SurrealConfig::default()
        })
        .await
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    pub fn endpoint(&self) -> &crate::config::SurrealEndpoint {
        &self.endpoint
    }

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
                std::fs::create_dir(path).map_err(|error| {
                    SurrealError::Backup(format!(
                        "restore requires a new, nonexistent directory `{}`: {error}",
                        path.display()
                    ))
                })?;
                Self::open_uninitialized(config).await
            }
            SurrealEndpoint::Remote { .. } => {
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

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub async fn apply_schema(&self) -> SurrealResult<()> {
        self.migrate_memory_fact_schemafull().await?;
        for statement in schema::all_statements() {
            // SurrealDB uses optimistic concurrency: defining schema while
            // another connection touches the same metadata yields a transient
            // "Write conflict ... can be retried" error. Retry a few times
            // with a short backoff instead of crashing startup.
            let mut last_error = String::new();
            let mut applied = false;
            for attempt in 0..6 {
                let result = self
                    .db
                    .query(statement)
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|r| r.check().map_err(|error| error.to_string()));
                match result {
                    Ok(_) => {
                        applied = true;
                        break;
                    }
                    Err(error) => {
                        last_error = error;
                        let lower = last_error.to_ascii_lowercase();
                        let retryable = lower.contains("write conflict")
                            || lower.contains("transaction conflict")
                            || lower.contains("can be retried");
                        if !retryable {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(50 * (attempt + 1)))
                            .await;
                    }
                }
            }
            if !applied {
                return Err(SurrealError::Query(format!(
                    "schema statement failed: {last_error}\n{statement}"
                )));
            }
        }
        crate::SurrealGroupGraphRepository::new(self.clone())
            .migrate_legacy_messages()
            .await
            .map_err(|error| SurrealError::Query(format!("group message migration failed: {error}")))?;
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

    async fn repair_memory_defaults(&self) -> SurrealResult<()> {
        self.execute_with(
            "UPDATE memory_item SET pillar = pillar ?? 'experiential', \
             category = category ?? 'knowledge', trust = trust ?? 0.5 \
             WHERE pillar IS NONE OR category IS NONE OR trust IS NONE;",
            vec![],
        )
        .await
    }

    pub async fn repair_owner_scope(&self) -> SurrealResult<()> {
        const LEGACY_LABEL: &str = "local";

        let existing = self.table_names().await?;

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

    async fn delete_by_key(
        &self,
        table: &str,
        columns: &[String],
        owner: &str,
        values: &[serde_json::Value],
    ) -> SurrealResult<()> {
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

    async fn migrate_memory_fact_schemafull(&self) -> SurrealResult<()> {
        const TABLE: &str = "memory_fact";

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

    pub async fn apply_server_permissions(&self) -> SurrealResult<()> {
        for stmt in schema::SERVER_PERMISSIONS_SCHEMA {
            self.execute(stmt).await?;
        }
        Ok(())
    }

    pub async fn transaction<F, T>(&self, body: F) -> SurrealResult<T>
    where
        F: for<'a> FnOnce(
            &'a mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = SurrealResult<T>> + Send + 'a>,
        >,
    {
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

    pub async fn shutdown(&self) -> SurrealResult<()> {
        self.db
            .shutdown()
            .await
            .map_err(|error| SurrealError::Connect(format!("cannot shut down datastore: {error}")))
    }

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

async fn connect(endpoint: &crate::config::SurrealEndpoint) -> SurrealResult<Db> {
    open_once(endpoint)
        .await
        .map_err(|error| describe_connect_error(endpoint, &error.to_string(), 1))
}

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

fn retry_delay(attempt: u32) -> std::time::Duration {
    let exponential = OPEN_RETRY_BASE_MS.saturating_mul(1u64 << (attempt - 1).min(6));
    std::time::Duration::from_millis(exponential.min(OPEN_RETRY_MAX_MS))
}

fn is_retryable(endpoint: &crate::config::SurrealEndpoint, message: &str) -> bool {
    match endpoint {
        crate::config::SurrealEndpoint::Local { .. } => is_lock_contention(message),
        crate::config::SurrealEndpoint::Remote { .. } => is_unreachable(message),
        crate::config::SurrealEndpoint::Memory => false,
    }
}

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

fn is_unreachable(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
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

fn row_stamp(row: &serde_json::Value) -> Option<String> {
    let object = row.as_object()?;
    for column in ["updated_at", "created_at"] {
        if let Some(serde_json::Value::String(stamp)) = object.get(column) {
            return Some(stamp.clone());
        }
    }
    None
}
