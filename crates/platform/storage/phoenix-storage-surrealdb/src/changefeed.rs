//! Incremental `CHANGEFEED` (`SHOW CHANGES`) cursor store & reader.
//!
//! Avoids full-table scans on local consumer hardware by letting background
//! cognition ("dreaming"), Ebbinghaus decay, and Company/Project `DISKANN`
//! indexers consume only records mutated since their last persisted versionstamp.

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use surrealdb::types::{Datetime, SurrealValue, Value};

use crate::engine::{record_id, value, SurrealEngine};
use crate::error::{SurrealError, SurrealResult};

/// A persisted cursor tracking how far a background consumer has read a table's changefeed.
#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
pub struct ChangefeedCursor {
    pub consumer_id: String,
    pub table_name: String,
    pub last_versionstamp: u64,
    pub updated_at: Datetime,
}

/// One changefeed batch entry returned by `SHOW CHANGES FOR TABLE ...`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangefeedBatch {
    pub versionstamp: u64,
    pub changes: Vec<Json>,
}

/// Manages `changefeed_cursor` records and reads `SHOW CHANGES` batches.
#[derive(Clone)]
pub struct ChangefeedPipeline {
    engine: SurrealEngine,
}

impl ChangefeedPipeline {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    /// Fetch the last persisted versionstamp for `(consumer_id, table_name)`, or `0` if none.
    pub async fn get_cursor(&self, consumer_id: &str, table_name: &str) -> SurrealResult<u64> {
        let rows: Vec<ChangefeedCursor> = self
            .engine
            .query_with(
                "SELECT consumer_id, table_name, last_versionstamp, updated_at \
                 FROM changefeed_cursor \
                 WHERE consumer_id = $consumer AND table_name = $table LIMIT 1;",
                vec![
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                ],
            )
            .await?;
        Ok(rows.first().map(|r| r.last_versionstamp).unwrap_or(0))
    }

    /// Persist the consumer's new versionstamp checkpoint.
    pub async fn advance_cursor(
        &self,
        consumer_id: &str,
        table_name: &str,
        versionstamp: u64,
    ) -> SurrealResult<()> {
        let key = format!("{consumer_id}::{table_name}");
        let id = record_id("changefeed_cursor", key);
        self.engine
            .execute_with(
                "UPSERT $id CONTENT { \
                    consumer_id: $consumer, \
                    table_name: $table, \
                    last_versionstamp: $vs, \
                    updated_at: time::now() \
                 };",
                vec![
                    ("id", value(id)),
                    ("consumer", value(consumer_id.to_string())),
                    ("table", value(table_name.to_string())),
                    ("vs", value(versionstamp as i64)),
                ],
            )
            .await
    }

    /// Read up to `limit` changefeed entries for `table_name` since `since_versionstamp`.
    ///
    /// Note: `table_name` is validated to contain only ASCII alphanumeric/underscore
    /// characters before interpolating into `SHOW CHANGES FOR TABLE`.
    pub async fn read_changes_since(
        &self,
        table_name: &str,
        since_versionstamp: u64,
        limit: usize,
    ) -> SurrealResult<Vec<ChangefeedBatch>> {
        if !table_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
            || table_name.is_empty()
        {
            return Err(SurrealError::Query(format!(
                "invalid table name for SHOW CHANGES: `{table_name}`"
            )));
        }
        let capped = limit.clamp(1, 500);
        let sql = format!(
            "SHOW CHANGES FOR TABLE {table_name} SINCE {since_versionstamp} LIMIT {capped};"
        );
        let raw: Vec<Value> = self.engine.query_with(&sql, vec![]).await?;
        let mut out = Vec::with_capacity(raw.len());
        for entry in raw {
            let json = entry.into_json_value();
            let vs = json
                .get("versionstamp")
                .and_then(|v| v.as_u64())
                .unwrap_or(since_versionstamp);
            let changes = json
                .get("changes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            out.push(ChangefeedBatch {
                versionstamp: vs,
                changes,
            });
        }
        Ok(out)
    }

    /// Convenience helper: read the next batch from the stored cursor, invoke `handler`,
    /// and advance the cursor to the highest observed versionstamp + 1.
    pub async fn poll_and_advance<F, Fut>(
        &self,
        consumer_id: &str,
        table_name: &str,
        limit: usize,
        handler: F,
    ) -> SurrealResult<usize>
    where
        F: FnOnce(Vec<ChangefeedBatch>) -> Fut,
        Fut: std::future::Future<Output = SurrealResult<()>>,
    {
        let cursor = self.get_cursor(consumer_id, table_name).await?;
        let batches = self.read_changes_since(table_name, cursor, limit).await?;
        if batches.is_empty() {
            return Ok(0);
        }
        let max_vs = batches.iter().map(|b| b.versionstamp).max().unwrap_or(cursor);
        let count = batches.len();
        handler(batches).await?;
        self.advance_cursor(consumer_id, table_name, max_vs.saturating_add(1))
            .await?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SurrealConfig;

    #[tokio::test]
    async fn changefeed_cursor_and_show_changes_advance_incrementally() {
        let engine = SurrealEngine::open(SurrealConfig::memory()).await.unwrap();
        let pipeline = ChangefeedPipeline::new(engine.clone());

        engine
            .execute_with(
                "CREATE memory_item:cf1 CONTENT { record_id: 'cf1', owner_id: 'alice', scope: 'global', memory_type: 'fact', content: 'changefeed test', created_at: time::now(), updated_at: time::now() };",
                vec![],
            )
            .await
            .unwrap();

        let processed = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |batches| async move {
                assert!(!batches.is_empty());
                Ok(())
            })
            .await
            .unwrap();
        assert!(processed >= 1);

        let cursor_after = pipeline.get_cursor("dreamer_v1", "memory_item").await.unwrap();
        assert!(cursor_after >= 1);

        // Second poll with no new writes should return 0.
        let processed_again = pipeline
            .poll_and_advance("dreamer_v1", "memory_item", 50, |_| async move { Ok(()) })
            .await
            .unwrap();
        assert_eq!(processed_again, 0);
    }
}
