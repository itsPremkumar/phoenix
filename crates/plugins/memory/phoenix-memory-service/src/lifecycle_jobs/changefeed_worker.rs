use phoenix_storage_surrealdb::changefeed::ChangefeedPipeline;
use phoenix_storage_surrealdb::engine::SurrealEngine;
use phoenix_storage_surrealdb::error::SurrealResult;

pub struct IncrementalMemoryWorker {
    pipeline: ChangefeedPipeline,
    consumer_id: String,
}

impl IncrementalMemoryWorker {
    pub fn new(engine: SurrealEngine, consumer_id: impl Into<String>) -> Self {
        Self {
            pipeline: ChangefeedPipeline::new(engine),
            consumer_id: consumer_id.into(),
        }
    }

    pub async fn step<F, Fut>(&self, batch_limit: usize, on_batch: F) -> SurrealResult<usize>
    where
        F: FnOnce(Vec<phoenix_storage_surrealdb::changefeed::ChangefeedBatch>) -> Fut,
        Fut: std::future::Future<Output = SurrealResult<()>>,
    {
        let outcome = self
            .pipeline
            .poll_and_advance(&self.consumer_id, "memory_item", batch_limit, on_batch)
            .await?;
        Ok(outcome.processed)
    }
}

pub struct IncrementalGraphCommunityWorker {
    pipeline: ChangefeedPipeline,
    consumer_id: String,
}

impl IncrementalGraphCommunityWorker {
    pub fn new(engine: SurrealEngine, consumer_id: impl Into<String>) -> Self {
        Self {
            pipeline: ChangefeedPipeline::new(engine),
            consumer_id: consumer_id.into(),
        }
    }

    pub async fn step<F, Fut>(&self, batch_limit: usize, on_dirty: F) -> SurrealResult<usize>
    where
        F: FnOnce(usize) -> Fut,
        Fut: std::future::Future<Output = SurrealResult<()>>,
    {
        let mut total = 0usize;
        let entity_batches = self
            .pipeline
            .poll_and_advance(
                &format!("{}:entity", self.consumer_id),
                "graph_entity",
                batch_limit,
                |batches| async move {
                    let _ = batches.len();
                    Ok(())
                },
            )
            .await?
            .processed;
        total += entity_batches;

        let edge_batches = self
            .pipeline
            .poll_and_advance(
                &format!("{}:edge", self.consumer_id),
                "graph_edge",
                batch_limit,
                |batches| async move {
                    let _ = batches.len();
                    Ok(())
                },
            )
            .await?
            .processed;
        total += edge_batches;

        if total > 0 {
            on_dirty(total).await?;
        }
        Ok(total)
    }
}
