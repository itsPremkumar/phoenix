use phoenix_memory::cognition_engine::graph::CognitionLlm;
use phoenix_models::ChatRequest;

use crate::{Message, ModelRouter};

pub(super) struct RouterLlm {
    models: ModelRouter,
    model: String,
}

impl RouterLlm {
    pub(super) fn new(models: ModelRouter, model: String) -> Self {
        Self { models, model }
    }
}

#[async_trait::async_trait]
impl CognitionLlm for RouterLlm {
    async fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        let request = ChatRequest::new(
            self.model.clone(),
            vec![Message::system(system), Message::user(user)],
        )
        .with_max_tokens(1024);
        match tokio::time::timeout(
            std::time::Duration::from_secs(60),
            self.models.complete_auxiliary(&request, Some(&self.model)),
        )
        .await
        {
            Ok(Ok(response)) => Ok(response.content),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("the cognition call exceeded its 60s budget".to_string()),
        }
    }
}
