use crate::shim::db::store::{optional, value, BrainStore};

pub struct AnalyticsEventRepository {
    pool: BrainStore,
}

impl AnalyticsEventRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    pub async fn record(
        &self,
        session_id: &str,
        event: &str,
        provider: Option<&str>,
        model: Option<&str>,
        value: f64,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_analytics_event CONTENT \
                 { session_id: $session_id, event: $event, provider: $provider, \
                 model: $model, value: $value, recorded_at: $now };",
            )
            .bind(("session_id", value(session_id.to_string())))
            .bind(("event", value(event.to_string())))
            .bind(("provider", optional(provider.map(str::to_string))))
            .bind(("model", optional(model.map(str::to_string))))
            .bind(("value", value(value)))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("analytics record failed: {e}"))?
            .check()
            .map_err(|e| format!("analytics record failed: {e}"))?;
        Ok(())
    }

    pub async fn emit_streaming_recovery(
        session_id: &str,
        provider: Option<&str>,
        model: Option<&str>,
        tool_count: u64,
    ) {
        if let Some(pool) = crate::db::global_pool() {
            let repo = Self::new(pool);
            if let Err(e) = repo
                .record(session_id, "streaming_recovery", provider, model, tool_count as f64)
                .await
            {
                tracing::warn!("analytics emit_streaming_recovery failed: {e}");
            }
        }
    }

    pub async fn emit_resolve_phantom(session_id: &str, retries: i64, completed: i64) {
        if let Some(pool) = crate::db::global_pool() {
            let repo = Self::new(pool);
            if let Err(e) = repo
                .record(session_id, "phantom_resolved", None, None, retries as f64)
                .await
            {
                tracing::warn!("analytics emit_resolve_phantom failed: {e}");
            }
        }
        let _ = completed;
    }

    pub async fn emit_phantom(session_id: &str, provider: Option<&str>, model: Option<&str>) {
        if let Some(pool) = crate::db::global_pool() {
            let repo = Self::new(pool);
            if let Err(e) = repo
                .record(session_id, "phantom_turn", provider, model, 1.0)
                .await
            {
                tracing::warn!("analytics emit_phantom failed: {e}");
            }
        }
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
