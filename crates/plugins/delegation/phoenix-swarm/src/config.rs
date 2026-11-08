//! Operational configuration for a swarm.
//!
//! Capacity is modelled as three independent knobs, exactly as the pending plan requires:
//! worker capacity (how many workers may join), provider concurrency (how many model calls
//! may run at once), and the task limit (how many tasks a swarm may hold). They are kept
//! separate so a small worker pool can still drive high provider concurrency, or vice
//! versa, without one silently capping the other.

use serde::{Deserialize, Serialize};

/// Configuration for a single swarm's runtime limits and security windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmConfig {
    /// Maximum number of registered workers for the swarm.
    pub worker_capacity: usize,
    /// Maximum concurrent provider/model calls across the swarm.
    pub provider_concurrency: usize,
    /// Maximum number of tasks the swarm may hold.
    pub task_limit: usize,
    /// Seconds a claimed lease is valid before it expires.
    pub lease_ttl_secs: u64,
    /// Seconds a worker credential is valid before rotation is required.
    pub credential_ttl_secs: u64,
    /// Expected heartbeat interval in seconds.
    pub session_heartbeat_secs: u64,
    /// Seconds of missed heartbeats before a session is marked disconnected.
    pub session_timeout_secs: u64,
    /// Maximum accepted message/artifact payload size in bytes.
    pub max_payload_bytes: usize,
    /// Default TTL for peer messages, in seconds.
    pub message_ttl_secs: u64,
    /// Batch size for cursor-based event replay.
    pub replay_batch: usize,
    /// When true, plan proposals require explicit operator activation.
    pub operator_activation_required: bool,
    /// Legacy flag retained for configuration compatibility. SurrealDB is now
    /// the only swarm backend, so this field is informational and does not
    /// change which store is used.
    pub enable_surrealdb: bool,
    /// Optional SurrealDB endpoint (WS). When `enable_surrealdb` is set but this is none,
    /// an in-process memory store is used for development.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrealdb_endpoint: Option<String>,
    /// Namespace/collection scoping for SurrealDB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrealdb_namespace: Option<String>,
}

impl Default for SwarmConfig {
    fn default() -> Self {
        SwarmConfig {
            worker_capacity: 16,
            provider_concurrency: 8,
            task_limit: 256,
            lease_ttl_secs: 1_800,
            credential_ttl_secs: 3_600,
            session_heartbeat_secs: 30,
            session_timeout_secs: 120,
            max_payload_bytes: 256 * 1024,
            message_ttl_secs: 86_400,
            replay_batch: 256,
            operator_activation_required: true,
            enable_surrealdb: false,
            surrealdb_endpoint: None,
            surrealdb_namespace: Some("phoenix".into()),
        }
    }
}

impl SwarmConfig {
    /// Validate the configuration, returning the first problem found.
    pub fn validate(&self) -> Result<(), String> {
        if self.worker_capacity == 0 {
            return Err("worker_capacity must be at least 1".into());
        }
        if self.provider_concurrency == 0 {
            return Err("provider_concurrency must be at least 1".into());
        }
        if self.task_limit == 0 {
            return Err("task_limit must be at least 1".into());
        }
        if self.lease_ttl_secs == 0 {
            return Err("lease_ttl_secs must be at least 1".into());
        }
        if self.credential_ttl_secs == 0 {
            return Err("credential_ttl_secs must be at least 1".into());
        }
        if self.session_heartbeat_secs == 0 {
            return Err("session_heartbeat_secs must be at least 1".into());
        }
        if self.session_timeout_secs <= self.session_heartbeat_secs {
            return Err("session_timeout_secs must exceed session_heartbeat_secs".into());
        }
        if self.max_payload_bytes == 0 {
            return Err("max_payload_bytes must be at least 1".into());
        }
        if self.message_ttl_secs == 0 {
            return Err("message_ttl_secs must be at least 1".into());
        }
        if self.replay_batch == 0 {
            return Err("replay_batch must be at least 1".into());
        }
        Ok(())
    }
}
