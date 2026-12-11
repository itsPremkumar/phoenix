use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_storage_schema::migrations::{self, MigrationKind, OwnerConfig};
use serde::Deserialize;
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

/// Set to `1` (or `true`) to keep the pre-migration-runner schema bootstrap
/// for one release. The default is the versioned migration runner.
const LEGACY_SCHEMA_INIT_ENV: &str = "PHOENIX_LEGACY_SCHEMA_INIT";

/// Optional override for the location of `owner.json`.
const OWNER_FILE_ENV: &str = "PHOENIX_OWNER_FILE";

/// `auto` (default) applies pending migrations at startup. `validate` refuses
/// to start when a non-empty ledger has pending migrations, so an operator can
/// make migration an explicit release step (`phoenix db migrate`). An empty
/// database always bootstraps, so first-run installs keep working.
pub const MIGRATE_ON_START_ENV: &str = "PHOENIX_SCHEMA_MIGRATE_ON_START";

fn migrate_on_start_is_validate_only() -> bool {
    std::env::var(MIGRATE_ON_START_ENV)
        .map(|value| value.trim().eq_ignore_ascii_case("validate"))
        .unwrap_or(false)
}

/// A database that cannot answer a trivial probe within this window is
/// unhealthy. The trait implementation must fail closed on timeout â€” an
/// `Ok(())` here would let the supervisor report a wedged store as green.
const HEALTH_CHECK_TIMEOUT_MS: u64 = 500;

/// Bootstrap table for the migration runner itself. It is intentionally
/// defined here rather than in `crates/platform/storage/phoenix-storage-schema/migrations/`:
/// it must exist before any
/// migration can be applied. All product DDL still comes from the files.
const SCHEMA_VERSION_DDL: &[&str] = &[
    "DEFINE TABLE IF NOT EXISTS schema_version SCHEMAFULL;",
    "DEFINE FIELD IF NOT EXISTS version ON TABLE schema_version TYPE int;",
    "DEFINE FIELD IF NOT EXISTS name ON TABLE schema_version TYPE string;",
    "DEFINE FIELD IF NOT EXISTS checksum ON TABLE schema_version TYPE string;",
    "DEFINE FIELD IF NOT EXISTS applied_at ON TABLE schema_version TYPE string;",
];

#[derive(Debug, surrealdb::types::SurrealValue)]
struct SchemaVersionRecord {
    version: i64,
    name: String,
    checksum: String,
}

#[derive(Debug, surrealdb::types::SurrealValue)]
struct SchemaVersionRow {
    version: i64,
    name: String,
    checksum: String,
    applied_at: String,
}

#[derive(Debug, Default, Deserialize)]
struct OwnerFile {
    #[serde(default)]
    local_owner_scope: Option<String>,
    #[serde(default)]
    legacy_owner: Option<String>,
}

fn legacy_schema_init_enabled() -> bool {
    std::env::var(LEGACY_SCHEMA_INIT_ENV)
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn owner_config_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(file) = std::env::var(OWNER_FILE_ENV) {
        if !file.trim().is_empty() {
            paths.push(PathBuf::from(file));
        }
    }
    // Walk ancestors so the file is found whether the process was started
    // from the repository root or from a subdirectory.
    let mut directory = std::env::current_dir().ok();
    while let Some(current) = directory {
        paths.push(current.join("config").join("owner.json"));
        directory = current.parent().map(Path::to_path_buf);
    }
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            paths.push(Path::new(&home).join("config").join("owner.json"));
        }
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        paths.push(Path::new(&appdata).join("phoenix/config/owner.json"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        paths.push(Path::new(&home).join(".config/phoenix/owner.json"));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            paths.push(directory.join("config").join("owner.json"));
        }
    }
    paths
}

/// Owner pair resolved once for this process.
///
/// This is the engine's single source of truth for owner values: migration DDL
/// and runtime owner repairs both read the same pair. `phoenix-config` is not a
/// dependency of this crate, so the engine cannot delegate to that resolver;
/// instead every engine path funnels through `resolve_owner_values()` and the
/// crate re-exports that result under the single name `configured_owner()`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedOwners {
    local_owner_scope: String,
    legacy_owner: String,
}

impl ResolvedOwners {
    fn defaults() -> Self {
        Self {
            local_owner_scope: migrations::DEFAULT_LOCAL_OWNER.to_string(),
            legacy_owner: migrations::DEFAULT_LEGACY_OWNER.to_string(),
        }
    }

    fn as_config(&self) -> OwnerConfig<'_> {
        OwnerConfig {
            local_owner_scope: &self.local_owner_scope,
            legacy_owner: &self.legacy_owner,
        }
    }
}

/// Read `config/owner.json` for the owner values used by the migrations.
/// Invalid or missing configuration falls back to the historical literals so
/// startup never breaks because of a bad config file.
fn resolve_owner_values() -> ResolvedOwners {
    let mut resolved = ResolvedOwners::defaults();

    for path in owner_config_candidates() {
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(file) = serde_json::from_str::<OwnerFile>(&contents) else {
            tracing::warn!(path = %path.display(), "could not parse owner.json; using defaults");
            continue;
        };
        if let Some(value) = file.local_owner_scope {
            if !value.trim().is_empty() {
                resolved.local_owner_scope = value.trim().to_string();
            }
        }
        if let Some(value) = file.legacy_owner {
            if !value.trim().is_empty() {
                resolved.legacy_owner = value.trim().to_string();
            }
        }
        break;
    }

    // Layered override: environment beats the config file.
    if let Ok(value) = std::env::var("PHOENIX_LOCAL_OWNER_SCOPE") {
        if !value.trim().is_empty() {
            resolved.local_owner_scope = value.trim().to_string();
        }
    }
    if let Ok(value) = std::env::var("PHOENIX_LEGACY_OWNER") {
        if !value.trim().is_empty() {
            resolved.legacy_owner = value.trim().to_string();
        }
    }

    if let Err(error) = resolved.as_config().validate() {
        tracing::warn!(error = %error, "invalid owner configuration; using built-in defaults");
        return ResolvedOwners::defaults();
    }
    resolved
}

/// The owner value configured for *this process* (env override included).
///
/// This is the single public resolver re-exported at the crate root. Persisted
/// repair markers and owner-scope repairs must use this value; a compile-time
/// literal can never observe an `owner.json` change and would silently leave
/// existing rows under the old owner.
pub fn configured_owner() -> String {
    resolve_owner_values().local_owner_scope
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

/// Retention windows for the append-only tables. Overridable through the
/// environment so an operator can shorten or lengthen the soak/retention
/// policy without a rebuild. Messages default to a year, events to 90 days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionPolicy {
    pub event_days: u64,
    pub message_days: u64,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            event_days: env_u64("PHOENIX_RETENTION_EVENT_DAYS", 90),
            message_days: env_u64("PHOENIX_RETENTION_MESSAGE_DAYS", 365),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// `(table, deleted_rows)` for every table that was visited.
    pub deleted: Vec<(String, usize)>,
}

/// Result of a real SurrealDB durability barrier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointReport {
    pub sequence: i64,
    pub checkpointed_at: String,
    /// SurrealDB (not Phoenix) owns the write-ahead log. This operation is a
    /// committed barrier plus an auditable record; it never claims to issue
    /// a SQLite `PRAGMA wal_checkpoint`.
    pub engine_managed_wal: bool,
}

#[derive(surrealdb::types::SurrealValue)]
struct CheckpointRow {
    key: String,
    sequence: i64,
    checkpointed_at: String,
}

fn epoch_millis_string() -> String {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis().to_string(),
        Err(_) => "0".to_string(),
    }
}

#[derive(Clone)]
pub struct SurrealEngine {
    db: Arc<Db>,
    endpoint: crate::config::SurrealEndpoint,
    namespace: String,
    database: String,
    /// Credentials of the configured connection. Kept so the backup transfer
    /// can authenticate its own short-lived HTTP connection: the pinned
    /// WebSocket engine does not implement SurrealDB's export/import RPCs.
    username: Option<String>,
    password: Option<String>,
    /// Logical transaction operations started through this handle. Shared by
    /// clones so a test (or metric) can prove a batched path opens one
    /// transaction instead of one per row.
    transactions_started: Arc<std::sync::atomic::AtomicU64>,
}

/// Read-only migration state for preflight checks (`phoenix db status`).
/// It is produced by the same verification code the server runs at startup,
/// so the check and the boot decision cannot disagree.
#[derive(Debug, Clone)]
pub struct MigrationStatus {
    pub applied: Vec<migrations::AppliedMigration>,
    /// Highest migration version this binary carries.
    pub supported_latest: u32,
    /// Embedded migrations the database has not recorded yet.
    pub pending: Vec<u32>,
    /// Why the database cannot be used by this binary, if it cannot.
    pub drift: Option<migrations::MigrationDrift>,
}

impl MigrationStatus {
    pub fn is_compatible(&self) -> bool {
        self.drift.is_none()
    }

    pub fn database_latest(&self) -> u32 {
        self.applied
            .iter()
            .map(|row| row.version)
            .max()
            .unwrap_or(0)
    }
}

/// Coarse, static error kind for `phoenix.db.migration.failed`. Derived from the
/// error variant only: the payload of a `SurrealError::Query` can embed the
/// failed statement text, so it must never be formatted into the event.
fn migration_error_kind(error: &SurrealError) -> &'static str {
    match error {
        SurrealError::Connect(_) => "connect",
        SurrealError::Locked(_) => "locked",
        SurrealError::Query(_) => "query",
        SurrealError::Transaction(_) => "transaction",
        SurrealError::Record(_) => "record",
        SurrealError::Health(_) => "health",
        SurrealError::Backup(_) => "backup",
        SurrealError::Other(_) => "other",
    }
}

/// Emit the once-per-open migration preflight (`phoenix.db.migration.preflight`).
///
/// Field choices: `pending` is the *count* of pending versions
/// (`MigrationStatus::pending` is a `Vec<u32>`); the individual versions
/// are announced by their own apply events, so no list is dumped at INFO.
/// `drift` is the drift's `Display` text when present and an empty string
/// when there is none, so the field is present on every preflight event.
/// The underlying drift still fails the boot immediately after this log.
fn log_migration_preflight(status: &MigrationStatus) {
    let drift = status
        .drift
        .as_ref()
        .map(|drift| drift.to_string())
        .unwrap_or_default();
    tracing::info!(
        database_latest = status.database_latest(),
        binary_latest = status.supported_latest,
        pending = status.pending.len(),
        drift = %drift,
        "phoenix.db.migration.preflight"
    );
}

/// Emit a failed migration apply (`phoenix.db.migration.failed`). Carries only the
/// version and the static error kind â€” never the error payload or DDL. The
/// original error is still returned to the caller unchanged.
fn log_migration_failed(version: u32, error: &SurrealError) {
    tracing::error!(
        version = version,
        error_kind = migration_error_kind(error),
        "phoenix.db.migration.failed"
    );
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

    /// Open an existing datastore without applying migrations or writing
    /// markers. Intended for read-only verification, e.g. re-checking a staged
    /// restore immediately before it is published as the active store.
    pub async fn open_for_verification(config: &SurrealConfig) -> SurrealResult<Self> {
        Self::open_uninitialized(config).await
    }

    /// Inspect the migration ledger without applying anything. Safe on a
    /// database whose schema is older, newer or incompatible with this binary.
    pub async fn migration_status(&self) -> SurrealResult<MigrationStatus> {
        let applied = self.read_applied_migrations().await?;
        let owners = resolve_owner_values();
        let embedded = migrations::all_embedded_migrations(owners.as_config());
        let drift = migrations::verify_applied_migrations(&applied, &embedded).err();
        let remote = matches!(self.endpoint, crate::config::SurrealEndpoint::Remote { .. });
        let applicable: Vec<migrations::Migration> = migrations::migrations(owners.as_config())
            .into_iter()
            .filter(|migration| migration.kind != MigrationKind::ServerPermissions || remote)
            .collect();
        let pending = migrations::pending_migrations(&applied, &applicable)
            .into_iter()
            .map(|migration| migration.version)
            .collect();
        let supported_latest = embedded
            .iter()
            .map(|migration| migration.version)
            .max()
            .unwrap_or(0);
        Ok(MigrationStatus {
            applied,
            supported_latest,
            pending,
            drift,
        })
    }

    async fn read_applied_migrations(&self) -> SurrealResult<Vec<migrations::AppliedMigration>> {
        let rows: Vec<SchemaVersionRecord> = self
            .query("SELECT version, name, checksum FROM schema_version ORDER BY version;")
            .await?;
        let mut applied = Vec::with_capacity(rows.len());
        for row in rows {
            let version = u32::try_from(row.version).map_err(|_| {
                SurrealError::Query(format!(
                    "invalid schema_version row {}: version {} is out of range",
                    row.name, row.version
                ))
            })?;
            applied.push(migrations::AppliedMigration {
                version,
                name: row.name,
                checksum: row.checksum,
            });
        }
        Ok(applied)
    }

    pub(crate) async fn open_uninitialized(config: &SurrealConfig) -> SurrealResult<Self> {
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
            username: config.username.clone(),
            password: config.password.clone(),
            transactions_started: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        })
    }

    /// Open one isolated database on the external SurrealDB test service
    /// named by `PHOENIX_TEST_SURREAL_ENDPOINT`.
    ///
    /// Fails closed when the variable is unset: the pinned client has no
    /// embedded storage engine, so there is no in-memory fallback.
    pub async fn open_isolated() -> SurrealResult<Self> {
        let config = SurrealConfig::isolated_for_tests().map_err(SurrealError::Connect)?;
        Self::open(&config).await
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Logical transaction operations started through this handle (shared by
    /// clones). Used by tests to prove a batched path opens one transaction for
    /// N rows instead of N transactions.
    pub fn transactions_started(&self) -> u64 {
        self.transactions_started
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn endpoint(&self) -> &crate::config::SurrealEndpoint {
        &self.endpoint
    }

    pub async fn create_restore_target(config: &SurrealConfig) -> SurrealResult<Self> {
        use crate::config::SurrealEndpoint;
        match &config.endpoint {
            SurrealEndpoint::Local { path } => Err(SurrealError::Backup(format!(
                "a restore cannot open the local datastore at `{}`: it is served by the \
                 Phoenix CLI-managed SurrealDB server. Restore into a new database on that \
                 server's ws:// endpoint instead",
                path.display()
            ))),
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
                    username: config.username.clone(),
                    password: config.password.clone(),
                    transactions_started: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                })
            }
        }
    }

    /// Export this database to `path` for a backup.
    ///
    /// The pinned client's WebSocket engine does not implement SurrealDB's
    /// export RPC (only HTTP and local engines do), so a remote engine opens a
    /// short-lived HTTP connection to the same server authority. SurrealDB
    /// serves both protocols on one port, so no extra configuration is needed.
    pub async fn export_database(&self, path: &Path) -> SurrealResult<()> {
        let db = self.backup_connection().await?;
        db.export(path)
            .await
            .map_err(|error| SurrealError::Backup(format!("cannot export the database: {error}")))
    }

    /// Import a snapshot produced by [`Self::export_database`].
    pub async fn import_database(&self, path: &Path) -> SurrealResult<()> {
        let db = self.backup_connection().await?;
        db.import(path)
            .await
            .map_err(|error| SurrealError::Backup(format!("cannot import the snapshot: {error}")))
    }

    /// A connection that can carry SurrealDB's export/import RPCs.
    async fn backup_connection(&self) -> SurrealResult<Db> {
        let crate::config::SurrealEndpoint::Remote { url } = &self.endpoint else {
            return Err(SurrealError::Backup(
                "backup requires a remote SurrealDB endpoint; the local datastore is \
                 served by the Phoenix CLI-managed SurrealDB server"
                    .into(),
            ));
        };
        let http = http_endpoint(url)?;
        let db = open_url(&http).await.map_err(|error| {
            SurrealError::Backup(format!("cannot open the HTTP backup connection: {error}"))
        })?;
        if let (Some(username), Some(password)) = (&self.username, &self.password) {
            db.signin(Root {
                username: username.clone(),
                password: password.clone(),
            })
            .await
            .map_err(|error| {
                SurrealError::Backup(format!(
                    "cannot sign in to the HTTP backup connection: {error}"
                ))
            })?;
        }
        db.use_ns(&self.namespace).await.map_err(|error| {
            SurrealError::Backup(format!("cannot select the backup namespace: {error}"))
        })?;
        db.use_db(&self.database).await.map_err(|error| {
            SurrealError::Backup(format!("cannot select the backup database: {error}"))
        })?;
        Ok(db)
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn database(&self) -> &str {
        &self.database
    }

    pub async fn apply_schema(&self) -> SurrealResult<()> {
        if migrations::consolidation_boot_enabled() && legacy_schema_init_enabled() {
            return Err(SurrealError::Query(format!(
                "{} requires the versioned migration runner (checksum verification and the \
                 attestation ledger); disable {} before enabling staged consolidation",
                migrations::CONSOLIDATION_BOOT_ENV,
                LEGACY_SCHEMA_INIT_ENV
            )));
        }
        self.migrate_memory_fact_schemafull().await?;

        if legacy_schema_init_enabled() {
            tracing::warn!(
                "{LEGACY_SCHEMA_INIT_ENV} is set; using the legacy schema bootstrap (no migration tracking)"
            );
            self.apply_legacy_schema().await?;
        } else {
            self.apply_versioned_migrations().await?;
        }

        // TODO(phase4): legacy group-message migration runs in the facade crate.
        let owner = configured_owner();
        match self.owner_scope_repaired_owner().await? {
            Some(previous) if previous == owner => {}
            Some(previous) => {
                tracing::warn!(
                    previous = %previous,
                    configured = %owner,
                    "the configured owner changed since the last boot; repairing owner scope"
                );
                self.repair_owner_scope_from(&previous, &owner).await?;
                self.mark_owner_scope_repaired(&owner).await?;
            }
            None => {
                self.repair_owner_scope(&owner).await?;
                self.mark_owner_scope_repaired(&owner).await?;
            }
        }
        self.repair_memory_defaults().await?;
        if legacy_schema_init_enabled()
            && matches!(self.endpoint, crate::config::SurrealEndpoint::Remote { .. })
        {
            // The migration runner applies the server-permissions file itself;
            // the legacy path keeps the old unconditional re-application.
            self.apply_server_permissions().await?;
        }
        Ok(())
    }

    /// Legacy bootstrap: re-apply every DDL literal on every boot. Kept behind
    /// `PHOENIX_LEGACY_SCHEMA_INIT=1` for one release.
    async fn apply_legacy_schema(&self) -> SurrealResult<()> {
        for statement in schema::all_statements() {
            self.execute_schema_statement(statement).await?;
        }
        Ok(())
    }

    /// Execute one DDL statement, retrying SurrealDB's transient metadata
    /// write conflicts. The retry policy is unchanged from the legacy path.
    async fn execute_schema_statement(&self, statement: &str) -> SurrealResult<()> {
        let mut last_error = String::new();
        for attempt in 0..6 {
            let result = self
                .db
                .query(statement)
                .await
                .map_err(|error| error.to_string())
                .and_then(|response| response.check().map_err(|error| error.to_string()));
            match result {
                Ok(_) => return Ok(()),
                Err(error) => {
                    last_error = error;
                    let lower = last_error.to_ascii_lowercase();
                    let retryable = lower.contains("write conflict")
                        || lower.contains("transaction conflict")
                        || lower.contains("can be retried");
                    if !retryable {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50 * (attempt + 1))).await;
                }
            }
        }
        Err(SurrealError::Query(format!(
            "schema statement failed: {last_error}\n{statement}"
        )))
    }

    /// Apply pending embedded migrations exactly once and record their
    /// versions/checksums. Never drops tables or rewrites records; every DDL
    /// group in the migration files is idempotent (`IF NOT EXISTS` /
    /// `OVERWRITE` definitions only).
    async fn apply_versioned_migrations(&self) -> SurrealResult<()> {
        self.apply_versioned_migrations_with_policy(migrations::consolidation_boot_enabled())
            .await
    }

    /// Versioned boot with the consolidation opt-in supplied as a parameter so
    /// both paths are testable without process-global environment state.
    async fn apply_versioned_migrations_with_policy(
        &self,
        consolidation_enabled: bool,
    ) -> SurrealResult<()> {
        for statement in SCHEMA_VERSION_DDL {
            self.execute_schema_statement(statement).await?;
        }

        // Preflight through `migration_status()` so `phoenix db status` and
        // the boot decision are the same computation, announced once per
        // open with the exact versions. Verification inside it runs against
        // *all* embedded files, including the server-scoped and staged
        // ones, so a recorded version is never reported as unknown and a
        // changed staged file is still fail-closed drift; applying the
        // staged files still requires the explicit opt-in below. The
        // ledger bootstrap above guarantees `schema_version` exists for
        // the status read.
        let status = self.migration_status().await?;
        log_migration_preflight(&status);
        if let Some(drift) = &status.drift {
            return Err(SurrealError::Query(format!(
                "schema migration drift detected: {drift}. Phoenix refuses to start: \
                 migration files are append-only. Restore the original file from version \
                 control or migrate this database from a backup before starting again."
            )));
        }

        // DDL uses the same resolver as `configured_owner()`, so a changed
        // owner.json cannot produce a migration/default mismatch.
        let owners = resolve_owner_values();
        let all = migrations::migrations(owners.as_config());

        let remote = matches!(self.endpoint, crate::config::SurrealEndpoint::Remote { .. });
        let applicable: Vec<migrations::Migration> = all
            .into_iter()
            .filter(|migration| migration.kind != MigrationKind::ServerPermissions || remote)
            .collect();
        let pending = migrations::pending_migrations(&status.applied, &applicable);

        if migrate_on_start_is_validate_only() && !status.applied.is_empty() && !pending.is_empty()
        {
            return Err(SurrealError::Query(format!(
                "the database has {} pending schema migration(s) and {MIGRATE_ON_START_ENV} is \
                 `validate`: run `phoenix db migrate` as an explicit release step, or unset the \
                 variable to migrate on start",
                pending.len()
            )));
        }

        for migration in pending {
            self.apply_migration(migration).await?;
        }

        // The staged files are never part of the unconditional boot set. They
        // run only after the opt-in, after normal migrations and checksum
        // verification, and only with a captured attestation for every touched
        // owner/table.
        if consolidation_enabled {
            self.apply_consolidation_migrations(&status.applied, &owners)
                .await?;
        }
        Ok(())
    }

    /// Execute every DDL group of one migration, then record its version and
    /// checksum only after all groups succeeded. A crash mid-migration leaves
    /// the version unrecorded; re-applying idempotent DDL on the next boot is
    /// safe. Announces `phoenix.db.migration.apply.start` before and
    /// `phoenix.db.migration.apply.finish` (with `duration_ms`) after success; a
    /// failure emits `phoenix.db.migration.failed` and returns the original error.
    async fn apply_migration(&self, migration: &migrations::Migration) -> SurrealResult<()> {
        let started = std::time::Instant::now();
        tracing::info!(
            version = migration.version,
            name = migration.name,
            "phoenix.db.migration.apply.start"
        );
        let result: SurrealResult<()> = async {
            for statement in &migration.statements {
                self.execute_schema_statement(statement).await?;
            }
            let row = SchemaVersionRow {
                version: i64::from(migration.version),
                name: migration.name.to_string(),
                checksum: migration.checksum.clone(),
                applied_at: epoch_millis_string(),
            };
            let _: Option<SchemaVersionRow> = self
                .db
                .upsert(record_id("schema_version", migration.version.to_string()))
                .content(row)
                .await
                .map_err(|error| {
                    SurrealError::Query(format!(
                        "cannot record schema migration {}: {error}",
                        migration.name
                    ))
                })?;
            Ok(())
        }
        .await;
        match result {
            Ok(()) => {
                tracing::info!(
                    version = migration.version,
                    name = migration.name,
                    duration_ms = started.elapsed().as_millis() as u64,
                    "phoenix.db.migration.apply.finish"
                );
                Ok(())
            }
            Err(error) => {
                log_migration_failed(migration.version, &error);
                Err(error)
            }
        }
    }

    /// Apply the staged 0026-0029 files behind the explicit boot opt-in.
    ///
    /// 0026 creates the `migration_attestation` ledger and the assertion
    /// function. Its first DDL group is preflighted (without recording a
    /// version) when needed, so every (version, table, owner) pair in
    /// `CONSOLIDATION_ATTESTATION_TARGETS` can be asserted *before* any staged
    /// migration is applied. A missing or ambiguous capture aborts with a
    /// structured error; nothing is skipped or recorded on that path.
    async fn apply_consolidation_migrations(
        &self,
        applied: &[migrations::AppliedMigration],
        owners: &ResolvedOwners,
    ) -> SurrealResult<()> {
        let embedded = migrations::consolidation_migrations(owners.as_config());
        // Only staged rows belong in this set; the server-permissions row (99)
        // and base rows are verified against the full set by the caller.
        let staged_applied: Vec<migrations::AppliedMigration> = applied
            .iter()
            .filter(|row| (26..=29).contains(&row.version))
            .cloned()
            .collect();
        if let Err(drift) = migrations::verify_applied_migrations(&staged_applied, &embedded) {
            return Err(SurrealError::Query(format!(
                "staged consolidation migration drift detected: {drift}. \
                 Phoenix refuses to start: consolidation files are append-only and checksums \
                 are never skipped."
            )));
        }

        let pending = migrations::pending_migrations(&staged_applied, &embedded);
        if pending.is_empty() {
            return Ok(());
        }

        // The precondition function lives in 0026's first group. Preflight
        // only that idempotent DDL (never record the version here) when the
        // ledger is still missing, so assertions can run before any staged
        // migration is applied.
        if let Some(bootstrap) = pending.iter().find(|migration| migration.version == 26) {
            for statement in bootstrap.statements.iter().take(1) {
                self.execute_schema_statement(statement).await?;
            }
        }

        for (version, tables) in migrations::CONSOLIDATION_ATTESTATION_TARGETS {
            for table in *tables {
                for owner in [&owners.local_owner_scope, &owners.legacy_owner] {
                    self.assert_migration_attestation(*version, table, owner)
                        .await?;
                }
            }
        }

        for migration in pending {
            self.apply_migration(migration).await?;
        }
        Ok(())
    }

    /// Precondition for a staged data migration: exactly one `(version,
    /// table, owner)` capture must exist in `migration_attestation`.
    ///
    /// The ledger is queried directly instead of through the helper function
    /// defined by 0026: the preflight only executes 0026's idempotent ledger
    /// group (the function lives in a later group), so the check must not
    /// depend on that function already being defined. A missing or ambiguous
    /// capture becomes a structured error, never a successful no-op.
    async fn assert_migration_attestation(
        &self,
        version: u32,
        table: &str,
        owner: &str,
    ) -> SurrealResult<()> {
        let failure = |code: &str, reason: &str| {
            SurrealError::Query(format!(
                "consolidation attestation precondition failed: code={code} \
                 version={version} table={table} owner={owner} error={reason}. \
                 Phoenix refuses to apply the staged consolidation migration: capture a full \
                 (rows_before, checksum_before) attestation for every touched table and owner first."
            ))
        };
        let rows: Vec<serde_json::Value> = self
            .query_with(
                "SELECT id FROM migration_attestation WHERE version = $version AND \
                 table_name = $table AND owner_id = $owner;",
                vec![
                    ("version", value(i64::from(version))),
                    ("table", value(table.to_string())),
                    ("owner", value(owner.to_string())),
                ],
            )
            .await
            .map_err(|error| {
                failure(
                    "CONSOLIDATION_ATTESTATION_MISSING",
                    &format!("cannot read the attestation ledger: {error}"),
                )
            })?;
        match rows.len() {
            1 => Ok(()),
            0 => Err(failure(
                "CONSOLIDATION_ATTESTATION_MISSING",
                "no attestation was captured",
            )),
            _ => Err(failure(
                "CONSOLIDATION_ATTESTATION_AMBIGUOUS",
                "more than one attestation was captured",
            )),
        }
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

    /// Repair the historical `local` owner label to the configured owner.
    pub async fn repair_owner_scope(&self, configured_owner: &str) -> SurrealResult<()> {
        const LEGACY_LABEL: &str = "local";

        let existing = self.table_names().await?;

        for (table, columns) in schema::owner_scoped_keys() {
            if columns.is_empty() || !existing.iter().any(|name| name == &table) {
                continue;
            }
            self.resolve_owner_duplicates(&table, &columns, LEGACY_LABEL, configured_owner)
                .await?;
        }

        for table in schema::owner_scoped_tables() {
            if !existing.iter().any(|name| name == &table) {
                continue;
            }
            let statement =
                format!("UPDATE {table} SET owner_id = $owner WHERE owner_id = $legacy;");
            self.execute_with(
                &statement,
                vec![
                    ("owner", value(configured_owner)),
                    ("legacy", value(LEGACY_LABEL)),
                ],
            )
            .await?;
        }
        Ok(())
    }

    /// Repair rows written under a previously configured owner after
    /// `owner.json` (or its env override) changed. Both the key-bearing and
    /// plain owner-scoped tables are rewritten so reads scoped to the new
    /// owner see the data again.
    async fn repair_owner_scope_from(&self, previous: &str, current: &str) -> SurrealResult<()> {
        if previous.trim().is_empty() || previous == current {
            return Ok(());
        }
        let existing = self.table_names().await?;
        let mut tables = schema::owner_scoped_tables();
        for (table, _) in schema::owner_scoped_keys() {
            tables.push(table);
        }
        for table in tables {
            if !existing.iter().any(|name| name == &table) {
                continue;
            }
            let statement =
                format!("UPDATE {table} SET owner_id = $current WHERE owner_id = $previous;");
            self.execute_with(
                &statement,
                vec![("current", value(current)), ("previous", value(previous))],
            )
            .await?;
        }
        Ok(())
    }

    /// Owner recorded by the last successful repair. `None` means the marker
    /// has never been written (fresh database).
    async fn owner_scope_repaired_owner(&self) -> SurrealResult<Option<String>> {
        let row: Option<EngineMarker> = self
            .db
            .select(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "owner_scope",
            ))
            .await
            .map_err(|error| SurrealError::Query(format!("cannot read the marker: {error}")))?;
        Ok(row
            .and_then(|row| row.value)
            .filter(|value| !value.trim().is_empty()))
    }

    async fn mark_owner_scope_repaired(&self, configured_owner: &str) -> SurrealResult<()> {
        let _: Option<EngineMarker> = self
            .db
            .upsert(surrealdb::types::RecordId::new(
                schema::META_TABLE,
                "owner_scope",
            ))
            .content(EngineMarker {
                key: "owner_scope".to_string(),
                value: Some(configured_owner.to_string()),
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
            surrealdb::types::Value::Object(tables) => {
                tables.clone().into_iter().map(|(name, _)| name).collect()
            }
            _ => Vec::new(),
        })
    }

    async fn resolve_owner_duplicates(
        &self,
        table: &str,
        columns: &[String],
        legacy: &str,
        configured_owner: &str,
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
                vec![("owner", value(configured_owner))],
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
                (configured_owner.to_string(), row_key(other, &logical))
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

    /// Remove a database from the selected namespace after validating its
    /// identifier. Used to clean up temporary remote databases created by
    /// short-lived CLI runs.
    pub async fn remove_database(&self, database: &str) -> SurrealResult<()> {
        if database.is_empty()
            || database.len() > 128
            || !database
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        {
            return Err(SurrealError::Query(
                "database names must contain 1..128 letters, digits, underscores or hyphens".into(),
            ));
        }
        self.db
            .query(format!("REMOVE DATABASE `{database}`;"))
            .await
            .map_err(|error| SurrealError::Query(format!("cannot remove database: {error}")))?
            .check()
            .map_err(|error| SurrealError::Query(format!("cannot remove database: {error}")))?;
        Ok(())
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
        for stmt in migrations::server_permissions_statements() {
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
        self.transactions_started
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let client: Db = (*self.db).clone();
        // `body` is FnOnce, so it runs exactly once. Bounded retry with jitter
        // covers `begin` conflicts only; `commit` consumes the transaction and
        // cannot be replayed. Callers that need commit conflicts retried must
        // use `transaction_with_retry`, which takes a body factory.
        let mut attempt = 1;
        let mut transaction = loop {
            // `begin` consumes the handle; clone per attempt so retry is possible.
            match client.clone().begin().await {
                Ok(transaction) => break transaction,
                Err(error) => {
                    if !is_retryable_conflict(&error.to_string())
                        || attempt >= MAX_CONFLICT_ATTEMPTS
                    {
                        return Err(SurrealError::Transaction(format!(
                            "cannot begin after {attempt} attempt(s): {error}"
                        )));
                    }
                    tokio::time::sleep(conflict_retry_delay(attempt)).await;
                    attempt += 1;
                }
            }
        };
        match body(&mut transaction).await {
            Ok(value) => {
                // Commit consumes the transaction; a conflict cannot be
                // replayed without re-running `body`, so report it honestly.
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

    /// Run a transaction with bounded retry at *both* conflict points.
    ///
    /// `make_body` is a factory because `commit` consumes the transaction: a
    /// retry must begin a fresh transaction and re-run the body. Only errors
    /// classified as retryable conflicts are retried; validation errors (bad
    /// statements, type/constraint failures) are returned immediately so a
    /// deterministic failure is never replayed.
    pub async fn transaction_with_retry<F, B, T>(&self, make_body: F) -> SurrealResult<T>
    where
        F: Fn() -> B,
        B: for<'a> FnOnce(
                &'a mut surrealdb::method::Transaction<surrealdb::engine::any::Any>,
            ) -> std::pin::Pin<
                Box<dyn std::future::Future<Output = SurrealResult<T>> + Send + 'a>,
            > + Send,
    {
        self.transactions_started
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let client: Db = (*self.db).clone();
        let mut attempt = 1;
        loop {
            let mut transaction = match client.clone().begin().await {
                Ok(transaction) => transaction,
                Err(error) => {
                    if !is_retryable_conflict(&error.to_string())
                        || attempt >= MAX_CONFLICT_ATTEMPTS
                    {
                        return Err(SurrealError::Transaction(format!(
                            "cannot begin after {attempt} attempt(s): {error}"
                        )));
                    }
                    tokio::time::sleep(conflict_retry_delay(attempt)).await;
                    attempt += 1;
                    continue;
                }
            };
            let body = make_body();
            match body(&mut transaction).await {
                Ok(value) => match transaction.commit().await {
                    Ok(_) => return Ok(value),
                    Err(error) => {
                        if !is_retryable_conflict(&error.to_string())
                            || attempt >= MAX_CONFLICT_ATTEMPTS
                        {
                            return Err(SurrealError::Transaction(format!(
                                "cannot commit after {attempt} attempt(s): {error}"
                            )));
                        }
                        tokio::time::sleep(conflict_retry_delay(attempt)).await;
                        attempt += 1;
                    }
                },
                Err(error) => {
                    let _ = transaction.cancel().await;
                    return Err(error);
                }
            }
        }
    }

    /// Establish a durable recovery point in SurrealDB.
    ///
    /// SurrealDB has no SQLite-style WAL checkpoint statement: its storage
    /// engine owns the WAL. This operation writes a monotonically increasing
    /// checkpoint record inside a committed SurrealQL transaction, which
    /// forces all earlier writes in this session to be committed and leaves
    /// an auditable barrier. Callers must describe it accurately â€” it does
    /// not truncate a WAL file.
    pub async fn checkpoint(&self) -> SurrealResult<CheckpointReport> {
        let id = surrealdb::types::RecordId::new("engine_checkpoint", "last");
        let at = epoch_millis_string();
        let row: CheckpointRow = self
            .transaction_with_retry(move || {
                let id = id.clone();
                let at = at.clone();
                move |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("UPSERT $id SET key = 'last', sequence = IF sequence = NONE THEN 1 ELSE sequence + 1 END, checkpointed_at = $at RETURN AFTER;")
                            .bind(("id", value(id.clone())))
                            .bind(("at", value(at.clone())))
                            .await
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot write the checkpoint record: {error}"))
                            })?
                            .check()
                            .map_err(|error| {
                                SurrealError::Query(format!("cannot write the checkpoint record: {error}"))
                            })?;
                        let rows: Vec<CheckpointRow> = response.take(0).map_err(|error| {
                            SurrealError::Query(format!("cannot decode the checkpoint record: {error}"))
                        })?;
                        rows.into_iter().next().ok_or_else(|| {
                            SurrealError::Record("checkpoint write returned no record".into())
                        })
                    })
                }
            })
            .await?;
        Ok(CheckpointReport {
            sequence: row.sequence,
            checkpointed_at: row.checkpointed_at,
            engine_managed_wal: true,
        })
    }

    /// Delete expired rows from the high-volume append-only tables.
    ///
    /// Bounded per table (`max_per_table`) so a single recovery pass cannot
    /// balloon memory or hold one transaction for hours. Owner-scoped and
    /// backed by the `(owner_id, created_at)` indexes from migration 0024.
    pub async fn prune_expired(
        &self,
        owner_id: &str,
        policy: RetentionPolicy,
        max_per_table: usize,
    ) -> SurrealResult<PruneReport> {
        let event_window = format!("{}d", policy.event_days);
        let message_window = format!("{}d", policy.message_days);
        let limit = max_per_table.clamp(1, 100_000) as i64;
        let mut report = PruneReport::default();
        for (table, window) in [
            ("message", message_window.as_str()),
            ("agent_message", message_window.as_str()),
            ("audit_event", event_window.as_str()),
            ("usage_record", event_window.as_str()),
            ("run_event", event_window.as_str()),
            ("task_event", event_window.as_str()),
            ("workforce_event", event_window.as_str()),
            ("ops_notification", event_window.as_str()),
        ] {
            // `window` is generated from a u64, so it cannot inject SQL.
            // SurrealDB does not accept LIMIT directly on DELETE, so the
            // bounded set is selected first and deleted by record id.
            let statement = format!(
                "DELETE (SELECT id FROM {table} WHERE owner_id = $owner AND created_at < time::now() - {window} LIMIT $limit) RETURN BEFORE;"
            );
            let rows: Vec<serde_json::Value> = self
                .query_with(
                    &statement,
                    vec![("owner", value(owner_id)), ("limit", value(limit))],
                )
                .await?;
            report.deleted.push((table.to_string(), rows.len()));
        }
        Ok(report)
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
        self.health_check_with_timeout(std::time::Duration::from_millis(HEALTH_CHECK_TIMEOUT_MS))
            .await
    }

    async fn health_check_with_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> phoenix_core::Result<()> {
        match tokio::time::timeout(timeout, SurrealEngine::health_check(self)).await {
            Ok(result) => {
                result.map_err(|error| phoenix_core::PhoenixError::Storage(error.to_string()))
            }
            Err(elapsed) => Err(phoenix_core::PhoenixError::Storage(format!(
                "database health check timed out after {}ms: {elapsed}",
                timeout.as_millis()
            ))),
        }
    }
}

#[derive(surrealdb::types::SurrealValue)]
struct EngineMarker {
    key: String,
    value: Option<String>,
}

/// A datastore directory is owned by the Phoenix CLI-managed SurrealDB
/// server. The client connects to that server over `ws://`; it never opens
/// the directory itself (the pinned client has no embedded storage engine).
fn reject_local_client(endpoint: &crate::config::SurrealEndpoint) -> SurrealResult<()> {
    match endpoint {
        crate::config::SurrealEndpoint::Local { path } => Err(SurrealError::Connect(format!(
            "the datastore at `{}` is served by the Phoenix CLI-managed SurrealDB server; \
             connect to its ws:// endpoint instead of opening the directory directly",
            path.display()
        ))),
        crate::config::SurrealEndpoint::Remote { .. } => Ok(()),
    }
}

async fn connect(endpoint: &crate::config::SurrealEndpoint) -> SurrealResult<Db> {
    reject_local_client(endpoint)?;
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
    reject_local_client(endpoint)?;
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
    open_url(&endpoint.as_url()).await
}

async fn open_url(url: &str) -> Result<Db, surrealdb::Error> {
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

    connect((url.to_string(), opt_config)).await
}

/// The HTTP(S) form of a WebSocket SurrealDB endpoint. SurrealDB serves both
/// protocols on the same authority, and only the HTTP engine implements the
/// export/import RPCs the backup transfer needs.
fn http_endpoint(url: &str) -> SurrealResult<String> {
    let mut parsed = url::Url::parse(url).map_err(|error| {
        SurrealError::Backup(format!(
            "the SurrealDB endpoint `{url}` is not a valid URL: {error}"
        ))
    })?;
    let scheme = match parsed.scheme() {
        "ws" => "http",
        "wss" => "https",
        other => {
            return Err(SurrealError::Backup(format!(
                "backup requires a ws:// or wss:// SurrealDB endpoint, not `{other}://`"
            )))
        }
    };
    parsed.set_scheme(scheme).map_err(|()| {
        SurrealError::Backup(format!("cannot map the SurrealDB endpoint `{url}` to HTTP"))
    })?;
    Ok(parsed.to_string())
}

fn retry_delay(attempt: u32) -> std::time::Duration {
    let exponential = OPEN_RETRY_BASE_MS.saturating_mul(1u64 << (attempt - 1).min(6));
    std::time::Duration::from_millis(exponential.min(OPEN_RETRY_MAX_MS))
}

const MAX_CONFLICT_ATTEMPTS: u32 = 4;

fn is_retryable_conflict(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "write conflict",
        "transaction conflict",
        "can be retried",
        "concurrent transaction",
        "too many concurrent",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn conflict_retry_delay(attempt: u32) -> std::time::Duration {
    let exponential = 20u64.saturating_mul(1u64 << (attempt - 1).min(4));
    // Jitter from the monotonic clock keeps concurrent writers from retrying
    // in lockstep. No RNG dependency and no shared state.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64;
    let jitter = nanos % 25;
    std::time::Duration::from_millis(exponential.min(400) + jitter)
}

fn is_retryable(endpoint: &crate::config::SurrealEndpoint, message: &str) -> bool {
    match endpoint {
        crate::config::SurrealEndpoint::Local { .. } => is_lock_contention(message),
        crate::config::SurrealEndpoint::Remote { .. } => is_unreachable(message),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_policy_has_finite_defaults() {
        let policy = RetentionPolicy::default();
        assert!(policy.event_days > 0 && policy.message_days >= policy.event_days);
    }

    #[test]
    fn backup_transfer_maps_the_websocket_endpoint_to_http() {
        assert_eq!(
            http_endpoint("ws://127.0.0.1:8000").expect("ws maps to http"),
            "http://127.0.0.1:8000/"
        );
        assert_eq!(
            http_endpoint("wss://database.example").expect("wss maps to https"),
            "https://database.example/"
        );
        assert!(http_endpoint("surrealkv:///tmp/db").is_err());
    }

    #[test]
    fn the_engine_has_one_owner_resolver_for_ddl_and_runtime() {
        let resolved = resolve_owner_values();
        assert_eq!(
            configured_owner(),
            resolved.local_owner_scope,
            "the re-exported public name must delegate to the resolver used by migrations"
        );
        assert_ne!(
            resolved.local_owner_scope, resolved.legacy_owner,
            "the resolver must reject or replace a degenerate owner pair"
        );
    }

    #[tokio::test]
    async fn checkpoint_writes_a_monotonic_durable_record() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("the isolated engine opens and applies every migration");
        let first = engine.checkpoint().await.expect("first checkpoint");
        let second = engine.checkpoint().await.expect("second checkpoint");
        assert_eq!(second.sequence, first.sequence + 1);
        assert!(second.engine_managed_wal);
        assert!(engine.health_check().await.is_ok());
    }

    #[tokio::test]
    async fn prune_expired_is_owner_scoped_and_bounded() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let report = engine
            .prune_expired("owner-a", RetentionPolicy::default(), 10)
            .await
            .expect("prune succeeds on an empty schema");
        assert_eq!(report.deleted.len(), 8);
        assert!(report.deleted.iter().all(|(_, count)| *count == 0));
    }

    #[derive(Debug, surrealdb::types::SurrealValue)]
    struct OwnerCount {
        owner_id: String,
        total: i64,
    }

    #[derive(Debug, surrealdb::types::SurrealValue)]
    struct Total {
        total: i64,
    }

    /// Semantic prune coverage: with real rows, only the requested owner's
    /// expired rows go, the delete is bounded by `max_per_table`, and fresh
    /// rows and other owners are untouched.
    #[tokio::test]
    async fn prune_expired_deletes_only_the_owners_expired_rows_up_to_the_limit() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        // Two owners with expired rows and one fresh row for owner-a. The age
        // is a literal SurrealQL expression chosen here, never input.
        for (id, owner, age) in [
            ("prune-a-expired-1", "owner-a", "time::now() - 2d"),
            ("prune-a-expired-2", "owner-a", "time::now() - 2d"),
            ("prune-a-expired-3", "owner-a", "time::now() - 2d"),
            ("prune-a-fresh", "owner-a", "time::now() + 1d"),
            ("prune-b-expired-1", "owner-b", "time::now() - 2d"),
            ("prune-b-expired-2", "owner-b", "time::now() - 2d"),
        ] {
            engine
                .execute_with(
                    &format!(
                        "CREATE type::record('message', $id) SET record_id = $id, \
                         owner_id = $owner, \
                         thread_id = type::record('thread', 'prune-thread'), \
                         role = 'user', parts = 'prune probe', created_at = {age};"
                    ),
                    vec![
                        ("id", value(id.to_string())),
                        ("owner", value(owner.to_string())),
                    ],
                )
                .await
                .expect("seed message row");
        }

        let report = engine
            .prune_expired(
                "owner-a",
                RetentionPolicy {
                    event_days: 0,
                    message_days: 0,
                },
                2,
            )
            .await
            .expect("prune succeeds on a seeded schema");
        assert_eq!(report.deleted.len(), 8, "every pruned table is reported");
        let deleted = |table: &str| {
            report
                .deleted
                .iter()
                .find(|(name, _)| name == table)
                .map(|(_, count)| *count)
        };
        assert_eq!(
            deleted("message"),
            Some(2),
            "the delete stops at max_per_table and the report counts it"
        );
        assert!(
            report
                .deleted
                .iter()
                .all(|(table, count)| table == "message" || *count == 0),
            "no other table had rows to prune"
        );

        let counts: Vec<OwnerCount> = engine
            .query(
                "SELECT owner_id, count() AS total FROM message \
                 GROUP BY owner_id ORDER BY owner_id;",
            )
            .await
            .expect("message rows are readable");
        let total = |owner: &str| {
            counts
                .iter()
                .find(|row| row.owner_id == owner)
                .map(|row| row.total)
        };
        assert_eq!(
            total("owner-a"),
            Some(2),
            "one expired row (limit) plus the fresh row remain"
        );
        assert_eq!(
            total("owner-b"),
            Some(2),
            "another owner's expired rows are untouched"
        );

        let expired: Vec<Total> = engine
            .query(
                "SELECT count() AS total FROM message \
                 WHERE owner_id = 'owner-a' AND created_at < time::now() GROUP ALL;",
            )
            .await
            .expect("expired rows are countable");
        assert_eq!(
            expired.first().map(|row| row.total),
            Some(1),
            "exactly the rows beyond the limit remain expired"
        );
    }

    #[test]
    fn conflict_classification_excludes_validation_errors() {
        assert!(is_retryable_conflict("Write conflict: can be retried"));
        assert!(is_retryable_conflict("Transaction conflict"));
        assert!(is_retryable_conflict("too many concurrent transactions"));
        assert!(!is_retryable_conflict(
            "Found field 'x' with incorrect type"
        ));
        assert!(!is_retryable_conflict(
            "There was a problem with the database"
        ));
        assert!(!is_retryable_conflict("syntax error"));
    }

    #[tokio::test]
    async fn transaction_with_retry_commits_and_never_replays_validation_errors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let engine = SurrealEngine::open_isolated().await.expect("engine opens");

        let attempts = Arc::new(AtomicUsize::new(0));
        let counter = attempts.clone();
        let value: i64 = engine
            .transaction_with_retry(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                |transaction| {
                    Box::pin(async move {
                        let mut response = transaction
                            .query("RETURN 7;")
                            .await
                            .map_err(|error| SurrealError::Query(error.to_string()))?
                            .check()
                            .map_err(|error| SurrealError::Query(error.to_string()))?;
                        response
                            .take::<Vec<i64>>(0)
                            .map_err(|error| SurrealError::Record(error.to_string()))?
                            .into_iter()
                            .next()
                            .ok_or_else(|| SurrealError::Record("no value returned".into()))
                    })
                }
            })
            .await
            .expect("retryable transaction commits");
        assert_eq!(value, 7);
        assert_eq!(attempts.load(Ordering::SeqCst), 1);

        let failed_attempts = Arc::new(AtomicUsize::new(0));
        let counter = failed_attempts.clone();
        let error = engine
            .transaction_with_retry(move || {
                counter.fetch_add(1, Ordering::SeqCst);
                |_transaction| {
                    Box::pin(async move {
                        Err::<(), SurrealError>(SurrealError::Query(
                            "deliberate validation error".into(),
                        ))
                    })
                }
            })
            .await
            .expect_err("validation errors are returned");
        assert!(
            error.to_string().contains("deliberate validation error"),
            "{error}"
        );
        assert_eq!(
            failed_attempts.load(Ordering::SeqCst),
            1,
            "a deterministic validation error must never be retried"
        );
    }

    fn isolated_config() -> SurrealConfig {
        SurrealConfig::isolated_for_tests()
            .expect("the isolated external SurrealDB test store is configured")
    }

    #[derive(Debug, surrealdb::types::SurrealValue)]
    struct VersionRow {
        version: i64,
    }

    async fn staged_versions(engine: &SurrealEngine) -> Vec<i64> {
        let staged: std::collections::HashSet<i64> =
            migrations::consolidation_migrations(OwnerConfig::defaults())
                .iter()
                .map(|migration| i64::from(migration.version))
                .collect();
        engine
            .query::<VersionRow>("SELECT version FROM schema_version ORDER BY version;")
            .await
            .expect("schema_version is readable")
            .into_iter()
            .map(|row| row.version)
            .filter(|version| staged.contains(version))
            .collect()
    }

    #[tokio::test]
    async fn staged_consolidation_migrations_are_not_applied_by_default() {
        let engine = SurrealEngine::open_uninitialized(&isolated_config())
            .await
            .expect("engine opens without applying a schema");
        engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect("normal migrations apply with the consolidation opt-in off");

        let tables = engine.table_names().await.expect("schema is readable");
        assert!(
            !tables.iter().any(|table| table == "migration_attestation"),
            "the staged attestation ledger must not exist without the opt-in"
        );
        assert!(staged_versions(&engine).await.is_empty());

        // A recorded staged row with a changed checksum is drift even when the
        // opt-in is off: verification recognises the version and fails closed.
        let staged = migrations::consolidation_migrations(OwnerConfig::defaults());
        let _: Option<SchemaVersionRow> = engine
            .db()
            .upsert(record_id("schema_version", staged[0].version.to_string()))
            .content(SchemaVersionRow {
                version: i64::from(staged[0].version),
                name: staged[0].name.to_string(),
                checksum: "deadbeef".into(),
                applied_at: epoch_millis_string(),
            })
            .await
            .expect("a staged row can be recorded");
        let error = engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect_err("changed staged checksums are never skipped");
        assert!(
            error.to_string().contains("drift detected"),
            "unexpected error: {error}"
        );
    }

    #[tokio::test]
    async fn staged_consolidation_migrations_abort_without_attestations() {
        let engine = SurrealEngine::open_uninitialized(&isolated_config())
            .await
            .expect("engine opens without applying a schema");
        engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect("normal migrations apply");

        let error = engine
            .apply_versioned_migrations_with_policy(true)
            .await
            .expect_err("the staged files require a captured attestation");
        let message = error.to_string();
        assert!(
            message.contains("code=CONSOLIDATION_ATTESTATION_MISSING"),
            "unexpected error: {message}"
        );
        assert!(message.contains("version=26") && message.contains("table=phoenix_project"));
        assert!(message.contains("owner="));
        // The 0026 ledger DDL is preflighted, but no staged version may be
        // recorded before every precondition succeeds.
        assert!(
            staged_versions(&engine).await.is_empty(),
            "a staged migration was recorded without attestation"
        );
    }

    #[tokio::test]
    async fn staged_consolidation_migrations_apply_after_attestation() {
        let engine = SurrealEngine::open_uninitialized(&isolated_config())
            .await
            .expect("engine opens without applying a schema");
        engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect("normal migrations apply");

        let owners = resolve_owner_values();
        let staged = migrations::consolidation_migrations(OwnerConfig::defaults());
        // Create the ledger with the exact DDL group embedded from 0026 so the
        // capture below follows the same schema the real migration defines.
        engine
            .execute(&staged[0].statements[0])
            .await
            .expect("the attestation ledger DDL is idempotent");
        let checksum = "a".repeat(64);
        for (version, tables) in migrations::CONSOLIDATION_ATTESTATION_TARGETS {
            for table in *tables {
                for owner in [&owners.local_owner_scope, &owners.legacy_owner] {
                    engine
                        .execute_with(
                            "CREATE migration_attestation SET version = $version, \
                             table_name = $table, owner_id = $owner, rows_before = 0, \
                             checksum_before = $checksum;",
                            vec![
                                ("version", value(i64::from(*version))),
                                ("table", value((*table).to_string())),
                                ("owner", value(owner.to_string())),
                                ("checksum", value(checksum.clone())),
                            ],
                        )
                        .await
                        .expect("attestation capture is written");
                }
            }
        }

        engine
            .apply_versioned_migrations_with_policy(true)
            .await
            .expect("staged migrations apply after every attestation is captured");

        let rows: Vec<SchemaVersionRow> = engine
            .query("SELECT version, name, checksum, applied_at FROM schema_version WHERE version >= 26 ORDER BY version;")
            .await
            .expect("schema_version is readable");
        assert_eq!(rows.len(), staged.len());
        for (row, migration) in rows.iter().zip(staged.iter()) {
            assert_eq!(row.version, i64::from(migration.version));
            assert_eq!(row.name, migration.name);
            assert_eq!(row.checksum, migration.checksum);
        }
        engine
            .execute_with(
                "RETURN fn::phoenix::assert_migration_attestation($version, $table, $owner);",
                vec![
                    ("version", value(26i64)),
                    ("table", value("phoenix_project".to_string())),
                    ("owner", value(owners.local_owner_scope.clone())),
                ],
            )
            .await
            .expect("the 0026 precondition function exists and finds the capture");

        // Turning the opt-in back off verifies the recorded staged rows but
        // never silently skips or rewrites them.
        engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect("staged rows verify with the opt-in off");
        assert_eq!(staged_versions(&engine).await.len(), staged.len());
    }

    /// One tracing event captured by [`MigrationEventCapture`]: its level
    /// and stringified fields (the `message` field carries the event name).
    #[derive(Clone, Debug)]
    struct CapturedMigrationEvent {
        level: String,
        fields: std::collections::BTreeMap<String, String>,
    }

    impl CapturedMigrationEvent {
        fn message(&self) -> Option<&str> {
            self.fields.get("message").map(String::as_str)
        }

        fn field(&self, name: &str) -> Option<&str> {
            self.fields.get(name).map(String::as_str)
        }
    }

    /// Visitor that stringifies every recorded field (mirrors the
    /// phoenix-api `SpanCapture` / serve.rs `StartupEventCapture`
    /// precedents): plain strings via `record_str`, `%`-formatted and
    /// numeric values via `record_debug`.
    struct MigrationFieldCapture<'a>(&'a mut std::collections::BTreeMap<String, String>);

    impl tracing::field::Visit for MigrationFieldCapture<'_> {
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            self.0.insert(field.name().to_string(), value.to_string());
        }

        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0
                .insert(field.name().to_string(), format!("{value:?}"));
        }
    }

    #[derive(Default)]
    struct MigrationEventCaptureInner {
        events: std::sync::Mutex<Vec<CapturedMigrationEvent>>,
    }

    /// Minimal in-memory `tracing` subscriber capturing events only, so
    /// migration log events can be asserted on without a subscriber
    /// dependency (this crate does not depend on `tracing-subscriber`).
    /// Installed once as the global default (a test binary allows only
    /// one); events from sibling tests are captured too and filtered by
    /// message, with distinctive field values where exact matching matters.
    #[derive(Clone, Default)]
    struct MigrationEventCapture {
        inner: std::sync::Arc<MigrationEventCaptureInner>,
    }

    static NEXT_MIGRATION_EVENT_SPAN_ID: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);
    static MIGRATION_EVENT_CAPTURE: std::sync::OnceLock<MigrationEventCapture> =
        std::sync::OnceLock::new();

    impl MigrationEventCapture {
        fn install() -> Self {
            let capture = MIGRATION_EVENT_CAPTURE.get_or_init(MigrationEventCapture::default);
            // Only the first install wins; this module installs no other
            // subscriber and this test runs once per binary.
            let _ = tracing::subscriber::set_global_default(capture.clone());
            // Sibling tests may have evaluated tracing callsites before
            // this subscriber existed; force interest to re-evaluate.
            tracing::callsite::rebuild_interest_cache();
            capture.clone()
        }

        fn events(&self) -> Vec<CapturedMigrationEvent> {
            self.inner.events.lock().unwrap().clone()
        }
    }

    impl tracing::Subscriber for MigrationEventCapture {
        fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
            *metadata.level() <= tracing::Level::INFO
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(
                NEXT_MIGRATION_EVENT_SPAN_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(
            &self,
            _span: &tracing::span::Id,
            _follows_from: &tracing::span::Id,
        ) {
        }

        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = std::collections::BTreeMap::new();
            event.record(&mut MigrationFieldCapture(&mut fields));
            self.inner
                .events
                .lock()
                .unwrap()
                .push(CapturedMigrationEvent {
                    level: event.metadata().level().to_string(),
                    fields,
                });
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}

        fn try_close(&self, _id: tracing::span::Id) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_pending_migration_is_announced_before_it_is_applied() {
        let capture = MigrationEventCapture::install();
        let engine = SurrealEngine::open_uninitialized(&isolated_config())
            .await
            .expect("engine opens without applying a schema");

        // Expected fresh-database preflight values, computed with the same
        // pure helpers the boot path uses. The isolated endpoint is remote,
        // so server-permissions migrations are applicable too.
        let owners = resolve_owner_values();
        let expected_pending = migrations::migrations(owners.as_config()).len().to_string();
        let expected_binary_latest = migrations::all_embedded_migrations(owners.as_config())
            .iter()
            .map(|migration| migration.version)
            .max()
            .unwrap_or(0)
            .to_string();

        let baseline = capture.events().len();
        engine
            .apply_versioned_migrations_with_policy(false)
            .await
            .expect("normal migrations apply on a fresh database");
        let events = capture.events();
        let fresh = &events[baseline..];

        // The capture is process-global, so sibling tests' fresh engines
        // interleave identical events after the baseline; assertions anchor
        // on this run's fresh-database preflight values and on the first
        // apply start/finish pair (matched by version) after it. This run's
        // own complete sequence is always present after a successful apply,
        // and no sequence at all is present when the events do not exist.
        let preflight_index = fresh
            .iter()
            .position(|event| {
                event.message() == Some("phoenix.db.migration.preflight")
                    && event.field("database_latest") == Some("0")
                    && event.field("pending") == Some(expected_pending.as_str())
            })
            .expect("the fresh database is announced by a preflight event");
        let preflight = &fresh[preflight_index];
        assert_eq!(preflight.level, "INFO");
        assert_eq!(
            preflight.field("binary_latest"),
            Some(expected_binary_latest.as_str())
        );
        assert_eq!(
            preflight.field("drift"),
            Some(""),
            "no drift on a fresh database"
        );

        let (offset, start) = fresh[preflight_index..]
            .iter()
            .enumerate()
            .find(|(_, event)| event.message() == Some("phoenix.db.migration.apply.start"))
            .expect("a pending migration is announced before it is applied");
        let start_index = preflight_index + offset;
        assert_eq!(start.level, "INFO");
        let version = start
            .field("version")
            .expect("apply start carries a version");
        assert!(start.field("name").is_some_and(|name| !name.is_empty()));

        let finish = fresh[start_index..]
            .iter()
            .find(|event| {
                event.message() == Some("phoenix.db.migration.apply.finish")
                    && event.field("version") == Some(version)
            })
            .expect("the announced migration finishes after its start");
        assert_eq!(finish.level, "INFO");
        assert!(finish.field("name").is_some_and(|name| !name.is_empty()));
        assert!(
            finish
                .field("duration_ms")
                .and_then(|value| value.parse::<u64>().ok())
                .is_some(),
            "apply finish carries a numeric duration_ms"
        );
    }

    #[test]
    fn migration_preflight_logs_exact_versions_pending_and_drift() {
        let capture = MigrationEventCapture::install();
        let status = MigrationStatus {
            applied: vec![migrations::AppliedMigration {
                version: 7,
                name: "0007_skill".to_string(),
                checksum: "recorded-checksum".to_string(),
            }],
            supported_latest: 424_242,
            pending: (8..=20).collect(),
            drift: Some(migrations::MigrationDrift::UnknownVersion(999_999)),
        };
        log_migration_preflight(&status);

        let events = capture.events();
        let event = events
            .iter()
            .rev()
            .find(|event| {
                event.message() == Some("phoenix.db.migration.preflight")
                    && event.field("binary_latest") == Some("424242")
            })
            .expect("the preflight event is captured");
        assert_eq!(event.level, "INFO");
        assert_eq!(event.field("database_latest"), Some("7"));
        // `pending` is the count: individual versions are announced one by
        // one by the apply events, never dumped as a list at INFO.
        assert_eq!(event.field("pending"), Some("13"));
        let drift = event.field("drift").expect("drift field is always present");
        assert!(
            drift.contains("999999"),
            "drift names the unknown version: {drift}"
        );

        // Absent drift is logged as an empty field, so consumers can rely
        // on the field being present on every preflight event.
        let mut clean_status = status;
        clean_status.supported_latest = 424_243;
        clean_status.drift = None;
        log_migration_preflight(&clean_status);
        let clean = capture
            .events()
            .into_iter()
            .rev()
            .find(|event| {
                event.message() == Some("phoenix.db.migration.preflight")
                    && event.field("binary_latest") == Some("424243")
            })
            .expect("the clean preflight event is captured");
        assert_eq!(clean.field("drift"), Some(""));
        assert_eq!(clean.field("pending"), Some("13"));
    }

    #[test]
    fn migration_failure_logs_version_and_error_kind_without_ddl() {
        let capture = MigrationEventCapture::install();
        let ddl = "DEFINE TABLE secret_ddl_table SCHEMAFULL";
        let error = SurrealError::Query(format!("schema statement failed: {ddl}"));
        log_migration_failed(424_242, &error);

        // The kind is derived from the error variant only â€” static strings,
        // never from the error payload, which can embed statement text.
        let kinds = [
            (SurrealError::Connect("x".into()), "connect"),
            (SurrealError::Locked("x".into()), "locked"),
            (SurrealError::Query("x".into()), "query"),
            (SurrealError::Transaction("x".into()), "transaction"),
            (SurrealError::Record("x".into()), "record"),
            (SurrealError::Health("x".into()), "health"),
            (SurrealError::Backup("x".into()), "backup"),
            (SurrealError::Other("x".into()), "other"),
        ];
        for (variant, kind) in &kinds {
            assert_eq!(migration_error_kind(variant), *kind);
        }

        let events = capture.events();
        let event = events
            .iter()
            .rev()
            .find(|event| {
                event.message() == Some("phoenix.db.migration.failed")
                    && event.field("version") == Some("424242")
            })
            .expect("the failed apply event is captured");
        assert_eq!(event.level, "ERROR");
        assert_eq!(event.field("error_kind"), Some("query"));
        assert!(
            !event
                .fields
                .values()
                .any(|value| value.contains("secret_ddl_table") || value.contains("DEFINE")),
            "the failed event must never carry DDL text: {:?}",
            event.fields
        );
    }
}
