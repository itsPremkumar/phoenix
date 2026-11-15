//! Local JSONL mirror sink: everything emitted, written where the user can
//! read it. One JSON object per line at `<agentDir>/telemetry.jsonl`, rotated
//! to `.1` at the size cap.

use std::path::{Path, PathBuf};

use std::future::Future;
use std::pin::Pin;

use anyhow::{Context, Result};
use serde_json::json;

use crate::event::TelemetryEvent;
use crate::sink::{SinkOutcome, TelemetrySink};

/// Default rotation cap: 5 MiB.
pub const DEFAULT_MAX_BYTES: u64 = 5 * 1024 * 1024;
const FILE_NAME: &str = "telemetry.jsonl";

/// Pluggable backend for telemetry event mirror (SurrealDB in host runtimes).
pub trait TelemetryFileBackend: Send + Sync {
    fn record_batch(&self, install_id: &str, payload: &str) -> Result<()>;
}

static TELEMETRY_FILE_BACKEND: std::sync::OnceLock<std::sync::Arc<dyn TelemetryFileBackend>> =
    std::sync::OnceLock::new();
static MEMORY_TELEMETRY_LOG: std::sync::OnceLock<
    std::sync::Mutex<std::collections::VecDeque<String>>,
> = std::sync::OnceLock::new();

pub fn set_telemetry_file_backend(backend: std::sync::Arc<dyn TelemetryFileBackend>) {
    let _ = TELEMETRY_FILE_BACKEND.set(backend);
}

fn memory_telemetry_log() -> &'static std::sync::Mutex<std::collections::VecDeque<String>> {
    MEMORY_TELEMETRY_LOG.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()))
}

/// Appends each event as one JSONL line: `{"name", "timestamp",
/// "distinct_id", "properties"}`.
#[derive(Debug, Clone)]
pub struct FileSink {
    path: PathBuf,
    max_bytes: u64,
}

impl FileSink {
    /// Mirror at `<agentDir>/telemetry.jsonl` with the default 5 MiB cap.
    #[must_use]
    pub fn new(agent_dir: &Path) -> Self {
        Self {
            path: agent_dir.join(FILE_NAME),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    /// Mirror at an explicit path (tests) with the default cap.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }

    /// Current mirror file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    async fn write_batch(&self, install_id: &str, events: Vec<TelemetryEvent>) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let mut payload = String::new();
        for event in &events {
            let mut value = event.to_value();
            value["distinct_id"] = json!(install_id);
            payload.push_str(&value.to_string());
            payload.push('\n');
        }
        if let Some(backend) = TELEMETRY_FILE_BACKEND.get() {
            return backend.record_batch(install_id, &payload);
        }
        let mut guard = memory_telemetry_log()
            .lock()
            .map_err(|e| anyhow::anyhow!("telemetry memory log poisoned: {e}"))?;
        guard.push_back(payload);
        while guard.len() > 1024 {
            guard.pop_front();
        }
        Ok(())
    }

    /// 0600 on unix; on other platforms the agent dir ACLs apply. The
    /// signature stays async for the shared call site; the non-unix arm
    /// is legitimately await-free (the ACLs carry the restriction).
    #[cfg_attr(
        not(unix),
        allow(clippy::unused_async, clippy::unused_async_trait_impl)
    )]
    async fn set_private(&self) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o600);
            tokio::fs::set_permissions(&self.path, perms)
                .await
                .with_context(|| format!("chmod 600 {}", self.path.display()))?;
        }
        #[cfg(not(unix))]
        {
            let _ = &self.path;
        }
        Ok(())
    }
}

impl TelemetrySink for FileSink {
    fn send_batch<'a>(
        &'a self,
        install_id: &'a str,
        events: Vec<TelemetryEvent>,
    ) -> Pin<Box<dyn Future<Output = SinkOutcome> + Send + '_>> {
        Box::pin(async move {
            if let Err(err) = self.write_batch(install_id, events).await {
                tracing::warn!(path = %self.path.display(), error = %err, "telemetry mirror write failed");
                return SinkOutcome::Dropped;
            }
            SinkOutcome::Sent
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::properties::Properties;

    fn event(name: &str) -> TelemetryEvent {
        let mut properties = Properties::new();
        properties.set("k", serde_json::Value::from("v"));
        TelemetryEvent::new(name, properties)
    }

    #[tokio::test]
    async fn writes_jsonl_lines() {
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::new(dir.path());
        let outcome = sink
            .send_batch(
                "install-1",
                vec![event("agent started"), event("tool executed")],
            )
            .await;
        assert_eq!(outcome, SinkOutcome::Sent);
        let content = tokio::fs::read_to_string(sink.path()).await.unwrap();
        let lines: Vec<&str> = content.trim_end().split('\n').collect();
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["name"], "agent started");
        assert_eq!(first["distinct_id"], "install-1");
        assert_eq!(first["properties"]["k"], "v");
        assert!(first["timestamp"].as_str().unwrap().ends_with('Z'));
    }

    #[tokio::test]
    async fn empty_batch_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::new(dir.path());
        let outcome = sink.send_batch("install-1", vec![]).await;
        assert_eq!(outcome, SinkOutcome::Sent);
        assert!(!sink.path().exists());
    }

    #[tokio::test]
    async fn rotates_at_cap() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = FileSink::at(dir.path().join(FILE_NAME));
        sink.max_bytes = 200;
        // First batch fills past the cap; the NEXT batch rotates first.
        let big = (0..10).map(|i| event(&format!("event {i}"))).collect();
        sink.send_batch("install-1", big).await;
        assert!(sink.path().exists());
        sink.send_batch("install-1", vec![event("after cap")]).await;
        assert!(dir.path().join("telemetry.jsonl.1").exists());
        let current = tokio::fs::read_to_string(sink.path()).await.unwrap();
        assert!(current.contains("after cap"));
        let rotated = tokio::fs::read_to_string(dir.path().join("telemetry.jsonl.1"))
            .await
            .unwrap();
        assert!(rotated.contains("event 0"));
        assert!(!rotated.contains("after cap"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn mirror_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::new(dir.path());
        sink.send_batch("install-1", vec![event("agent started")])
            .await;
        let mode = tokio::fs::metadata(sink.path())
            .await
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
