//! Durable browser observation. HTTP connections never own or restart the agent loop.

use super::*;
use phoenix_models::PublicDiagnostic;
use phoenix_security::Redactor;
use std::time::Duration;

impl AgentRunner {
    /// Resolve and apply an explicitly requested model to a runner clone.
    ///
    /// The override is per-run: shared server configuration and sibling turns keep
    /// their configured default. Unknown models and disabled providers are refused
    /// before execution instead of silently falling back to another model.
    pub fn with_model_override(&self, requested: &str) -> Result<Self> {
        let requested = requested.trim();
        if requested.is_empty() || requested.len() > 256 {
            return Err(PhoenixError::Invalid(
                "model override must contain between 1 and 256 bytes".into(),
            ));
        }
        let model_id = self.config.resolve_model_id(requested).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{requested}`"))
        })?;
        let descriptor = self.models.registry().get(&model_id).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{model_id}`"))
        })?;
        if !self
            .config
            .providers
            .iter()
            .any(|provider| provider.id == descriptor.provider && provider.enabled)
        {
            return Err(PhoenixError::Unavailable(format!(
                "provider `{}` is not enabled",
                descriptor.provider
            )));
        }
        let mut runner = self.clone();
        runner.config.default_model = Some(model_id);
        Ok(runner)
    }

    /// Admit a thread run through the configured conversation and run repositories,
    /// then execute it independently of the HTTP connection. Unlike the browser
    /// transport adapter below, this path remains on the selected primary database.
    pub async fn start_api_run(
        &self,
        run_id: RunId,
        thread_id: ThreadId,
        content: String,
        model: Option<String>,
    ) -> Result<bool> {
        if content.trim().is_empty() || content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "content must be non-empty and at most 64 KiB".into(),
            ));
        }
        if let Some(existing) = self.runs().get_run(run_id).await? {
            if existing.thread_id == thread_id.to_string() && existing.input == content {
                return Ok(false);
            }
            return Err(phoenix_core::PhoenixError::Invalid(
                "run id is already bound to a different thread or input".into(),
            ));
        }
        if self.conversations().get_thread(thread_id).await?.is_none() {
            return Err(PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            });
        }
        let requested = model
            .or_else(|| self.config.default_model.clone())
            .ok_or_else(|| PhoenixError::Config("no default model is configured".into()))?;
        let model_id = self.config.resolve_model_id(&requested).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{requested}`"))
        })?;
        let descriptor = self.models.registry().get(&model_id).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{model_id}`"))
        })?;
        if !self
            .config
            .providers
            .iter()
            .any(|provider| provider.id == descriptor.provider && provider.enabled)
        {
            return Err(PhoenixError::Unavailable(format!(
                "provider `{}` is not enabled",
                descriptor.provider
            )));
        }
        let run_permit = self
            .run_admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| phoenix_core::PhoenixError::RateLimited {
                provider: "gateway_run_capacity_exhausted".into(),
                retry_after_ms: 1_000,
            })?;
        self.runs()
            .create_run_with_parent(run_id, thread_id, &content, None)
            .await?;
        let mut runner = self.clone();
        runner.config.default_model = Some(model_id);
        tokio::spawn(async move {
            let _run_permit = run_permit;
            if let Err(error) = runner
                .execute_turn_inner(
                    thread_id,
                    &content,
                    Vec::new(),
                    None,
                    CancellationToken::new(),
                    None,
                    None,
                    Some(run_id),
                    true,
                )
                .await
            {
                tracing::error!(%error, %run_id, "background thread run failed");
            }
        });
        Ok(true)
    }

    /// Start a browser turn once, returning after durable admission. Retrying the same ID
    /// and body only observes the accepted run, including when it has already finished.
    pub async fn start_browser_run(
        &self,
        run_id: RunId,
        thread_id: ThreadId,
        content: String,
        model: Option<String>,
    ) -> Result<bool> {
        if content.trim().is_empty() || content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "content must be non-empty and at most 64 KiB".into(),
            ));
        }
        let requested = model
            .or_else(|| self.config.default_model.clone())
            .ok_or_else(|| PhoenixError::Config("no default model is configured".into()))?;
        let model_id = self.config.resolve_model_id(&requested).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{requested}`"))
        })?;
        let descriptor = self.models.registry().get(&model_id).ok_or_else(|| {
            PhoenixError::Invalid(format!("unknown configured model `{model_id}`"))
        })?;
        if !self
            .config
            .providers
            .iter()
            .any(|provider| provider.id == descriptor.provider && provider.enabled)
        {
            return Err(PhoenixError::Unavailable(format!(
                "provider `{}` is not enabled",
                descriptor.provider
            )));
        }
        let streaming = descriptor.kind != phoenix_core::ProviderKind::Gemini
            && descriptor.capabilities.streaming != phoenix_core::CapabilityState::Unsupported;
        let run_permit = self
            .run_admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| phoenix_core::PhoenixError::RateLimited {
                provider: "gateway_run_capacity_exhausted".into(),
                retry_after_ms: 1_000,
            })?;
        if !self
            .store
            .prepare_browser_run(run_id, thread_id, &content, &model_id)
            .await?
        {
            return Ok(false);
        }
        let mut runner = self.clone();
        runner.config.default_model = Some(model_id);
        let (tx, rx) = mpsc::channel(32);
        let journal = runner.clone();
        // This receiver is a database writer, not the HTTP body. Disconnects do not cancel it.
        tokio::spawn(async move {
            journal
                .journal_browser_stream(run_id, run_id.to_string(), rx)
                .await;
        });
        tokio::spawn(async move {
            let _run_permit = run_permit;
            if !streaming {
                let _ = tx
                    .send(AgentStreamEvent::Started {
                        run_id: run_id.to_string(),
                    })
                    .await;
            }
            let result = runner
                .execute_turn_inner(
                    thread_id,
                    &content,
                    Vec::new(),
                    None,
                    CancellationToken::new(),
                    streaming.then(|| tx.clone()),
                    None,
                    Some(run_id),
                    true,
                )
                .await;
            if let Ok(row) = &result {
                runner.maybe_review_completed_turn(
                    thread_id,
                    content,
                    extract_message_text(&row.parts),
                );
                if !streaming {
                    let _ = tx
                        .send(AgentStreamEvent::TextDelta {
                            run_id: run_id.to_string(),
                            text: extract_message_text(&row.parts).unwrap_or_default(),
                        })
                        .await;
                }
            }
            runner.finish_browser_segment(run_id, result, &tx).await;
        });
        Ok(true)
    }

    /// Continue an already decided exact call in the background, on the same run and model.
    /// The normal consume transaction still fences the actual tool execution.
    pub async fn resume_browser_approval(&self, approval_id: ApprovalId) -> Result<(RunId, bool)> {
        let run_permit = self
            .run_admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| PhoenixError::RateLimited {
                provider: "gateway_run_capacity_exhausted".into(),
                retry_after_ms: 1_000,
            })?;
        let (run_id, claimed) = self.store.prepare_browser_resume(approval_id).await?;
        if !claimed {
            return Ok((run_id, false));
        }
        let run = self
            .store
            .get_run(run_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "run",
                id: run_id.to_string(),
            })?;
        let streaming = run
            .model
            .as_deref()
            .and_then(|model| self.models.registry().get(model))
            .is_none_or(|model| {
                model.kind != phoenix_core::ProviderKind::Gemini
                    && model.capabilities.streaming != phoenix_core::CapabilityState::Unsupported
            });
        let (tx, rx) = mpsc::channel(32);
        let journal = self.clone();
        tokio::spawn(async move {
            journal
                .journal_browser_stream(run_id, approval_id.to_string(), rx)
                .await;
        });
        let runner = self.clone();
        tokio::spawn(async move {
            let _run_permit = run_permit;
            let result = runner
                .resume_approved_call_inner(approval_id, streaming.then(|| tx.clone()))
                .await;
            if !streaming {
                if let Ok(row) = &result {
                    let _ = tx
                        .send(AgentStreamEvent::TextDelta {
                            run_id: run_id.to_string(),
                            text: extract_message_text(&row.parts).unwrap_or_default(),
                        })
                        .await;
                }
            }
            runner.finish_browser_segment(run_id, result, &tx).await;
        });
        Ok((run_id, true))
    }

    pub fn browser_redactor(&self) -> Redactor {
        let mut redactor = Redactor::new();
        for provider in &self.config.providers {
            redactor.register_secret(provider.api_key.expose());
        }
        if let Some(token) = &self.config.server.api_token {
            redactor.register_secret(token.expose());
        }
        redactor
    }

    async fn finish_browser_segment(
        &self,
        run: RunId,
        result: Result<MessageRow>,
        tx: &mpsc::Sender<AgentStreamEvent>,
    ) {
        match result {
            Ok(row) => {
                let _ = tx
                    .send(AgentStreamEvent::Completed {
                        message_id: row.id,
                        run_id: run.to_string(),
                    })
                    .await;
            }
            Err(error) => {
                let diagnostic = PublicDiagnostic::from_error(&error, &self.browser_redactor());
                let _ = self
                    .store
                    .append_event(&EventRow {
                        id: EventId::new().to_string(),
                        run_id: run.to_string(),
                        seq: 0,
                        kind: "chat.error".into(),
                        severity: Severity::Warn.as_str().into(),
                        message: diagnostic.message.clone(),
                        payload: serde_json::to_string(&diagnostic).unwrap_or_else(|_| "{}".into()),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    })
                    .await;
                if !matches!(&error, PhoenixError::ApprovalRequired { .. }) {
                    // Includes errors occurring before the loop acquired its active guard.
                    if let Ok(Some(row)) = self.store.get_run(run).await {
                        if RunState::parse(&row.state).is_some_and(|state| !state.is_terminal()) {
                            let terminal = if matches!(&error, PhoenixError::Cancelled) {
                                RunState::Cancelled
                            } else {
                                RunState::Failed
                            };
                            let _ = self
                                .store
                                .transition_run_state_with_error(
                                    run,
                                    terminal,
                                    Some(diagnostic.message.clone()),
                                )
                                .await;
                        }
                    }
                    let _ = self
                        .store
                        .set_run_failure_class(run, phoenix_core::classify(&error).as_str())
                        .await;
                }
                let _ = tx
                    .send(AgentStreamEvent::Error {
                        message: diagnostic.message,
                        cancelled: matches!(&error, PhoenixError::Cancelled),
                    })
                    .await;
            }
        }
    }

    async fn append_browser_event(
        &self,
        run: RunId,
        mut payload: serde_json::Value,
        redactor: &Redactor,
    ) -> Result<()> {
        payload["run_id"] = json!(run);
        if payload["type"] == "error" {
            if let Some(error) = self.store.latest_run_event_kind(run, "chat.error").await? {
                payload["diagnostic"] = serde_json::from_str(&error.payload)?;
            }
        }
        let payload = redactor.redact_json(&payload);
        let kind = payload["type"].as_str().unwrap_or("progress");
        self.store
            .append_event(&EventRow {
                id: EventId::new().to_string(),
                run_id: run.to_string(),
                seq: 0,
                kind: "chat.stream".into(),
                severity: Severity::Info.as_str().into(),
                message: format!("Browser run event: {kind}"),
                payload: payload.to_string(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await?;
        Ok(())
    }

    async fn journal_browser_stream(
        &self,
        run: RunId,
        segment_id: String,
        mut rx: mpsc::Receiver<AgentStreamEvent>,
    ) {
        let redactor = self.browser_redactor();
        let mut text = String::new();
        let mut flush = tokio::time::interval(Duration::from_millis(80));
        let result: Result<()> = async {
            loop {
                let event = tokio::select! {
                    event = rx.recv() => event,
                    _ = flush.tick(), if !text.is_empty() => {
                        self.append_browser_event(run, json!({"type":"text_delta", "text":std::mem::take(&mut text)}), &redactor).await?;
                        continue;
                    }
                };
                match event {
                    Some(AgentStreamEvent::TextDelta { text: delta, .. }) => {
                        text.push_str(&delta);
                        if text.len() >= 4096 {
                            self.append_browser_event(run, json!({"type":"text_delta", "text":std::mem::take(&mut text)}), &redactor).await?;
                        }
                    }
                    other => {
                        if !text.is_empty() {
                            self.append_browser_event(run, json!({"type":"text_delta", "text":std::mem::take(&mut text)}), &redactor).await?;
                        }
                        match other {
                            Some(event) => self.append_browser_event(run, serde_json::to_value(event)?, &redactor).await?,
                            None => break,
                        }
                    }
                }
            }
            self.store.append_event(&EventRow {
                id: EventId::new().to_string(), run_id: run.to_string(), seq: 0,
                kind: "chat.closed".into(), severity: Severity::Info.as_str().into(),
                message: "Browser observation segment finished".into(), payload: json!({"segment_id":segment_id}).to_string(),
                created_at: chrono::Utc::now().to_rfc3339(),
            }).await?;
            Ok(())
        }.await;
        if let Err(error) = result {
            tracing::error!(%error, run_id = %run, "could not journal the browser run; stopping execution");
            let _ = self.request_run_cancellation(run).await;
        }
    }
}
