use super::builder::AgentService;
use super::types::*;
use crate::agent::error::{AgentError, Result};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

impl AgentService {
    pub async fn send_message(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
    ) -> Result<AgentResponse> {
        self.send_message_with_display(session_id, user_message, None, model)
            .await
    }

    #[tracing::instrument(skip_all, fields(session_id = %session_id, channel = "direct"))]
    pub async fn send_message_with_display(
        &self,
        session_id: Uuid,
        user_message: String,
        display_text: Option<String>,
        model: Option<String>,
    ) -> Result<AgentResponse> {
        let turn_started_at = std::time::Instant::now();
        let (_model_name, request, message_service, session_service) = self
            .prepare_message_context_with_display(session_id, user_message, display_text, model)
            .await?;

        let provider = self.provider_for_session(session_id);
        let response = provider
            .complete(request)
            .await
            .map_err(AgentError::Provider)?;

        let assistant_text = Self::extract_text_from_response(&response);

        let assistant_db_msg = message_service
            .create_message(session_id, "assistant".to_string(), assistant_text.clone())
            .await
            .map_err(AgentError::db)?;

        let billable_input = response.usage.input_tokens
            + response.usage.cache_creation_tokens
            + response.usage.cache_read_tokens;
        let total_tokens = billable_input + response.usage.output_tokens;
        let cost = self
            .provider_for_session(session_id)
            .calculate_cost_with_cache(
                &response.model,
                response.usage.input_tokens,
                response.usage.output_tokens,
                response.usage.cache_creation_tokens,
                response.usage.cache_read_tokens,
            );
        let cost = response.usage.cost_usd.unwrap_or(cost);

        message_service
            .update_message_usage(
                assistant_db_msg.id,
                crate::services::message::MessageUsage {
                    token_count: total_tokens as i64,
                    cost,
                    input_tokens: Some(billable_input as i64),
                    cache_creation_tokens: Some(response.usage.cache_creation_tokens as i64),
                    cache_read_tokens: Some(response.usage.cache_read_tokens as i64),
                    duration_secs: Some(turn_started_at.elapsed().as_secs() as i64),
                },
            )
            .await
            .map_err(AgentError::db)?;

        session_service
            .update_session_usage(
                session_id,
                total_tokens as i64,
                cost,
                &self.provider_name_for_session(session_id),
                &self.provider_model_for_session(session_id),
                if response.usage.cache_read_unreported {
                    None
                } else {
                    Some(response.usage.cache_read_tokens as i64)
                },
                Some(billable_input as i64),
            )
            .await
            .map_err(AgentError::db)?;

        Ok(AgentResponse {
            message_id: assistant_db_msg.id,
            content: assistant_text,
            stop_reason: response.stop_reason,
            context_tokens: response.usage.input_tokens,
            usage: response.usage,
            tokens_per_second: None,
            cost,
            model: response.model,
            provider_name: self.provider_name_for_session(session_id),
            started_on_session_provider: true,
        })
    }

    #[tracing::instrument(skip_all, fields(session_id = %session_id, channel = "streaming"))]
    pub async fn send_message_streaming(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
    ) -> Result<AgentStreamResponse> {
        let (model_name, request, _message_service, _session_service) = self
            .prepare_message_context(session_id, user_message, model)
            .await?;

        let request = request.with_streaming();

        let provider = self.provider_for_session(session_id);
        let stream = provider
            .stream(request)
            .await
            .map_err(AgentError::Provider)?;
        tracing::info!(
            "Streaming call served: session={} {} model='{}'",
            session_id,
            provider.provenance_label(),
            provider.served_model(&model_name),
        );

        Ok(AgentStreamResponse {
            session_id,
            message_id: Uuid::new_v4(),
            stream,
            model: model_name,
        })
    }

    pub async fn send_message_with_tools(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
    ) -> Result<AgentResponse> {
        self.send_message_with_tools_and_mode(session_id, user_message, model, None)
            .await
    }

    pub async fn send_message_with_tools_and_mode(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
    ) -> Result<AgentResponse> {
        self.run_tool_loop(
            session_id,
            user_message,
            None,
            model,
            cancel_token,
            None,
            None,
            "tui",
            None,
            None,
            Some(PendingOrigin::User),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_message_with_tools_and_callback(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        override_approval_callback: Option<ApprovalCallback>,
        override_progress_callback: Option<ProgressCallback>,
        channel: &str,
        channel_chat_id: Option<&str>,
        channel_thread_id: Option<&str>,
    ) -> Result<AgentResponse> {
        self.run_tool_loop(
            session_id,
            user_message,
            None,
            model,
            cancel_token,
            override_approval_callback,
            override_progress_callback,
            channel,
            channel_chat_id,
            channel_thread_id,
            Some(PendingOrigin::User),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn resume_interrupted_turn(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        override_approval_callback: Option<ApprovalCallback>,
        override_progress_callback: Option<ProgressCallback>,
        channel: &str,
        channel_chat_id: Option<&str>,
    ) -> Result<AgentResponse> {
        self.run_tool_loop(
            session_id,
            user_message,
            None,
            model,
            cancel_token,
            override_approval_callback,
            override_progress_callback,
            channel,
            channel_chat_id,
            None,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_push_turn(
        &self,
        session_id: Uuid,
        user_message: String,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        override_approval_callback: Option<ApprovalCallback>,
        override_progress_callback: Option<ProgressCallback>,
        channel: &str,
        channel_chat_id: Option<&str>,
        channel_thread_id: Option<&str>,
    ) -> Result<AgentResponse> {
        self.run_tool_loop(
            session_id,
            user_message,
            None,
            model,
            cancel_token,
            override_approval_callback,
            override_progress_callback,
            channel,
            channel_chat_id,
            channel_thread_id,
            Some(PendingOrigin::System),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn send_message_with_tools_and_display(
        &self,
        session_id: Uuid,
        user_message: String,
        display_text: Option<String>,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        override_approval_callback: Option<ApprovalCallback>,
        override_progress_callback: Option<ProgressCallback>,
        channel: &str,
        channel_chat_id: Option<&str>,
        channel_thread_id: Option<&str>,
    ) -> Result<AgentResponse> {
        self.run_tool_loop(
            session_id,
            user_message,
            display_text,
            model,
            cancel_token,
            override_approval_callback,
            override_progress_callback,
            channel,
            channel_chat_id,
            channel_thread_id,
            Some(PendingOrigin::User),
        )
        .await
    }
}
