use super::*;
use phoenix_models::PublicDiagnostic;
use phoenix_security::Redactor;
use std::time::Duration;

impl AgentRunner {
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
        std::sync::Arc::make_mut(&mut runner.config).default_model = Some(model_id);
        Ok(runner)
    }

    /// Validate and durably admit one API run: the run row is created with
    /// `run_id` before any work starts, the model is resolved once, and the
    /// admission permit is held by the returned value for the run's lifetime.
    /// `Ok(None)` means the run id was already admitted for the same thread and
    /// input, so no second execution may start.
    async fn admit_api_run(
        &self,
        run_id: RunId,
        thread_id: ThreadId,
        content: &str,
        model: Option<&str>,
    ) -> Result<Option<(Self, tokio::sync::OwnedSemaphorePermit)>> {
        if content.trim().is_empty() || content.len() > 64 * 1024 {
            return Err(PhoenixError::Invalid(
                "content must be non-empty and at most 64 KiB".into(),
            ));
        }
        if let Some(existing) = self.runs().get_run(run_id).await? {
            if existing.thread_id == thread_id.to_string() && existing.input == content {
                return Ok(None);
            }
            return Err(phoenix_core::PhoenixError::Invalid(
                "run id is already bound to a different thread or input".into(),
            ));
        }
        let thread = self
            .conversations()
            .get_thread(thread_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "thread",
                id: thread_id.to_string(),
            })?;
        // Fail closed on an unusable thread workspace before the run row is
        // admitted: an error after admission would leave the caller holding a
        // 202 for a run that can never start.
        let scoped = self.scoped_to_thread_workspace(thread.workspace.as_deref())?;
        let requested = model
            .map(str::to_owned)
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
        let run_permit = self.admit_turn()?;
        self.runs()
            .create_run_with_parent(run_id, thread_id, content, None)
            .await?;
        let mut runner = scoped;
        std::sync::Arc::make_mut(&mut runner.config).default_model = Some(model_id);
        Ok(Some((runner, run_permit)))
    }

    pub async fn start_api_run(
        &self,
        run_id: RunId,
        thread_id: ThreadId,
        content: String,
        model: Option<String>,
    ) -> Result<bool> {
        let Some((runner, run_permit)) = self
            .admit_api_run(run_id, thread_id, &content, model.as_deref())
            .await?
        else {
            return Ok(false);
        };
        tokio::spawn(async move {
            let _run_permit = run_permit;
            if let Err(error) = runner
                .execute_turn_inner(TurnExecution {
                    thread_id,
                    content: &content,
                    attachments: Vec::new(),
                    task_link: None,
                    cancellation: CancellationToken::new(),
                    events: None,
                    parent_run_id: None,
                    run_id_override: Some(run_id),
                    run_precreated: true,
                })
                .await
            {
                tracing::error!(%error, %run_id, "background thread run failed");
            }
        });
        Ok(true)
    }

    /// Admit one API run exactly like [`Self::start_api_run`], but forward the
    /// agent's live events to the caller. The returned receiver is an
    /// observation channel: the run's cancellation token is owned by the run
    /// (registered for explicit cancellation), never by the receiver, so a
    /// caller that drops it - a disconnected SSE client - cannot cancel the
    /// turn. `Ok(None)` means the run was already admitted.
    pub async fn start_api_run_with_events(
        &self,
        run_id: RunId,
        thread_id: ThreadId,
        content: String,
        model: Option<String>,
    ) -> Result<Option<mpsc::Receiver<AgentStreamEvent>>> {
        let Some((runner, run_permit)) = self
            .admit_api_run(run_id, thread_id, &content, model.as_deref())
            .await?
        else {
            return Ok(None);
        };
        let (events, receiver) = mpsc::channel(32);
        tokio::spawn(async move {
            let _run_permit = run_permit;
            let result = runner
                .execute_turn_inner(TurnExecution {
                    thread_id,
                    content: &content,
                    attachments: Vec::new(),
                    task_link: None,
                    cancellation: CancellationToken::new(),
                    events: Some(events.clone()),
                    parent_run_id: None,
                    run_id_override: Some(run_id),
                    run_precreated: true,
                })
                .await;
            let terminal = match result {
                Ok(row) => {
                    // The old direct SSE path reviewed the completed turn; keep
                    // that behavior for the admitted path too.
                    runner.maybe_review_completed_turn(
                        thread_id,
                        Some(run_id.to_string()),
                        content.clone(),
                        extract_message_text(&row.parts),
                    );
                    AgentStreamEvent::Completed {
                        message_id: row.id,
                        run_id: run_id.to_string(),
                    }
                }
                Err(error) => AgentStreamEvent::Error {
                    message: error.public_message(),
                    cancelled: matches!(error, PhoenixError::Cancelled),
                },
            };
            if events.send(terminal).await.is_err() {
                tracing::debug!(%run_id, "the run stream observer was gone before the terminal event");
            }
        });
        Ok(Some(receiver))
    }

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
        // The run row is written below; an unusable thread workspace must be
        // refused before that admission, not inside the spawned segment.
        let scoped = self.runner_for_thread_workspace(thread_id).await?;
        let run_permit = self.admit_turn()?;
        if !self
            .store
            .prepare_browser_run(run_id, thread_id, &content, &model_id)
            .await?
        {
            return Ok(false);
        }
        let mut runner = scoped;
        std::sync::Arc::make_mut(&mut runner.config).default_model = Some(model_id);
        let (tx, rx) = mpsc::channel(32);
        let journal = runner.clone();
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
                .execute_turn_inner(TurnExecution {
                    thread_id,
                    content: &content,
                    attachments: Vec::new(),
                    task_link: None,
                    cancellation: CancellationToken::new(),
                    events: streaming.then(|| tx.clone()),
                    parent_run_id: None,
                    run_id_override: Some(run_id),
                    run_precreated: true,
                })
                .await;
            if let Ok(row) = &result {
                runner.maybe_review_completed_turn(
                    thread_id,
                    Some(run_id.to_string()),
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

    pub async fn resume_browser_approval(&self, approval_id: ApprovalId) -> Result<(RunId, bool)> {
        let run_permit = self.admit_turn()?;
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
