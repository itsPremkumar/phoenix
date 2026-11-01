//! SurrealDB Changefeed Watcher.
//!
//! Subscribes to live database changefeeds and normalizes record mutations
//! into proactive signals without burning LLM tokens on idle polling.

use crate::envelope::PhoenixEventEnvelope;
use crate::signal::{Severity, Signal, SignalKind};
use serde_json::Value;

pub struct ChangefeedConsumer;

impl ChangefeedConsumer {
    /// Translates an incoming database mutation event into a normalized Signal.
    pub fn parse_changefeed_event(
        table: &str,
        action: &str, // 'CREATE' | 'UPDATE' | 'DELETE'
        record_id: &str,
        data: &Value,
    ) -> Option<Signal> {
        match table {
            "task" if action == "UPDATE" => {
                let status = data.get("status").and_then(|v| v.as_str()).unwrap_or("");
                if status == "failed" {
                    Some(
                        Signal::new(
                            SignalKind::RunFailed,
                            format!("task:{record_id}:failed"),
                            format!("Task {record_id} transitioned to failed state"),
                        )
                        .with_severity(Severity::Urgent),
                    )
                } else {
                    None
                }
            }
            "approval_request" if action == "CREATE" => {
                Some(
                    Signal::new(
                        SignalKind::ApprovalWaiting,
                        format!("approval:{record_id}:waiting"),
                        format!("New approval request {record_id} requires review"),
                    )
                    .with_severity(Severity::Notable),
                )
            }
            "contradiction_alert" => {
                Some(
                    Signal::new(
                        SignalKind::WatchTriggered,
                        format!("contradiction:{record_id}"),
                        format!("Knowledge graph contradiction detected on {record_id}"),
                    )
                    .with_severity(Severity::Notable),
                )
            }
            _ => None,
        }
    }
}
