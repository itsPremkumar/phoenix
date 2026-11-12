//! Usage ledger repository over `brain_usage_ledger` — append-only.
//!
//! The ledger records what ACTUALLY served each request (provider/model
//! pair passed in by the caller, #807/#705), and it deliberately survives
//! session deletion: it is the cumulative spend history, never deleted.

use chrono::Utc;

use crate::shim::db::repository::encode_time;
use crate::shim::db::store::{optional, value, BrainStore};

/// Append-only spend history over `brain_usage_ledger`.
pub struct UsageLedgerRepository {
    pool: BrainStore,
}

impl UsageLedgerRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Append one served-request row. `cache_read_tokens` is `None` when the
    /// turn reported no cache usage — a different fact from zero.
    #[allow(clippy::too_many_arguments)]
    pub async fn record(
        &self,
        session_id: &str,
        provider: &str,
        model: &str,
        token_count: i64,
        cost: f64,
        cache_read_tokens: Option<i64>,
        prompt_tokens: i64,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "CREATE brain_usage_ledger CONTENT \
                 { session_id: $session_id, provider: $provider, model: $model, \
                 token_count: $tokens, cost: $cost, cache_read_tokens: $cache_read, \
                 prompt_tokens: $prompt, recorded_at: $now };",
            )
            .bind(("session_id", value(session_id.to_string())))
            .bind(("provider", value(provider.to_string())))
            .bind(("model", value(model.to_string())))
            .bind(("tokens", value(token_count)))
            .bind(("cost", value(cost)))
            .bind(("cache_read", optional(cache_read_tokens)))
            .bind(("prompt", value(prompt_tokens)))
            .bind(("now", value(encode_time(Utc::now()))))
            .await
            .map_err(|e| format!("usage ledger record failed: {e}"))?
            .check()
            .map_err(|e| format!("usage ledger record failed: {e}"))?;
        Ok(())
    }
}
