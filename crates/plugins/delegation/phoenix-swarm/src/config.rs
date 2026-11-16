use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmConfig {
    pub worker_capacity: usize,
    pub provider_concurrency: usize,
    pub task_limit: usize,
    pub lease_ttl_secs: u64,
    pub credential_ttl_secs: u64,
    pub session_heartbeat_secs: u64,
    pub session_timeout_secs: u64,
    pub max_payload_bytes: usize,
    pub message_ttl_secs: u64,
    pub replay_batch: usize,
    pub operator_activation_required: bool,
    pub enable_surrealdb: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surrealdb_endpoint: Option<String>,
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
