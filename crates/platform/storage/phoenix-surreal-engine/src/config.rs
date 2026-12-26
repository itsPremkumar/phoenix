use std::path::PathBuf;

use serde::{Deserialize, Serialize};

const MIN_WEBSOCKET_CHANNEL_CAPACITY: usize = 1;
const DEFAULT_WEBSOCKET_CHANNEL_CAPACITY: usize = 64;
// Keep configuration overrides finite even when the endpoint is unreachable.
const MAX_WEBSOCKET_CHANNEL_CAPACITY: usize = 4_096;

/// Client-side connection, query and retention tuning.
///
/// Every value has a documented default and is validated by
/// [`ConnectionTuning::validate`] before a connection is opened: an invalid
/// value fails closed instead of silently degrading to a hardcoded fallback.
/// These replace the former retry/timeout constants in `connection/mod.rs`
/// (open attempts and backoff, conflict attempts, health-check timeout) and the
/// retention defaults, so one typed object is the single source of truth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConnectionTuning {
    /// Hard bound for one statement round trip.
    pub query_timeout_ms: u64,
    /// A completed statement at or above this latency emits exactly one
    /// `phoenix.db.query.slow` warning (never with the statement text).
    pub slow_query_threshold_ms: u64,
    /// Bound for the health probe.
    pub health_check_timeout_ms: u64,
    /// Open attempts when the endpoint is a CLI-supervised local server.
    pub connect_attempts_local: u32,
    /// Open attempts for a remote `ws://`/`wss://` server.
    pub connect_attempts_remote: u32,
    /// First reconnect delay; doubles per attempt.
    pub connect_retry_base_ms: u64,
    /// Cap for the reconnect delay.
    pub connect_retry_max_ms: u64,
    /// Attempts for a transaction that hits a retryable write conflict.
    pub max_conflict_attempts: u32,
    /// Bound for opening a LIVE SELECT.
    pub live_open_timeout_ms: u64,
    /// Reconnect attempts for a live stream that ends unexpectedly.
    pub live_reconnect_attempts: u32,
    /// Maximum size of one WebSocket message on the client connection.
    pub websocket_max_message_bytes: usize,
    /// Maximum number of pending WebSocket requests retained by the client.
    /// Lower values apply backpressure sooner; the default supports ordinary
    /// concurrent Phoenix database calls without an unbounded response map.
    pub websocket_channel_capacity: usize,
    /// Retention window for append-only event tables.
    pub retention_event_days: u64,
    /// Retention window for message tables.
    pub retention_message_days: u64,
    /// Upper bound of rows pruned per table in one retention pass.
    pub prune_max_per_table: usize,
}

impl Default for ConnectionTuning {
    fn default() -> Self {
        Self {
            query_timeout_ms: 30_000,
            slow_query_threshold_ms: 1_000,
            health_check_timeout_ms: 500,
            connect_attempts_local: 6,
            // A dead datastore used to cost ~57 s of retries before the
            // supervisor could act; six attempts keep that under ~20 s while
            // still riding out a store restart.
            connect_attempts_remote: 6,
            connect_retry_base_ms: 100,
            connect_retry_max_ms: 1_000,
            max_conflict_attempts: 4,
            live_open_timeout_ms: 10_000,
            live_reconnect_attempts: 6,
            websocket_max_message_bytes: 64 << 20,
            websocket_channel_capacity: DEFAULT_WEBSOCKET_CHANNEL_CAPACITY,
            retention_event_days: 90,
            retention_message_days: 365,
            prune_max_per_table: 10_000,
        }
    }
}

impl ConnectionTuning {
    /// Reject values that would disable a bound or make one setting
    /// meaningless (e.g. a slow threshold above the query timeout would never
    /// fire because the query is cancelled first).
    pub fn validate(&self) -> Result<(), String> {
        if self.query_timeout_ms == 0 {
            return Err("query_timeout_ms must be greater than zero".into());
        }
        if self.slow_query_threshold_ms == 0 {
            return Err("slow_query_threshold_ms must be greater than zero".into());
        }
        if self.slow_query_threshold_ms > self.query_timeout_ms {
            return Err("slow_query_threshold_ms must not exceed query_timeout_ms".to_string());
        }
        if self.health_check_timeout_ms == 0 {
            return Err("health_check_timeout_ms must be greater than zero".into());
        }
        if self.connect_attempts_local == 0 || self.connect_attempts_remote == 0 {
            return Err("connect attempts must be at least one".into());
        }
        if self.connect_retry_base_ms == 0 || self.connect_retry_base_ms > self.connect_retry_max_ms
        {
            return Err("connect_retry_base_ms must be in 1..=connect_retry_max_ms".to_string());
        }
        if self.max_conflict_attempts == 0 {
            return Err("max_conflict_attempts must be at least one".into());
        }
        if self.live_open_timeout_ms == 0 {
            return Err("live_open_timeout_ms must be greater than zero".into());
        }
        if self.live_reconnect_attempts == 0 {
            return Err("live_reconnect_attempts must be at least one".into());
        }
        if self.websocket_max_message_bytes == 0 {
            return Err("websocket_max_message_bytes must be greater than zero".into());
        }
        if !(MIN_WEBSOCKET_CHANNEL_CAPACITY..=MAX_WEBSOCKET_CHANNEL_CAPACITY)
            .contains(&self.websocket_channel_capacity)
        {
            return Err(format!(
                "websocket_channel_capacity must be in {MIN_WEBSOCKET_CHANNEL_CAPACITY}..={MAX_WEBSOCKET_CHANNEL_CAPACITY}"
            ));
        }
        if self.retention_event_days == 0 || self.retention_message_days == 0 {
            return Err("retention windows must be at least one day".into());
        }
        if self.prune_max_per_table == 0 {
            return Err("prune_max_per_table must be at least one".into());
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseSettings {
    pub namespace: String,
    pub database: String,
    pub username: Option<String>,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    pub path: Option<String>,
    pub endpoint: Option<String>,
    /// Client-side tuning (`[database.surreal.tuning]`). Absent means the
    /// documented defaults.
    pub tuning: ConnectionTuning,
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            namespace: default_namespace(),
            database: default_database(),
            username: None,
            password: None,
            path: None,
            endpoint: None,
            tuning: ConnectionTuning::default(),
        }
    }
}

impl std::fmt::Debug for DatabaseSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseSettings")
            .field("namespace", &self.namespace)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("path", &self.path)
            .field("endpoint", &self.endpoint)
            .field("tuning", &self.tuning)
            .finish()
    }
}

impl DatabaseSettings {
    pub fn apply_env_overrides(&mut self) -> Result<(), String> {
        let endpoint = non_empty_var("PHOENIX_SURREAL_ENDPOINT");
        let path = non_empty_var("PHOENIX_SURREAL_PATH");
        match (endpoint, path) {
            (Some(_), Some(_)) => {
                return Err("set PHOENIX_SURREAL_ENDPOINT or PHOENIX_SURREAL_PATH, not both".into())
            }
            (Some(endpoint), None) => {
                self.endpoint = Some(endpoint);
                self.path = None;
            }
            (None, Some(path)) => {
                self.path = Some(path);
                self.endpoint = None;
            }
            (None, None) => {}
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_NAMESPACE") {
            self.namespace = value;
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_DATABASE") {
            self.database = value;
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_USERNAME") {
            self.username = Some(value);
        }
        if let Some(value) = non_empty_var("PHOENIX_SURREAL_PASSWORD") {
            self.password = Some(value);
        }
        Ok(())
    }

    pub fn resolve_credentials(&mut self) -> Result<(), String> {
        if let Some(username) = self.username.as_deref() {
            self.username = Some(
                resolve_reference(username)
                    .map_err(|error| format!("database.surreal.username: {error}"))?,
            );
        }
        if let Some(password) = self.password.as_deref() {
            self.password = Some(
                resolve_reference(password)
                    .map_err(|error| format!("database.surreal.password: {error}"))?,
            );
        }
        Ok(())
    }

    pub fn resolve_relative_to(&mut self, base: &std::path::Path) -> Result<(), String> {
        if self
            .path
            .as_deref()
            .is_some_and(|path| path.trim().is_empty())
        {
            return Err("database directory must not be empty".into());
        }
        if self.path.is_some() && self.endpoint.is_some() {
            return Err("configure a database directory or endpoint, not both".into());
        }
        if self.endpoint.is_some() {
            return Ok(());
        }
        let path = PathBuf::from(self.path.as_deref().unwrap_or("phoenix.surrealdb"));
        let resolved = if path.is_absolute() {
            path
        } else {
            base.join(path)
        };
        let resolved = std::path::absolute(resolved)
            .map_err(|error| format!("cannot resolve database directory: {error}"))?;
        self.path = Some(resolved.to_string_lossy().into_owned());
        Ok(())
    }
}

/// The store topology. There is no `Memory` endpoint: the pinned client is
/// built with `protocol-ws` and no embedded storage engine, so an in-memory
/// datastore cannot be opened. DB-backed tests use an isolated database on the
/// external service named by `PHOENIX_TEST_SURREAL_ENDPOINT`.
///
/// ```compile_fail
/// use phoenix_surreal_engine::SurrealEndpoint;
/// let _ = SurrealEndpoint::Memory;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SurrealEndpoint {
    /// The datastore directory the Phoenix CLI supervises as an external
    /// SurrealDB server. The `surrealkv://` form of this path is a *server*
    /// launch argument, never a client connection.
    Local {
        path: PathBuf,
    },
    Remote {
        url: String,
    },
}

impl SurrealEndpoint {
    /// Endpoint from `PHOENIX_SURREAL_ENDPOINT` or `config/endpoints.json`.
    /// This crate sits below `phoenix-config` in the dependency graph, so the
    /// few fields it needs are read directly instead of through that crate.
    pub fn from_environment() -> Option<Self> {
        if let Ok(raw) = std::env::var("PHOENIX_SURREAL_ENDPOINT") {
            if !raw.trim().is_empty() {
                return Some(Self::Remote {
                    url: raw.trim().to_string(),
                });
            }
        }
        if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
            if !file.trim().is_empty() {
                // An explicit file is authoritative: no silent fallback to a
                // different checkout's endpoints.
                return Self::endpoint_from_file(PathBuf::from(file));
            }
        }
        let mut paths = vec![PathBuf::from("config/endpoints.json")];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                paths.push(dir.join("config/endpoints.json"));
            }
        }
        paths.into_iter().find_map(Self::endpoint_from_file)
    }

    fn endpoint_from_file(path: PathBuf) -> Option<Self> {
        let raw = std::fs::read_to_string(&path).ok()?;
        let value = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
        let host = value
            .get("host")
            .and_then(serde_json::Value::as_str)
            .filter(|host| !host.trim().is_empty())?;
        let port = value
            .get("surreal")
            .and_then(serde_json::Value::as_u64)
            .filter(|port| (1..=65535).contains(port))?;
        Some(Self::Remote {
            url: format!("ws://{host}:{port}"),
        })
    }

    pub fn as_url(&self) -> String {
        match self {
            Self::Local { path } => format!("surrealkv://{}", path.display()),
            Self::Remote { url } => url.clone(),
        }
    }

    /// Validate this endpoint for a **client** connection.
    ///
    /// The pinned client has no embedded storage engine, so a local datastore
    /// is rejected; a remote URL must be a WebSocket URL without inline
    /// credentials, query or fragment. Credential requirements for
    /// non-loopback hosts are checked by [`SurrealConfig::validate`], which
    /// knows the configured username.
    pub fn validate_client(&self) -> Result<(), String> {
        match self {
            Self::Local { .. } => Err(
                "the client connects to an external SurrealDB server; local datastores are not supported"
                    .into(),
            ),
            Self::Remote { url } => {
                let parsed = url::Url::parse(url)
                    .map_err(|_| "invalid SurrealDB endpoint URL".to_string())?;
                if !matches!(parsed.scheme(), "ws" | "wss")
                    || parsed.host_str().is_none()
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                    || parsed.query().is_some()
                    || parsed.fragment().is_some()
                {
                    return Err(
                        "SurrealDB endpoint must be a WebSocket URL without inline credentials, query, or fragment"
                            .into(),
                    );
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SurrealConfig {
    pub endpoint: SurrealEndpoint,
    #[serde(default = "default_namespace")]
    pub namespace: String,
    #[serde(default = "default_database")]
    pub database: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default, skip_serializing)]
    pub password: Option<String>,
    /// Timeouts, retry policy and retention windows. Validated before a
    /// connection opens; see [`ConnectionTuning`].
    #[serde(default)]
    pub tuning: ConnectionTuning,
}

impl std::fmt::Debug for SurrealConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SurrealConfig")
            .field("endpoint", &self.endpoint)
            .field("namespace", &self.namespace)
            .field("database", &self.database)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("tuning", &self.tuning)
            .finish()
    }
}

fn non_empty_var(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Compatibility shim: delegates to the shared canonical resolver while
/// preserving this module's historical error strings for existing callers.
fn resolve_reference(raw: &str) -> Result<String, String> {
    if let phoenix_security::SecretReference::Environment(name) =
        phoenix_security::classify_reference(raw)
    {
        if name.trim().is_empty() {
            return Err("the environment reference names no variable".into());
        }
    }
    match phoenix_security::resolve_reference(raw) {
        Ok(value) => Ok(value),
        Err(phoenix_security::SecretError::MissingEnv(name)) => Err(format!(
            "the environment variable {name} is not set or is empty"
        )),
        Err(phoenix_security::SecretError::File { path, message }) => {
            Err(format!("the secret file {path} cannot be read: {message}"))
        }
        Err(phoenix_security::SecretError::EmptyFile(path)) => {
            Err(format!("the secret file {path} is empty"))
        }
    }
}

fn default_namespace() -> String {
    DEFAULT_NAMESPACE.to_string()
}

fn default_database() -> String {
    DEFAULT_DATABASE.to_string()
}

/// Default SurrealDB namespace when none is configured.
pub const DEFAULT_NAMESPACE: &str = "phoenix";

/// Default SurrealDB database when none is configured.
pub const DEFAULT_DATABASE: &str = "phoenix";

/// Validate a remote endpoint URL: it must be a WebSocket URL without inline
/// credentials, query or fragment, and a non-loopback host requires TLS and a
/// configured username (the password is resolved separately and never in the URL).
fn validate_remote_url(raw: &str, has_username: bool) -> Result<(), String> {
    let url = url::Url::parse(raw).map_err(|_| "invalid SurrealDB endpoint URL".to_string())?;
    if !matches!(url.scheme(), "ws" | "wss")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "SurrealDB endpoint must be a WebSocket URL without inline credentials, query, or fragment"
                .into(),
        );
    }
    let loopback = url.host_str() == Some("localhost")
        || url
            .host_str()
            .and_then(|host| {
                host.trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .ok()
            })
            .is_some_and(|ip| ip.is_loopback());
    if !loopback && (url.scheme() != "wss" || !has_username) {
        return Err("non-loopback SurrealDB connections require TLS and credentials".into());
    }
    Ok(())
}

/// The environment variable naming the isolated external SurrealDB test
/// store. `powershell/tests/Run-IsolatedDbTests.ps1` exports it for every
/// DB-backed test command.
pub const TEST_SURREAL_ENDPOINT_ENV: &str = "PHOENIX_TEST_SURREAL_ENDPOINT";

/// Namespace that holds every isolated test database. It is deliberately
/// distinct from the production namespace so a run can never reach live data
/// even when both point at the same server.
pub const TEST_SURREAL_NAMESPACE: &str = "phoenix_test";

/// Serializes environment reads/writes in this crate's tests: the process
/// environment is global while tests run in parallel.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Suffix source for isolated test database names. Each open gets its own
/// database, so tests running in parallel (or a later run against a persisted
/// test store) never observe another test's rows.
static NEXT_ISOLATED_DATABASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn isolated_test_database_name() -> String {
    let sequence = NEXT_ISOLATED_DATABASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    format!("test_{}_{nanos}_{sequence}", std::process::id())
}

/// Settings for one isolated test database. Taking the endpoint as a value
/// keeps the fail-closed rule testable without mutating the process
/// environment (which parallel tests share).
fn isolated_test_settings(endpoint: Option<String>) -> Result<DatabaseSettings, String> {
    let endpoint = endpoint.ok_or_else(|| {
        format!(
            "no external SurrealDB test store is configured: set \
             {TEST_SURREAL_ENDPOINT_ENV} to an isolated ws:// endpoint \
             (powershell/tests/Run-IsolatedDbTests.ps1 starts one)"
        )
    })?;
    let mut settings = DatabaseSettings {
        namespace: TEST_SURREAL_NAMESPACE.to_string(),
        database: isolated_test_database_name(),
        endpoint: Some(endpoint),
        ..DatabaseSettings::default()
    };
    // Tests share the process environment, so read the credential pair once
    // under the same lock the config tests use: a transient half-set pair
    // (another test mutating it) must not turn into a spurious "username and
    // password must both be present" failure or a bogus sign-in. A genuinely
    // half-configured authenticated store still fails at connect.
    let credentials = {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            non_empty_var("PHOENIX_SURREAL_USERNAME"),
            non_empty_var("PHOENIX_SURREAL_PASSWORD"),
        )
    };
    if let (Some(username), Some(password)) = credentials {
        settings.username = Some(username);
        settings.password = Some(password);
        settings.resolve_credentials()?;
    }
    Ok(settings)
}

impl SurrealConfig {
    /// Configuration for one isolated database on the external SurrealDB test
    /// service named by [`TEST_SURREAL_ENDPOINT_ENV`].
    ///
    /// There is deliberately no embedded fallback: the pinned client is built
    /// with `protocol-ws` and without a `kv-mem`/`kv-surrealkv` engine, so an
    /// unset variable is an actionable error instead of a `connect("memory")`
    /// that cannot work.
    pub fn isolated_for_tests() -> Result<Self, String> {
        let settings = isolated_test_settings(non_empty_var(TEST_SURREAL_ENDPOINT_ENV))?;
        Self::from_settings(&settings)
    }

    pub fn from_settings(settings: &DatabaseSettings) -> Result<Self, String> {
        for (name, raw) in [
            ("namespace", &settings.namespace),
            ("database", &settings.database),
        ] {
            if raw.trim().is_empty() || raw.len() > 128 {
                return Err(format!("database {name} must contain 1..128 bytes"));
            }
        }
        match (&settings.username, &settings.password) {
            (None, None) => {}
            (Some(user), Some(password)) if !user.trim().is_empty() && !password.is_empty() => {}
            _ => {
                return Err(
                    "database username and password must both be present and nonempty".into(),
                )
            }
        }
        let endpoint = match (&settings.path, &settings.endpoint) {
            (Some(_), Some(_)) => {
                return Err(
                    "configure either database.surreal.path or database.surreal.endpoint, not both"
                        .to_string(),
                );
            }
            (Some(path), None) if !path.trim().is_empty() => SurrealEndpoint::Local {
                path: PathBuf::from(path),
            },
            (Some(_), None) => return Err("database directory must not be empty".into()),
            (None, Some(raw)) => {
                validate_remote_url(raw, settings.username.is_some())?;
                SurrealEndpoint::Remote { url: raw.clone() }
            }
            (None, None) => SurrealEndpoint::from_environment().ok_or_else(|| {
                "no SurrealDB store configured: set database.surreal.path, database.surreal.endpoint, PHOENIX_SURREAL_ENDPOINT, or host/surreal in config/endpoints.json".to_string()
            })?,
        };

        settings.tuning.validate()?;

        Ok(Self {
            endpoint,
            namespace: settings.namespace.clone(),
            database: settings.database.clone(),
            username: settings.username.clone(),
            password: settings.password.clone(),
            tuning: settings.tuning,
        })
    }

    /// Validate the complete connection: endpoint URL rules, namespace and
    /// database bounds, the credential pair, and the tuning.
    ///
    /// `from_settings` applies the same rules while constructing the config,
    /// but `SurrealConfig` also derives `Deserialize`, so a config loaded
    /// directly must be validated before a connection opens.
    pub fn validate(&self) -> Result<(), String> {
        self.endpoint.validate_client()?;
        if let SurrealEndpoint::Remote { url } = &self.endpoint {
            let parsed =
                url::Url::parse(url).map_err(|_| "invalid SurrealDB endpoint URL".to_string())?;
            let loopback = parsed.host_str() == Some("localhost")
                || parsed
                    .host_str()
                    .and_then(|host| {
                        host.trim_matches(['[', ']'])
                            .parse::<std::net::IpAddr>()
                            .ok()
                    })
                    .is_some_and(|ip| ip.is_loopback());
            if !loopback && (parsed.scheme() != "wss" || self.username.is_none()) {
                return Err(
                    "non-loopback SurrealDB connections require TLS and credentials".into(),
                );
            }
        }
        for (name, raw) in [("namespace", &self.namespace), ("database", &self.database)] {
            if raw.trim().is_empty() || raw.len() > 128 {
                return Err(format!("database {name} must contain 1..128 bytes"));
            }
        }
        match (&self.username, &self.password) {
            (None, None) => {}
            (Some(user), Some(password)) if !user.trim().is_empty() && !password.is_empty() => {}
            _ => {
                return Err(
                    "database username and password must both be present and nonempty".into(),
                )
            }
        }
        self.tuning.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configured_endpoint_is_used_without_a_guessed_url() {
        let settings = DatabaseSettings {
            endpoint: Some("ws://localhost:9500".to_string()),
            ..DatabaseSettings::default()
        };
        let config = SurrealConfig::from_settings(&settings).expect("configured endpoint resolves");

        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Remote {
                url: "ws://localhost:9500".to_string()
            }
        );
        assert_eq!(config.namespace, "phoenix");
        assert_eq!(config.database, "phoenix");
    }

    fn remote_config(url: &str) -> SurrealConfig {
        SurrealConfig {
            endpoint: SurrealEndpoint::Remote {
                url: url.to_string(),
            },
            namespace: "phoenix".into(),
            database: "phoenix".into(),
            username: None,
            password: None,
            tuning: ConnectionTuning::default(),
        }
    }

    #[test]
    fn validate_enforces_the_endpoint_rules_for_deserialized_configs() {
        assert!(remote_config("ws://db.example.com:8000")
            .validate()
            .is_err());
        assert!(remote_config("ws://root:secret@127.0.0.1:8000")
            .validate()
            .is_err());
        assert!(remote_config("ws://127.0.0.1:8000").validate().is_ok());
        let mut secure = remote_config("wss://db.example.com:8000");
        secure.username = Some("root".into());
        secure.password = Some("env:PHOENIX_SURREAL_PASSWORD".into());
        assert!(secure.validate().is_ok());
    }

    #[test]
    fn validate_rejects_identity_credential_and_tuning_problems() {
        let mut config = remote_config("ws://127.0.0.1:8000");
        config.namespace = String::new();
        assert!(config.validate().is_err());

        let mut config = remote_config("ws://127.0.0.1:8000");
        config.username = Some("root".into());
        assert!(config.validate().is_err());

        let mut config = remote_config("ws://127.0.0.1:8000");
        config.tuning.slow_query_threshold_ms = config.tuning.query_timeout_ms + 1;
        assert!(config.validate().is_err());
    }

    #[test]
    fn missing_endpoint_configuration_fails_closed() {
        let _guard = ENV_LOCK.lock().unwrap();
        let previous = std::env::var_os("PHOENIX_SURREAL_ENDPOINT");
        let previous_file = std::env::var_os("PHOENIX_ENDPOINTS_FILE");
        std::env::remove_var("PHOENIX_SURREAL_ENDPOINT");
        std::env::set_var("PHOENIX_ENDPOINTS_FILE", "does-not-exist-endpoints.json");

        let error = SurrealConfig::from_settings(&DatabaseSettings::default())
            .expect_err("no configured store must fail closed");
        assert!(error.contains("no SurrealDB store configured"), "{error}");

        match previous {
            Some(value) => std::env::set_var("PHOENIX_SURREAL_ENDPOINT", value),
            None => std::env::remove_var("PHOENIX_SURREAL_ENDPOINT"),
        }
        match previous_file {
            Some(value) => std::env::set_var("PHOENIX_ENDPOINTS_FILE", value),
            None => std::env::remove_var("PHOENIX_ENDPOINTS_FILE"),
        }
    }

    #[test]
    fn isolated_open_requires_an_endpoint() {
        let error = isolated_test_settings(None)
            .expect_err("an unset test endpoint must fail closed, never use an embedded store");
        assert!(error.contains(TEST_SURREAL_ENDPOINT_ENV), "{error}");

        let settings = isolated_test_settings(Some("ws://127.0.0.1:18000".to_string()))
            .expect("a configured test endpoint resolves");
        let config = SurrealConfig::from_settings(&settings).expect("the test endpoint is valid");
        assert!(
            matches!(config.endpoint, SurrealEndpoint::Remote { .. }),
            "isolated test databases are always on the external service"
        );
        assert_eq!(config.namespace, TEST_SURREAL_NAMESPACE);
        assert!(config.database.starts_with("test_"));
    }

    #[test]
    fn phoenix_settings_reject_ambiguous_path_and_endpoint() {
        let database = DatabaseSettings {
            path: Some("local.surrealdb".to_string()),
            endpoint: Some("ws://localhost:9501".to_string()),
            ..DatabaseSettings::default()
        };

        assert!(SurrealConfig::from_settings(&database).is_err());
    }

    #[test]
    fn connection_settings_fail_closed_and_redact_secrets() {
        // The endpoint-less case below resolves through the process
        // environment, which sibling tests mutate.
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut settings = DatabaseSettings {
            username: Some("user".into()),
            ..DatabaseSettings::default()
        };
        assert!(SurrealConfig::from_settings(&settings).is_err());
        settings.password = Some("private-test-value".into());
        assert!(!format!("{settings:?}").contains("private-test-value"));
        let config = SurrealConfig::from_settings(&settings).unwrap();
        assert!(!format!("{config:?}").contains("private-test-value"));
        settings.endpoint = Some("ws://database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_err());
        settings.endpoint = Some("wss://database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_ok());
        settings.endpoint = Some("wss://user:secret@database.example".into());
        assert!(SurrealConfig::from_settings(&settings).is_err());
    }

    #[test]
    fn credential_references_are_expanded_and_missing_variables_are_refused() {
        const VARIABLE: &str = "PHOENIX_SURREAL_TEST_PASSWORD_8F2C";
        std::env::set_var(VARIABLE, "resolved-from-the-environment");

        let mut settings = DatabaseSettings {
            username: Some("root".into()),
            password: Some(format!("env:{VARIABLE}")),
            ..DatabaseSettings::default()
        };
        settings
            .resolve_credentials()
            .expect("the reference resolves");
        assert_eq!(
            settings.password.as_deref(),
            Some("resolved-from-the-environment")
        );

        settings.password = Some("env:PHOENIX_SURREAL_TEST_ABSENT_8F2C".into());
        assert!(settings.resolve_credentials().is_err());

        settings.password = Some("${PHOENIX_SURREAL_TEST_ABSENT_8F2C}".into());
        assert!(settings.resolve_credentials().is_err());

        settings.password = Some("a-literal-password".into());
        settings.resolve_credentials().expect("a literal is kept");
        assert_eq!(settings.password.as_deref(), Some("a-literal-password"));

        std::env::remove_var(VARIABLE);
    }

    #[test]
    fn environment_overrides_replace_the_datastore_location() {
        let _guard = ENV_LOCK.lock().unwrap();
        std::env::set_var("PHOENIX_SURREAL_ENDPOINT", "ws://localhost:9502");
        std::env::set_var("PHOENIX_SURREAL_NAMESPACE", "test-ns");
        std::env::set_var("PHOENIX_SURREAL_DATABASE", "test-db");
        std::env::set_var("PHOENIX_SURREAL_USERNAME", "root");
        std::env::set_var("PHOENIX_SURREAL_PASSWORD", "a-literal-password");
        std::env::remove_var("PHOENIX_SURREAL_PATH");

        let mut settings = DatabaseSettings {
            path: Some("embedded.surrealdb".into()),
            ..DatabaseSettings::default()
        };
        settings.apply_env_overrides().expect("the overrides apply");

        assert_eq!(settings.path, None);
        assert_eq!(settings.endpoint.as_deref(), Some("ws://localhost:9502"));
        assert_eq!(settings.namespace, "test-ns");
        assert_eq!(settings.database, "test-db");
        assert_eq!(settings.username.as_deref(), Some("root"));
        let config = SurrealConfig::from_settings(&settings).expect("the override is valid");
        assert_eq!(
            config.endpoint,
            SurrealEndpoint::Remote {
                url: "ws://localhost:9502".into()
            }
        );

        std::env::set_var("PHOENIX_SURREAL_PATH", "embedded.surrealdb");
        assert!(settings.apply_env_overrides().is_err());
        std::env::remove_var("PHOENIX_SURREAL_PATH");

        for name in [
            "PHOENIX_SURREAL_ENDPOINT",
            "PHOENIX_SURREAL_NAMESPACE",
            "PHOENIX_SURREAL_DATABASE",
            "PHOENIX_SURREAL_USERNAME",
            "PHOENIX_SURREAL_PASSWORD",
        ] {
            std::env::remove_var(name);
        }
    }

    #[test]
    fn path_resolution_does_not_turn_an_empty_path_into_a_valid_directory() {
        let mut settings = DatabaseSettings {
            path: Some("".into()),
            ..DatabaseSettings::default()
        };
        assert!(settings
            .resolve_relative_to(std::path::Path::new("."))
            .is_err());
    }

    #[test]
    fn connection_tuning_defaults_are_documented_and_valid() {
        let tuning = ConnectionTuning::default();
        tuning.validate().expect("the defaults are valid");
        assert_eq!(tuning.query_timeout_ms, 30_000);
        assert_eq!(tuning.slow_query_threshold_ms, 1_000);
        assert_eq!(tuning.health_check_timeout_ms, 500);
        assert_eq!(tuning.connect_attempts_local, 6);
        assert_eq!(tuning.connect_attempts_remote, 6);
        assert_eq!(tuning.connect_retry_base_ms, 100);
        assert_eq!(tuning.connect_retry_max_ms, 1_000);
        assert_eq!(tuning.max_conflict_attempts, 4);
        assert_eq!(tuning.live_open_timeout_ms, 10_000);
        assert_eq!(tuning.live_reconnect_attempts, 6);
        assert_eq!(tuning.websocket_max_message_bytes, 64 << 20);
        assert_eq!(tuning.websocket_channel_capacity, 64);
        assert_eq!(tuning.retention_event_days, 90);
        assert_eq!(tuning.retention_message_days, 365);
        assert_eq!(tuning.prune_max_per_table, 10_000);
    }

    #[test]
    fn every_tuning_setting_is_read_from_configuration() {
        let tuning = ConnectionTuning {
            query_timeout_ms: 12_345,
            slow_query_threshold_ms: 6_789,
            health_check_timeout_ms: 321,
            connect_attempts_local: 3,
            connect_attempts_remote: 7,
            connect_retry_base_ms: 11,
            connect_retry_max_ms: 22,
            max_conflict_attempts: 5,
            live_open_timeout_ms: 4_444,
            live_reconnect_attempts: 2,
            websocket_max_message_bytes: 1 << 20,
            websocket_channel_capacity: 128,
            retention_event_days: 30,
            retention_message_days: 60,
            prune_max_per_table: 42,
        };
        let settings = DatabaseSettings {
            endpoint: Some("ws://localhost:9500".to_string()),
            tuning,
            ..DatabaseSettings::default()
        };
        let config = SurrealConfig::from_settings(&settings).expect("the tuning is valid");
        assert_eq!(config.tuning, tuning);

        // The same values round-trip through the serialized configuration
        // shape (`[database.surreal.tuning]` in TOML, an object in JSON).
        let json = serde_json::to_string(&settings).expect("settings serialize");
        let parsed: DatabaseSettings = serde_json::from_str(&json).expect("settings parse");
        assert_eq!(parsed.tuning, tuning);
    }

    #[test]
    fn invalid_tuning_values_fail_closed() {
        let valid = ConnectionTuning::default();
        assert!(valid.validate().is_ok());
        let cases: [(&str, ConnectionTuning); 13] = [
            (
                "query timeout",
                ConnectionTuning {
                    query_timeout_ms: 0,
                    ..valid
                },
            ),
            (
                "slow threshold zero",
                ConnectionTuning {
                    slow_query_threshold_ms: 0,
                    ..valid
                },
            ),
            (
                "slow threshold above the timeout",
                ConnectionTuning {
                    slow_query_threshold_ms: valid.query_timeout_ms + 1,
                    ..valid
                },
            ),
            (
                "health timeout",
                ConnectionTuning {
                    health_check_timeout_ms: 0,
                    ..valid
                },
            ),
            (
                "local attempts",
                ConnectionTuning {
                    connect_attempts_local: 0,
                    ..valid
                },
            ),
            (
                "remote attempts",
                ConnectionTuning {
                    connect_attempts_remote: 0,
                    ..valid
                },
            ),
            (
                "retry range",
                ConnectionTuning {
                    connect_retry_base_ms: 2_000,
                    connect_retry_max_ms: 1_000,
                    ..valid
                },
            ),
            (
                "conflict attempts",
                ConnectionTuning {
                    max_conflict_attempts: 0,
                    ..valid
                },
            ),
            (
                "websocket message size",
                ConnectionTuning {
                    websocket_max_message_bytes: 0,
                    ..valid
                },
            ),
            (
                "websocket channel capacity lower bound",
                ConnectionTuning {
                    websocket_channel_capacity: 0,
                    ..valid
                },
            ),
            (
                "websocket channel capacity upper bound",
                ConnectionTuning {
                    websocket_channel_capacity: MAX_WEBSOCKET_CHANNEL_CAPACITY + 1,
                    ..valid
                },
            ),
            (
                "retention",
                ConnectionTuning {
                    retention_event_days: 0,
                    ..valid
                },
            ),
            (
                "prune bound",
                ConnectionTuning {
                    prune_max_per_table: 0,
                    ..valid
                },
            ),
        ];
        for (label, tuning) in cases {
            assert!(tuning.validate().is_err(), "{label} must fail closed");
            let settings = DatabaseSettings {
                endpoint: Some("ws://localhost:9500".to_string()),
                tuning,
                ..DatabaseSettings::default()
            };
            assert!(
                SurrealConfig::from_settings(&settings).is_err(),
                "{label} must fail closed when read from configuration"
            );
        }
    }
}
