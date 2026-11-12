//! Tool execution repository over `brain_tool_execution`.

use surrealdb::types::SurrealValue;

use crate::shim::db::store::{optional, value, BrainStore};

/// Tool execution reads and writes.
pub struct ToolExecutionRepository {
    pool: BrainStore,
}

impl ToolExecutionRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Append one executed-tool row.
    ///
    /// The trailing `detail` carries a provider-reported error string when
    /// the execution failed inside the provider transport rather than the
    /// tool itself.
    #[allow(clippy::too_many_arguments)]
    pub async fn record(
        &self,
        record_id: &str,
        message_id: &str,
        session_id: &str,
        tool_name: &str,
        status: &str,
        provider: Option<&str>,
        model: Option<&str>,
        detail: Option<&str>,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_tool_execution CONTENT \
                 { record_id: $record_id, message_id: $message_id, session_id: $session_id, \
                 tool_name: $tool_name, status: $status, provider: $provider, \
                 model: $model, detail: $detail, recorded_at: $now };",
            )
            .bind(("record_id", value(record_id.to_string())))
            .bind(("message_id", value(message_id.to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("tool_name", value(tool_name.to_string())))
            .bind(("status", value(status.to_string())))
            .bind(("provider", optional(provider.map(str::to_string))))
            .bind(("model", optional(model.map(str::to_string))))
            .bind(("detail", optional(detail.map(str::to_string))))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("tool execution record failed: {e}"))?
            .check()
            .map_err(|e| format!("tool execution record failed: {e}"))?;
        Ok(())
    }

    /// How stale RSI activity is (#469): the timestamp of the last
    /// improvement event, and how many tool executions landed after it.
    pub async fn rsi_staleness(&self) -> Result<(Option<i64>, i64), String> {
        #[derive(surrealdb::types::SurrealValue)]
        struct Last {
            recorded_at: Option<String>,
        }
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT recorded_at FROM brain_feedback_ledger \
                 WHERE event = 'improvement_applied' ORDER BY recorded_at DESC LIMIT 1;",
            )
            .await
            .map_err(|e| format!("rsi staleness query failed: {e}"))?
            .check()
            .map_err(|e| format!("rsi staleness query failed: {e}"))?;
        let rows: Vec<Last> = response
            .take(0)
            .map_err(|e| format!("rsi staleness decode failed: {e}"))?;
        let Some(last) = rows.into_iter().next().and_then(|r| r.recorded_at) else {
            return Ok((None, 0));
        };
        #[derive(surrealdb::types::SurrealValue)]
        struct Count {
            total: i64,
        }
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT count() AS total FROM brain_tool_execution \
                 WHERE recorded_at > $after GROUP ALL;",
            )
            .bind(("after", value(last.clone())))
            .await
            .map_err(|e| format!("rsi staleness query failed: {e}"))?
            .check()
            .map_err(|e| format!("rsi staleness query failed: {e}"))?;
        let rows: Vec<Count> = response
            .take(0)
            .map_err(|e| format!("rsi staleness decode failed: {e}"))?;
        let since_epoch = chrono::DateTime::parse_from_rfc3339(&last)
            .ok()
            .map(|t| t.timestamp_millis())
            .unwrap_or(0);
        Ok((Some(since_epoch), rows.first().map(|c| c.total).unwrap_or(0)))
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
