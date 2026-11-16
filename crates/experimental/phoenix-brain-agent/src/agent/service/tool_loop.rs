use super::builder::AgentService;
use super::compaction_notice::CompactionNotifier;
use super::failure_window;
use super::types::*;
use crate::agent::context::AgentContext;
use crate::agent::error::{AgentError, Result};
use crate::provider::{ContentBlock, LLMRequest, LLMResponse, Message, Role};
use crate::tools::ToolExecutionContext;
use crate::shim::services::{MessageService, SessionService};
use serde_json::Value;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const STICKY_FALLBACK_THRESHOLD: u32 = 4;

pub const DEFAULT_TIME_MARKER_INTERVAL_SECS: u64 = 900;

pub(crate) const PHANTOM_RETRY_ENFORCEMENT_ALERT: &str =
    "Phantom tool calls detected: retrying with enforcement";
pub(crate) const SELF_HEAL_BUDGET_ROLLED_ALERT: &str =
    "Self-heal retry budget rolled: forcing another retry";
pub(crate) const SELF_HEAL_EXHAUSTED_ALERT: &str =
    "Self-heal exhausted: the model kept narrating without calling tools; ending the turn.";
pub(crate) const ACCOUNT_ROTATION_ALERT: &str =
    "Account rotation mid-task: retrying with continuation context";
pub(crate) const CONTINUATION_EMPTY_ALERT: &str =
    "Continuation added nothing: retrying with an anchored prompt";
pub(crate) const EMPTY_ANSWER_ANALYSIS_ALERT: &str =
    "Empty answer after data fetch: nudging the model to write the analysis";

pub(crate) fn check_intra_turn_time_marker(
    last_marker: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
    interval_secs: u64,
    brain_dir: Option<&std::path::Path>,
) -> Option<(String, chrono::DateTime<chrono::Utc>)> {
    if interval_secs == 0 {
        return None;
    }
    let elapsed = (now - last_marker).num_seconds();
    if elapsed >= interval_secs as i64 {
        let tz_info = brain_dir
            .and_then(|dir| crate::timezone::GLOBAL_TZ_CACHE.resolve_from_brain_dir(dir));
        let time_str = match tz_info {
            Some(ref info) => info.format_dual_time(&now),
            None => crate::timezone::format_utc_time(&now),
        };
        Some((format!("[System: Current time: {time_str}]"), now))
    } else {
        None
    }
}

pub(crate) fn is_implausible_token_report(
    local_estimate: usize,
    tool_tokens: usize,
    reported: usize,
) -> bool {
    let expected = local_estimate + tool_tokens;
    expected >= 1000 && reported > expected.saturating_mul(2)
}

fn emit_retry_notices(
    provider: &std::sync::Arc<dyn crate::provider::Provider>,
    session_id: Uuid,
    progress_callback: Option<&ProgressCallback>,
) {
    let notices = provider.take_retry_notices();
    let Some(cb) = progress_callback else {
        return;
    };
    for (attempt, max, reason) in notices {
        cb(
            session_id,
            ProgressEvent::RetryAttempt {
                attempt,
                max,
                reason,
            },
        );
    }
}

pub(crate) fn refresh_cli_flags(
    provider: &std::sync::Arc<dyn crate::provider::Provider>,
    is_cli_provider: &mut bool,
    cli_owns_context: &mut bool,
) {
    let now_cli = provider.cli_handles_tools();
    let now_owns_context = provider.cli_manages_context();
    if now_cli != *is_cli_provider || now_owns_context != *cli_owns_context {
        tracing::info!(
            "Provider swap changed tool ownership: cli_handles_tools {} -> {}, \
             cli_manages_context {} -> {} (active '{}'). Tool calls will be {} this turn.",
            *is_cli_provider,
            now_cli,
            *cli_owns_context,
            now_owns_context,
            provider
                .active_subprovider_name()
                .unwrap_or_else(|| provider.name().to_string()),
            if now_cli {
                "rendered only (the CLI ran them)"
            } else {
                "executed by OpenCrabs"
            },
        );
    }
    *is_cli_provider = now_cli;
    *cli_owns_context = now_owns_context;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenReport {
    Adopt(usize),
    RejectImplausible,
    BelowSanityFloor,
    ImplausibleDrop,
}

pub(crate) fn evaluate_token_report(
    local_estimate: usize,
    tool_tokens: usize,
    reported: usize,
) -> TokenReport {
    const MIN_SANE: usize = 100;
    const MAX_DROP_RATIO: f64 = 0.2;
    const IMPLAUSIBILITY_DRIFT_FLOOR: f64 = 5000.0;

    if reported < MIN_SANE {
        return TokenReport::BelowSanityFloor;
    }
    if (reported as f64) < local_estimate as f64 * MAX_DROP_RATIO {
        return TokenReport::ImplausibleDrop;
    }
    let drift = (local_estimate as f64 - reported as f64).abs();
    if drift > IMPLAUSIBILITY_DRIFT_FLOOR
        && is_implausible_token_report(local_estimate, tool_tokens, reported)
    {
        return TokenReport::RejectImplausible;
    }
    TokenReport::Adopt(reported)
}

const MIN_ACTIVE_SECS_FOR_TOK_S: f64 = 0.3;

const MAX_PLAUSIBLE_TOK_S: f64 = 2000.0;

pub(crate) fn compute_streaming_tok_per_sec(
    total_output_tokens: u32,
    active_secs: f64,
) -> Option<f64> {
    if total_output_tokens == 0 || active_secs < MIN_ACTIVE_SECS_FOR_TOK_S {
        return None;
    }
    let rate = total_output_tokens as f64 / active_secs;
    if rate.is_finite() && rate <= MAX_PLAUSIBLE_TOK_S {
        Some(rate)
    } else {
        None
    }
}

pub(crate) fn guard_cross_provider_model_leak(
    resolved: String,
    provider_default: &str,
    supported: &[String],
) -> (String, Option<String>) {
    if supported.is_empty() || supported.iter().any(|m| m == &resolved) {
        (resolved, None)
    } else {
        (provider_default.to_string(), Some(resolved))
    }
}

pub(crate) fn build_tool_result_content(
    success: bool,
    error: Option<String>,
    output: &str,
) -> String {
    if success {
        output.to_string()
    } else {
        let mut msg =
            strip_ansi_output(&error.unwrap_or_else(|| "Tool execution failed".to_string()));
        if !output.is_empty() {
            let captured: String = strip_ansi_output(output).chars().take(8000).collect();
            msg.push_str("\n\n-- output captured before error --\n");
            msg.push_str(&captured);
            if output.len() > 8000 {
                msg.push_str("\n... (output truncated)");
            }
        }
        msg
    }
}

pub(crate) fn strip_ansi_output(raw: &str) -> String {
    strip_ansi::strip_ansi(raw)
}

pub(crate) fn is_duplicate_iteration_text(accumulated: &str, candidate: &str) -> bool {
    let trimmed = candidate.trim();
    !trimmed.is_empty() && accumulated.contains(trimmed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RepeatLoopAction {
    Continue,
    Nudge,
    Break,
}

pub(crate) fn repeat_loop_action(
    recent: &[String],
    current: &str,
    window: usize,
    nudge_at: usize,
    break_at: usize,
    already_nudged: bool,
) -> RepeatLoopAction {
    let start = recent.len().saturating_sub(window);
    let repeat_in_window = recent[start..]
        .iter()
        .filter(|c| c.as_str() == current)
        .count();
    if already_nudged {
        if repeat_in_window >= break_at {
            RepeatLoopAction::Break
        } else {
            RepeatLoopAction::Continue
        }
    } else if repeat_in_window >= nudge_at {
        RepeatLoopAction::Nudge
    } else {
        RepeatLoopAction::Continue
    }
}

pub(crate) fn extract_path_for_recent_buffer(
    tool_name: &str,
    input: &Value,
    working_directory: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let raw_path = match tool_name {
        "read_file" | "edit_file" | "write_file" | "ls" | "grep" => {
            input.get("path").and_then(|v| v.as_str())?
        }
        _ => return None,
    };
    if raw_path.trim().is_empty() {
        return None;
    }
    Some(crate::tools::error::resolve_tool_path(
        raw_path,
        working_directory,
    ))
}

struct FallbackProviderGuard<'a> {
    service: &'a AgentService,
    session_id: Uuid,
    original: Option<Arc<dyn crate::provider::Provider>>,
}

impl Drop for FallbackProviderGuard<'_> {
    fn drop(&mut self) {
        if let Some(original) = self.original.take() {
            let model = original
                .active_subprovider_model()
                .unwrap_or_else(|| original.default_model().to_string());
            self.service
                .swap_provider_for_session(self.session_id, original, model);
        }
    }
}

pub fn is_user_correction(msg: &str) -> bool {
    let len = msg.len();
    if !(2..=500).contains(&len) {
        return false;
    }
    let lower: String = msg.chars().take(300).collect::<String>().to_lowercase();
    const PATTERNS: &[&str] = &[
        "no,",
        "no.",
        "no!",
        "no that",
        "no not",
        "nope",
        "wrong",
        "that's not",
        "thats not",
        "not what i",
        "try again",
        "redo",
        "revert",
        "undo",
        "you broke",
        "broke it",
        "doesn't work",
        "doesnt work",
        "didn't work",
        "didnt work",
        "not working",
        "stop",
        "don't do",
        "dont do",
        "i said",
        "i asked",
        "that's wrong",
        "thats wrong",
        "not correct",
        "fix it",
        "fix this",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

impl AgentService {
    pub(crate) fn skill_inventory_for_session(&self, session_id: Uuid) -> Vec<String> {
        let active: std::collections::BTreeSet<String> = self
            .active_skills_for_session(session_id)
            .into_iter()
            .collect();
        let seen: std::collections::BTreeSet<String> =
            crate::tools::seen_skills::seen_for_session(session_id)
                .into_iter()
                .collect();
        active.union(&seen).cloned().collect()
    }

    async fn continuation_prompt(
        &self,
        session_id: Uuid,
        kind: super::compaction_prompts::CompactionKind,
    ) -> String {
        crate::tools::seen_skills::note_compaction(session_id);
        let skills = self.skill_inventory_for_session(session_id);
        tracing::debug!("continuation_prompt({kind:?}): skill inventory stamp = {skills:?}");
        super::compaction_prompts::append_skill_stamp(
            super::compaction_prompts::build_continuation(
                kind,
                self.silent_compaction,
                self.auto_approve_tools,
                super::compaction_prompts::PlanRecovery::for_session(session_id).await,
            ),
            &skills,
        )
    }

    #[allow(clippy::too_many_arguments)]
    #[tracing::instrument(skip_all, fields(session_id = %session_id, channel))]
    pub(super) async fn run_tool_loop(
        &self,
        session_id: Uuid,
        user_message: String,
        display_text_override: Option<String>,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        override_approval_callback: Option<ApprovalCallback>,
        override_progress_callback: Option<ProgressCallback>,
        channel: &str,
        channel_chat_id: Option<&str>,
        channel_thread_id: Option<&str>,
        track_origin: Option<PendingOrigin>,
    ) -> Result<AgentResponse> {
        let user_message = super::fallback_suggest::maybe_inject(
            &crate::config::profile::resolve_profile_home(),
            self.has_fallback_provider(),
            user_message,
        );

        crate::tools::bash::note_environment_changed(session_id);

        let pending_repo = crate::db::PendingRequestRepository::new(self.context.pool());
        let request_id = Uuid::new_v4();
        if let Some(origin) = track_origin
            && let Err(e) = pending_repo
                .insert(
                    request_id,
                    session_id,
                    &user_message,
                    channel,
                    channel_chat_id,
                    channel_thread_id,
                    origin.as_db_str(),
                )
                .await
        {
            tracing::warn!("Failed to track pending request: {}", e);
        }

        let has_override_approval = override_approval_callback.is_some();
        let approval_callback: Option<ApprovalCallback> =
            override_approval_callback.or_else(|| self.approval_callback.clone());
        let has_progress_override = override_progress_callback.is_some();
        let progress_callback: Option<ProgressCallback> =
            match (override_progress_callback, self.progress_callback.clone()) {
                (Some(channel_cb), Some(service_cb)) => {
                    Some(Arc::new(move |sid: Uuid, event: ProgressEvent| {
                        if matches!(event, ProgressEvent::TokenCount(_)) {
                            service_cb(sid, event.clone());
                        }
                        channel_cb(sid, event);
                    }) as ProgressCallback)
                }
                (Some(channel_cb), None) => Some(channel_cb),
                (None, service_cb) => service_cb,
            };
        if has_progress_override && let Some(ref tx) = self.session_updated_tx {
            let _ = tx.send(crate::agent::ChannelSessionEvent::ProcessingStarted(
                session_id,
            ));
        }

        const MAX_CHAIN_ROTATIONS: u32 = 12;
        let mut rotations: u32 = 0;
        let result = loop {
            let attempt = self
                .run_tool_loop_inner(
                    session_id,
                    user_message.clone(),
                    display_text_override.clone(),
                    model.clone(),
                    cancel_token.clone(),
                    has_override_approval,
                    approval_callback.clone(),
                    has_progress_override,
                    progress_callback.clone(),
                    rotations == 0,
                )
                .await;

            let killed_by_loop_detector = matches!(
                &attempt,
                Err(AgentError::Provider(
                    crate::provider::ProviderError::AnnouncementLoop(_)
                ))
            );
            if !killed_by_loop_detector || rotations >= MAX_CHAIN_ROTATIONS {
                break attempt;
            }

            let fb = self.provider_for_session(session_id);
            if !fb.force_next_fallback(
                "announcement_loop",
                &self.provider_model_for_session(session_id),
            ) {
                break attempt.map_err(|e| super::loop_break::chain_exhausted(e, rotations + 1));
            }
            rotations += 1;
            tracing::warn!(
                "Loop-detector kill: handing the turn to the next provider (rotation \
                 {rotations}) instead of dropping it"
            );
        };

        if has_progress_override && let Some(ref tx) = self.session_updated_tx {
            let _ =
                tx.send(crate::agent::ChannelSessionEvent::ProcessingFinished(session_id));
        }

        let cancelled_by_shutdown = super::shutdown::keeps_recovery_row(&result);
        if cancelled_by_shutdown {
            tracing::info!(
                "Turn cancelled by shutdown — keeping the recovery row so the next boot \
                 resumes it (#1462)"
            );
        }
        if track_origin.is_some()
            && !cancelled_by_shutdown
            && let Err(e) = pending_repo.delete(request_id).await
        {
            tracing::warn!("Failed to clean up pending request: {}", e);
        }

        result
    }

    async fn finalize_manual_switch(
        &self,
        session_id: Uuid,
        start_epoch: u64,
        session_service: &SessionService,
    ) {
        let Some(model) = self.restore_manual_switch_if_changed(session_id, start_epoch) else {
            return;
        };
        let provider_name = self.provider_name_for_session(session_id);
        if let Ok(Some(mut s)) = session_service.get_session(session_id).await {
            s.provider_name = Some(provider_name.clone());
            s.model = Some(model.clone());
            if let Err(e) = session_service.update_session(&s).await {
                tracing::warn!("finalize_manual_switch: DB persist failed for {session_id}: {e}");
            }
        }
        tracing::info!(
            "Restored user's mid-turn switch for session {session_id}: {provider_name}/{model}"
        );
    }

    fn conversation_evidence(context: &AgentContext, turn_tool_output: &[String]) -> String {
        let mut evidence = String::new();
        for msg in &context.messages {
            for block in &msg.content {
                match block {
                    ContentBlock::ToolResult { content, .. } => {
                        evidence.push_str(content);
                        evidence.push('\n');
                    }
                    ContentBlock::Text { text } if msg.role == Role::User => {
                        evidence.push_str(text);
                        evidence.push('\n');
                    }
                    ContentBlock::ToolUse { input, .. } => {
                        evidence.push_str(&input.to_string());
                        evidence.push('\n');
                    }
                    _ => {}
                }
            }
        }
        for out in turn_tool_output {
            evidence.push_str(out);
            evidence.push('\n');
        }
        evidence
    }

    async fn session_recorded_tool_inputs(session_id: Uuid) -> Vec<String> {
        const HISTORY_ROWS: usize = 400;
        let Some(pool) = crate::db::global_pool() else {
            return Vec::new();
        };
        let repo = crate::db::repository::MessageRepository::new(pool.clone());
        let Ok(messages) = repo.find_recent_by_session(session_id, HISTORY_ROWS).await else {
            return Vec::new();
        };
        let contents: Vec<String> = messages.into_iter().map(|m| m.content).collect();
        super::phantom::ledger_tool_inputs(&contents)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_tool_loop_inner(
        &self,
        session_id: Uuid,
        user_message: String,
        display_text_override: Option<String>,
        model: Option<String>,
        cancel_token: Option<CancellationToken>,
        has_override_approval: bool,
        approval_callback: Option<ApprovalCallback>,
        has_progress_override: bool,
        progress_callback: Option<ProgressCallback>,
        first_attempt: bool,
    ) -> Result<AgentResponse> {
        self.restore_persisted_working_directory(session_id).await;

        self.claude_turn_tasks
            .lock()
            .expect("claude turn-task lock")
            .retain(|(sid, _)| *sid != session_id);

        let start_switch_epoch = self.manual_switch_epoch(session_id);

        let session_service = SessionService::new(self.context.clone());
        let session = session_service
            .get_session(session_id)
            .await
            .map_err(AgentError::db)?
            .ok_or(AgentError::SessionNotFound(session_id))?;

        let message_service = MessageService::new(self.context.clone());
        let all_db_messages = message_service
            .list_messages_for_session(session_id)
            .await
            .map_err(AgentError::db)?;

        self.ensure_session_provider_restored(
            session_id,
            session.provider_name.as_deref(),
            session.model.as_deref(),
        )
        .await;
        self.apply_plan_mode_provider(session_id).await;
        let session_provider = self.provider_for_session(session_id);
        let started_on_session_provider = super::helpers::provider_matches_session(
            session.provider_name.as_deref(),
            session_provider.name(),
        );
        let resolved_model = model
            .or_else(|| session.model.clone())
            .unwrap_or_else(|| session_provider.default_model().to_string());
        let provider_default = session_provider.default_model().to_string();
        let supported = session_provider.supported_models();
        let (mut model_name, leaked) =
            guard_cross_provider_model_leak(resolved_model, &provider_default, &supported);
        if let Some(stale) = leaked {
            tracing::warn!(
                "Stale model pin '{}' for session {} is not in active provider '{}' catalogue ({} entries) — \
                 substituting provider default '{}'. \
                 This usually means an earlier sticky-fallback or provider switch left a cross-provider model pinned in session.model.",
                stale,
                session_id,
                session_provider.name(),
                supported.len(),
                provider_default
            );
        }
        let context_window = self.context_limit_for_session(session_id);

        let mut db_messages = Self::messages_from_last_compaction(all_db_messages);

        if !session.auto_title_attempted && session.project_id.is_none() {
            let project_svc = crate::services::ProjectService::new(self.context.clone());
            if let Err(e) = project_svc.link_session_by_directory(&session).await {
                tracing::warn!(error = %e, "failed to link session to a project");
            }
        }

        if !user_message.trim().is_empty()
            && !session.auto_title_attempted
            && session
                .title
                .as_deref()
                .map(|t| t.is_empty() || Self::is_default_channel_title(t))
                .unwrap_or(true)
        {
            let title_provider = self.provider_for_session(session_id);
            let title_model = model_name.clone();
            let title_source = display_text_override
                .as_deref()
                .map(Self::strip_channel_preamble)
                .unwrap_or_else(|| Self::strip_channel_preamble(&user_message));
            let title_msg = title_source.chars().take(500).collect::<String>();
            let session_svc = SessionService::new(self.context.clone());
            let title_update_tx = self.session_updated_tx.clone();
            if let Err(e) = session_svc.mark_auto_title_attempted(session_id).await {
                tracing::warn!(error = %e, "failed to mark auto title attempted");
            }
            let old_title = session.title.clone().unwrap_or_default();
            tokio::spawn(async move {
                let title_request = LLMRequest::new(
                    title_model,
                    vec![Message::user(format!(
                        "Generate a concise session title (3-7 words) based on this user message. \
                         Return ONLY the title text, nothing else. No quotes, no punctuation at the end.\n\n\
                         Message: {}",
                        title_msg
                    ))],
                );
                match title_provider.complete(title_request).await {
                    Ok(response) => {
                        let clean_title = Self::extract_title_candidate(&response);
                        if !clean_title.is_empty() {
                            let prefix = Self::extract_channel_prefix(&old_title);
                            let chat_suffix = Self::extract_chat_id_suffix(&old_title);
                            let final_title = if prefix.is_empty() {
                                if chat_suffix.is_empty() {
                                    clean_title
                                } else {
                                    format!("{} {}", clean_title, chat_suffix)
                                }
                            } else if chat_suffix.is_empty() {
                                format!("{}{}", prefix, clean_title)
                            } else {
                                format!("{}{} {}", prefix, clean_title, chat_suffix)
                            };
                            match session_svc
                                .update_session_title(session_id, Some(final_title.clone()))
                                .await
                            {
                                Ok(()) => {
                                    if let Some(tx) = title_update_tx.as_ref()
                                        && let Err(e) = tx.send(
                                            crate::agent::ChannelSessionEvent::TitleUpdated(
                                                session_id,
                                                final_title,
                                            ),
                                        )
                                    {
                                        tracing::warn!(
                                            "Auto-title: title written to DB but TUI notify channel \
                                             closed, footer will lag until next session switch: {}",
                                            e
                                        );
                                    }
                                }
                                Err(e) => {
                                    tracing::warn!(
                                        "Auto-title: update_session_title failed for {}: {}",
                                        session_id,
                                        e
                                    );
                                }
                            }
                        } else {
                            if let Err(e) = session_svc.reset_auto_title_attempted(session_id).await
                            {
                                tracing::warn!(error = %e, "failed to reset auto title attempted");
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Auto-title generation failed for session {}: {} — resetting flag so the next message retries",
                            session_id,
                            e,
                        );
                        if let Err(e) = session_svc.reset_auto_title_attempted(session_id).await {
                            tracing::warn!(error = %e, "failed to reset auto title attempted");
                        }
                    }
                }
            });
        }

        let (mut is_cli_provider, mut cli_owns_context, is_dialagram, is_local_provider) = {
            let p = self.provider_for_session(session_id);
            let base = p.base_url();
            let is_dialagram = base
                .map(|u| u.to_lowercase().contains("dialagram.me"))
                .unwrap_or(false);
            let is_local = base
                .map(crate::provider::factory::is_local_base_url)
                .unwrap_or(false);
            (
                p.cli_handles_tools(),
                p.cli_manages_context(),
                is_dialagram,
                is_local,
            )
        };

        let preserve_thinking = !is_cli_provider
            && crate::provider::custom_openai_compatible::preserves_thinking(
                self.provider_for_session(session_id).base_url(),
                &model_name,
            );
        super::context_rows::clean_rows_for_llm(&mut db_messages, preserve_thinking);

        let mut context =
            AgentContext::from_db_messages(session_id, db_messages, context_window as usize);

        if let Some(brain) = self.live_system_brain_for_session(session_id) {
            let brain = if super::helpers::is_mimo_model(&model_name) {
                format!("{brain}\n\n{}", super::helpers::MIMO_TOOL_CALL_HINT)
            } else {
                brain
            };
            context.token_count += AgentContext::estimate_tokens(&brain);
            context.system_brain = Some(brain);
        }

        let active_skills = self.active_skills_for_session(session_id);
        if !active_skills.is_empty() {
            let skills = crate::skills::load_all_skills();
            let mut skill_section = String::new();
            for skill in &skills {
                if active_skills.contains(&skill.slash_name) {
                    skill_section.push_str(&format!(
                        "\n\n--- Active Skill: {} ---\n{}",
                        skill.slash_name,
                        skill.prompt_body()
                    ));
                }
            }
            if !skill_section.is_empty()
                && let Some(ref mut brain) = context.system_brain
            {
                brain.push_str(&skill_section);
                context.token_count += AgentContext::estimate_tokens(&skill_section);
            }
        }

        if let Some(ref cb) = progress_callback {
            cb(session_id, ProgressEvent::TokenCount(context.token_count));
        }

        if !user_message.starts_with("[System:")
            && !user_message.starts_with("[SYSTEM:")
            && is_user_correction(&user_message)
        {
            self.record_provider_feedback(
                session_id,
                "user_correction",
                "user_message",
                Some(
                    &display_text_override
                        .as_deref()
                        .unwrap_or(&user_message)
                        .chars()
                        .take(200)
                        .collect::<String>(),
                ),
            );
        }

        let is_manual_compact = user_message.contains("[SYSTEM: Compact context now.");

        let brain_dir = self.brain_workspace_path();
        let context_user_message =
            Self::augment_user_message(session_id, &user_message, brain_dir.as_deref()).await;
        let user_msg = Self::build_user_message(&context_user_message);
        context.add_message(user_msg);

        let is_system_continuation = user_message.starts_with("[System:");
        if !is_system_continuation && first_attempt {
            let raw_for_db = display_text_override.as_deref().unwrap_or(&user_message);
            let safe_message = crate::utils::sanitize::redact_secrets(raw_for_db);
            let _user_db_msg = message_service
                .create_message(session_id, "user".to_string(), safe_message)
                .await
                .map_err(AgentError::db)?;
        }

        let mut assistant_db_msg = message_service
            .create_message(session_id, "assistant".to_string(), String::new())
            .await
            .map_err(AgentError::db)?;

        if is_manual_compact {
            let compacted = self
                .compact_context(
                    session_id,
                    &mut context,
                    &model_name,
                    None,
                    CompactionNotifier::manual_from(session_id, progress_callback.as_ref()),
                )
                .await;
            emit_retry_notices(
                &self.provider_for_session(session_id),
                session_id,
                progress_callback.as_ref(),
            );
            match compacted {
                Ok((summary, applied_marker)) => {
                    message_service
                        .create_message(session_id, "user".to_string(), applied_marker)
                        .await
                        .map_err(AgentError::db)?;
                    message_service
                        .append_content(assistant_db_msg.id, &summary)
                        .await
                        .map_err(AgentError::db)?;

                    let cont_text = self
                        .continuation_prompt(
                            session_id,
                            super::compaction_prompts::CompactionKind::Manual,
                        )
                        .await;
                    message_service
                        .create_message(session_id, "user".to_string(), cont_text.clone())
                        .await
                        .map_err(AgentError::db)?;
                    context.add_message(Message::user(cont_text));

                    if let Some(ref cb) = progress_callback {
                        cb(session_id, ProgressEvent::TokenCount(context.token_count));
                    }

                    let pct = context.usage_percentage().round() as u32;
                    let confirmation = format!(
                        "✅ Context compacted — now at {}% ({} tokens).",
                        pct, context.token_count
                    );
                    return Ok(AgentResponse {
                        message_id: assistant_db_msg.id,
                        content: confirmation,
                        stop_reason: Some(crate::provider::StopReason::EndTurn),
                        usage: crate::provider::TokenUsage {
                            input_tokens: 0,
                            output_tokens: 0,
                            ..Default::default()
                        },
                        context_tokens: context.token_count as u32,
                        tokens_per_second: None,
                        cost: 0.0,
                        model: model_name,
                        provider_name: self.provider_name_for_session(session_id),
                        started_on_session_provider,
                    });
                }
                Err(e) => {
                    tracing::error!("Manual compaction failed: {}", e);
                    let error_msg = format!(
                        "Compaction failed: {}\n\nThis can happen if:\n\
                         - The session has too few messages to summarize\n\
                         - The AI provider returned an error\n\
                         - The database is locked or inaccessible\n\n\
                         Try again, or continue the conversation normally — \
                         auto-compaction will trigger at 65% context usage.\n\n{}",
                        e,
                        super::clear::CLEAR_HINT
                    );
                    message_service
                        .append_content(assistant_db_msg.id, &error_msg)
                        .await
                        .map_err(AgentError::db)?;

                    return Ok(AgentResponse {
                        message_id: assistant_db_msg.id,
                        content: error_msg,
                        stop_reason: Some(crate::provider::StopReason::EndTurn),
                        usage: crate::provider::TokenUsage {
                            input_tokens: 0,
                            output_tokens: 0,
                            ..Default::default()
                        },
                        context_tokens: context.token_count as u32,
                        tokens_per_second: None,
                        cost: 0.0,
                        model: model_name,
                        provider_name: self.provider_name_for_session(session_id),
                        started_on_session_provider,
                    });
                }
            }
        }

        let compaction_result = if cli_owns_context {
            None
        } else {
            self.enforce_context_budget(
                session_id,
                &mut context,
                &model_name,
                cancel_token.as_ref(),
                &progress_callback,
                super::compaction::BudgetPhase::TurnStart,
            )
            .await
        };

        if let Some(ref outcome) = compaction_result {
            if let Err(e) = message_service
                .create_message(session_id, "user".to_string(), outcome.marker(""))
                .await
            {
                tracing::error!("Failed to persist compaction marker to DB: {}", e);
            }

            let cont_text = self
                .continuation_prompt(
                    session_id,
                    super::compaction_prompts::CompactionKind::Regular,
                )
                .await;
            context.add_message(Message::user(cont_text));
        }

        let session_cwd = self.working_dir_handle_for_session(session_id);
        let context_auto_approve = self.auto_approve_tools && !has_override_approval;
        let mut tool_context = ToolExecutionContext::new(session_id)
            .with_auto_approve(context_auto_approve)
            .with_working_directory(
                session_cwd
                    .read()
                    .expect("session working_directory lock poisoned")
                    .clone(),
            );
        tool_context.sudo_callback = self.sudo_callback.clone();
        tool_context.ssh_callback = self.ssh_callback.clone();
        tool_context.shared_working_directory = Some(Arc::clone(&session_cwd));
        tool_context.service_context = Some(self.context.clone());
        tool_context.progress_callback = progress_callback.clone();
        tool_context.background_manager = self.background_manager.clone();
        tool_context.plan_session_override = self.plan_session_override;
        tool_context.subagent_manager = self.subagent_manager.clone();
        tool_context.session_provider = Some(self.provider_name_for_session(session_id));
        tool_context.session_notify_enabled = crate::config::Config::current()
            .agent
            .session_notify_enabled;
        tool_context.origin_target = self.origin_target_for_session(session_id).await;
        tool_context.world = self.channel_manager().map(|mgr| {
            mgr as Arc<dyn crate::channels::target_resolver::TargetResolution + Send + Sync>
        });
        tool_context.parent_tool_registry = Some(self.tool_registry.clone());
        tool_context.headless = self.headless;
        tool_context.plan_gate_exempt = self.plan_gate_exempt;
        tool_context.guest_scope = self.is_guest_session(session_id);

        let mut iteration = 0;
        let mut tool_calls_completed_this_turn: usize = 0;
        let mut turn_tool_output: Vec<String> = Vec::new();
        let mut turn_tool_input: Vec<String> = Vec::new();
        let mut session_tool_input: Option<Vec<String>> = None;
        let mut turn_search_outputs: Vec<String> = Vec::new();
        let mut analysis_nudge_used: bool = false;
        let mut reaction_only_nudge_used: bool = false;
        let turn_started_at = std::time::Instant::now();
        let mut last_time_marker = chrono::Utc::now();
        let time_marker_interval_secs = crate::config::Config::current()
            .agent
            .time_marker_interval_secs;
        let mut total_input_tokens = 0u32;
        let mut reported_cost_sum: Option<f64> = None;
        let mut cost_missing_iters = 0u32;
        let mut total_output_tokens = 0u32;
        let mut total_cache_creation = 0u32;
        let mut total_cache_read = 0u32;
        let mut cache_read_reported = false;
        let mut total_streaming_active_secs: f64 = 0.0;
        let mut last_iter_input_tokens = 0u32;
        let mut final_response: Option<LLMResponse> = None;
        let phantom_tool_names: Vec<String> = self.tool_registry.list_tools();
        let mut accumulated_text = String::new();
        let mut recent_tool_calls: Vec<String> = Vec::new();
        let mut recent_normalized_calls: Vec<String> = Vec::new();
        let mut stream_retry_count = 0u32;
        const MAX_STREAM_RETRIES: u32 = 5;
        let mut phantom_retries_used: u32 = 0;
        const MAX_PHANTOM_RETRIES: u32 = 5;
        let mut option_surface_halt_seen = false;
        let mut option_halt_iteration_has_text = false;
        let mut option_halt_answer: Option<String> = None;
        let mut tool_repeat = super::tool_repeat::ToolRepeatTracker::new();
        let mut phantom_rolls: u32 = 0;
        const MAX_PHANTOM_ROLLS: u32 = 2;
        let mut phantom_pending: Option<u32> = None;
        const MAX_PHANTOM_SWAPS: u32 = 8;
        let mut phantom_swaps_done: u32 = 0;
        let mut phantom_detections_total: u32 = 0;
        const MAX_PHANTOM_DETECTIONS_TOTAL: u32 = MAX_PHANTOM_RETRIES * (MAX_PHANTOM_ROLLS + 1);
        let mut empty_reasoning_retries: u32 = 0;
        let mut pre_nudge_len: Option<usize> = None;
        const EMPTY_REASONING_MAX_NUDGES: u32 = 5;
        #[cfg_attr(not(feature = "telegram"), allow(unused))]
        const MERMAID_REGEN_MAX_NUDGES: u32 = 3;
        let mut truncation_continue_attempts: u32 = 0;
        #[cfg_attr(not(feature = "telegram"), allow(unused))]
        let mut mermaid_regen_retries: u32 = 0;
        let mut tool_text_leak_retry_used: bool = false;
        let mut browser_screenshot_loop_nudged: bool = false;
        let mut identical_call_loop_nudged: bool = false;
        let mut near_match_nudged: bool = false;
        let mut current_iter_is_truncation_continue: bool = false;
        let mut truncation_partial: Option<String> = None;
        let mut rotation_retry_used = false;

        #[derive(Clone)]
        enum CliSegment {
            Text(String),
            Tool(serde_json::Value),
        }
        let cli_segments: std::sync::Arc<std::sync::Mutex<Vec<CliSegment>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        enum CliPersist {
            Seg(CliSegment),
            Flush(tokio::sync::oneshot::Sender<()>),
        }
        let cli_persist_msg_id = std::sync::Arc::new(std::sync::Mutex::new(assistant_db_msg.id));
        let cli_persist_tx: Option<tokio::sync::mpsc::UnboundedSender<CliPersist>> =
            if is_cli_provider {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<CliPersist>();
                let svc = message_service.clone();
                let msg_id_cell = cli_persist_msg_id.clone();
                let pending_repo = crate::db::PendingRequestRepository::new(self.context.pool());
                let persist_session = session_id;
                tokio::spawn(async move {
                    let mut pending_tools: Vec<serde_json::Value> = Vec::new();
                    let drain_tools = |tools: &mut Vec<serde_json::Value>| -> String {
                        let marker = format!(
                            "\n<!-- tools-v2: {} -->\n",
                            serde_json::to_string(tools).unwrap_or_default()
                        );
                        tools.clear();
                        marker
                    };
                    let append = |delta: String| {
                        let svc = svc.clone();
                        let cell = msg_id_cell.clone();
                        async move {
                            let id = *cell.lock().unwrap_or_else(|e| e.into_inner());
                            if let Err(e) = svc.append_content(id, &delta).await {
                                tracing::warn!("CLI live persist: append failed: {e}");
                            }
                        }
                    };
                    while let Some(m) = rx.recv().await {
                        match m {
                            CliPersist::Seg(CliSegment::Text(text)) => {
                                let mut delta = String::new();
                                if !pending_tools.is_empty() {
                                    delta.push_str(&drain_tools(&mut pending_tools));
                                }
                                delta.push_str(&format!("{}\n\n", text));
                                append(delta).await;
                                if let Err(e) = pending_repo.touch_session(persist_session).await {
                                    tracing::debug!("CLI live persist: touch failed: {e}");
                                }
                            }
                            CliPersist::Seg(CliSegment::Tool(entry)) => {
                                pending_tools.push(entry);
                            }
                            CliPersist::Flush(ack) => {
                                if !pending_tools.is_empty() {
                                    append(drain_tools(&mut pending_tools)).await;
                                }
                                if ack.send(()).is_err() {
                                    tracing::debug!("CLI live persist: flush ack receiver dropped");
                                }
                            }
                        }
                    }
                    if !pending_tools.is_empty() {
                        append(drain_tools(&mut pending_tools)).await;
                    }
                });
                Some(tx)
            } else {
                None
            };

        let progress_callback: Option<ProgressCallback> = if is_cli_provider {
            if let Some(ref original_cb) = progress_callback {
                let orig = original_cb.clone();
                let segs = cli_segments.clone();
                let persist_tx = cli_persist_tx.clone();
                Some(std::sync::Arc::new(
                    move |sid: Uuid, event: ProgressEvent| {
                        match event {
                            ProgressEvent::IntermediateText { ref text, .. }
                                if !text.is_empty() =>
                            {
                                if let Ok(mut acc) = segs.lock() {
                                    acc.push(CliSegment::Text(text.clone()));
                                }
                                if let Some(ref tx) = persist_tx
                                    && tx
                                        .send(CliPersist::Seg(CliSegment::Text(text.clone())))
                                        .is_err()
                                {
                                    tracing::warn!(
                                        "CLI live persist: writer gone, text segment not persisted live"
                                    );
                                }
                            }
                            ProgressEvent::ToolCompleted {
                                ref tool_name,
                                ref tool_input,
                                success,
                                ref summary,
                                ..
                            } => {
                                let desc = AgentService::format_tool_summary(
                                    &tool_name.to_lowercase(),
                                    tool_input,
                                );
                                let entry = if summary.is_empty() {
                                    serde_json::json!({"d": desc, "s": success, "i": tool_input})
                                } else {
                                    serde_json::json!({"d": desc, "s": success, "o": summary, "i": tool_input})
                                };
                                if let Ok(mut acc) = segs.lock() {
                                    acc.push(CliSegment::Tool(entry.clone()));
                                }
                                if let Some(ref tx) = persist_tx
                                    && tx.send(CliPersist::Seg(CliSegment::Tool(entry))).is_err()
                                {
                                    tracing::warn!(
                                        "CLI live persist: writer gone, tool segment not persisted live"
                                    );
                                }
                            }
                            _ => {}
                        }
                        orig(sid, event);
                    },
                ))
            } else {
                None
            }
        } else {
            progress_callback
        };

        loop {
            let iter_is_truncation_continue = current_iter_is_truncation_continue;
            current_iter_is_truncation_continue = false;
            if self.max_tool_iterations > 0 && iteration >= self.max_tool_iterations {
                tracing::warn!(
                    "Tool iteration {} exceeded configured max of {} — continuing (loop detection is active)",
                    iteration,
                    self.max_tool_iterations
                );
            }
            if let Some(ref token) = cancel_token
                && token.is_cancelled()
            {
                tracing::warn!(
                    "🛑 Tool loop cancelled at iteration {} (cancel_token fired). \
                     Accumulated text: {} chars, tool iterations so far: {}",
                    iteration,
                    accumulated_text.len(),
                    iteration,
                );
                break;
            }

            iteration += 1;

            if option_surface_halt_seen && option_halt_iteration_has_text {
                tracing::info!("🛑 Turn ended after option-surface halt (no follow-up request)");
                break;
            }

            if let Some(ref cb) = progress_callback {
                cb(session_id, ProgressEvent::Thinking);
            }

            if let Some(ref outcome) = if cli_owns_context {
                None
            } else {
                self.enforce_context_budget(
                    session_id,
                    &mut context,
                    &model_name,
                    cancel_token.as_ref(),
                    &progress_callback,
                    super::compaction::BudgetPhase::MidLoop,
                )
                .await
            } {
                if let Err(e) = message_service
                    .create_message(session_id, "user".to_string(), outcome.marker(""))
                    .await
                {
                    tracing::error!("Failed to persist mid-loop compaction marker to DB: {}", e);
                }

                let cont_text = self
                    .continuation_prompt(
                        session_id,
                        super::compaction_prompts::CompactionKind::MidLoop,
                    )
                    .await;
                context.add_message(Message::user(cont_text));
            }

            let mut request = LLMRequest::new(model_name.clone(), context.messages.clone())
                .with_max_tokens(self.request_max_tokens_for_session(session_id));
            request.working_directory = Some(
                self.get_working_directory_for_session(session_id)
                    .to_string_lossy()
                    .to_string(),
            );
            request.session_id = Some(session_id);

            if let Some(system) = &context.system_brain {
                request = request.with_system(system.clone());
            }

            let tool_count = self.tool_registry.count();
            tracing::debug!("Tool registry contains {} tools", tool_count);
            if tool_count > 0 {
                let tool_defs = self.tool_schemas_for_session(session_id);
                tracing::debug!("Adding {} tool definitions to request", tool_defs.len());
                request = request.with_tools(tool_defs);
            } else {
                tracing::warn!("No tools registered in tool registry!");
            }

            let queued_buf = tokio::sync::Mutex::new(None);

            let (mut response, reasoning_text): (LLMResponse, Option<String>) = match self
                .stream_complete(
                    session_id,
                    request,
                    cancel_token.as_ref(),
                    progress_callback.as_ref(),
                    if is_cli_provider {
                        self.message_queue_callback.as_ref()
                    } else {
                        None
                    },
                    if is_cli_provider {
                        Some(&queued_buf)
                    } else {
                        None
                    },
                    false,
                )
                .await
            {
                Ok(resp) => {
                    resp
                }
                Err(_) if cancel_token.as_ref().is_some_and(|t| t.is_cancelled()) => {
                    tracing::info!("🛑 Stream aborted by cancellation (token fired during call)");
                    return Err(AgentError::Cancelled);
                }
                Err(ref e)
                    if matches!(
                        e,
                        crate::provider::ProviderError::ThinkingLoopTimeout(_)
                    ) && phantom_retries_used < MAX_PHANTOM_RETRIES
                        && phantom_detections_total < MAX_PHANTOM_DETECTIONS_TOTAL =>
                {
                    let secs =
                        if let crate::provider::ProviderError::ThinkingLoopTimeout(s) = e {
                            *s
                        } else {
                            0
                        };
                    tracing::warn!(
                        "Thinking-loop timeout (#890): {}s with zero tool calls — injecting \
                         phantom enforcement and retrying (attempt {}/{})",
                        secs,
                        phantom_retries_used + 1,
                        MAX_PHANTOM_RETRIES
                    );
                    self.record_provider_feedback(
                        session_id,
                        "thinking_loop_timeout",
                        &model_name,
                        Some(&format!("{}s no tool calls", secs)),
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::StripStreamedContent {
                                bytes: usize::MAX,
                                reason: "thinking-loop timeout — partial reasoning discarded"
                                    .to_string(),
                            },
                        );
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: format!(
                                    "Thinking loop detected — {}s with no tool calls. \
                                     Retrying with enforcement…",
                                    secs
                                ),
                            },
                        );
                    }
                    phantom_retries_used += 1;
                    phantom_detections_total += 1;
                    context.add_message(Message::user(super::nudge::no_tool_calls_nudge(
                        is_local_provider,
                    )));
                    continue;
                }
                Err(e) if super::repetition::is_repetitive_tool_error(&e.to_string()) => {
                    let (pruned, removed) =
                        super::repetition::prune_repetitive_tool_calls(&context.messages);
                    if removed == 0 {
                        tracing::warn!(
                            "Repetitive-tool 500 but no consecutive duplicates to prune — surfacing: {e}"
                        );
                        return Err(AgentError::Provider(e));
                    }
                    tracing::warn!(
                        "Repetitive-tool-call poison — pruned {} duplicate messages from context; \
                         retrying (#740)",
                        removed
                    );
                    self.record_provider_feedback(
                        session_id,
                        "repetitive_tool_recovery",
                        &model_name,
                        Some(&format!("pruned {removed} duplicate messages")),
                    );
                    context.messages = pruned;
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: format!(
                                    "Recovered from a repetitive-tool-call loop — pruned {removed} \
                                     duplicate steps and retried"
                                ),
                            },
                        );
                    }
                    let mut retry_req =
                        LLMRequest::new(model_name.clone(), context.messages.clone())
                            .with_max_tokens(self.request_max_tokens_for_session(session_id));
                    retry_req.working_directory = Some(
                        self.get_working_directory_for_session(session_id)
                            .to_string_lossy()
                            .to_string(),
                    );
                    retry_req.session_id = Some(session_id);
                    if let Some(system) = &context.system_brain {
                        retry_req = retry_req.with_system(system.clone());
                    }
                    if self.tool_registry.count() > 0 {
                        retry_req = retry_req.with_tools(self.tool_schemas_for_session(session_id));
                    }
                    self.stream_complete(
                        session_id,
                        retry_req,
                        cancel_token.as_ref(),
                        progress_callback.as_ref(),
                        if is_cli_provider {
                            self.message_queue_callback.as_ref()
                        } else {
                            None
                        },
                        if is_cli_provider {
                            Some(&queued_buf)
                        } else {
                            None
                        },
                        false,
                    )
                    .await
                    .map_err(AgentError::Provider)?
                }
                Err(ref e)
                    if e.to_string().contains("prompt is too long")
                        || e.to_string().contains("too many tokens")
                        || e.to_string().contains("Argument list too long")
                        || matches!(
                            e,
                            crate::provider::ProviderError::ContextLengthExceeded(_)
                        ) =>
                {
                    tracing::warn!("Prompt too long for provider — emergency compaction");
                    self.record_provider_feedback(
                        session_id,
                        "context_compaction",
                        &model_name,
                        Some(&format!("tokens={}", context.token_count)),
                    );

                    const PRE_TRUNCATE_PCT: f64 = 0.85;
                    let pre_truncate_target =
                        (context.max_tokens as f64 * PRE_TRUNCATE_PCT).max(16_000.0) as usize;
                    if context.token_count > pre_truncate_target {
                        tracing::warn!(
                            "Context too large for compaction ({} tokens) — pre-truncating to {}K",
                            context.token_count,
                            pre_truncate_target / 1000
                        );
                        context.hard_truncate_to(pre_truncate_target);
                        tracing::info!(
                            "Pre-truncated to {} messages ({} tokens) — now attempting compaction",
                            context.messages.len(),
                            context.token_count
                        );
                    }

                    match self
                        .compact_context(
                            session_id,
                            &mut context,
                            &model_name,
                            cancel_token.as_ref(),
                            CompactionNotifier::auto_from(session_id, progress_callback.as_ref()),
                        )
                        .await
                    {
                        Ok((_summary, applied_marker)) => {
                            if let Err(e) = message_service
                                .create_message(session_id, "user".to_string(), applied_marker)
                                .await
                            {
                                tracing::error!(
                                    "Failed to persist emergency compaction marker to DB: {}",
                                    e
                                );
                            }

                            let cont_text = self
                                .continuation_prompt(
                                    session_id,
                                    super::compaction_prompts::CompactionKind::Emergency,
                                )
                                .await;
                            context.add_message(Message::user(cont_text));

                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: "Emergency compaction: context was too large for the provider. Conversation has been compacted automatically.".to_string(),
                                    },
                                );
                            }
                        }
                        Err(compact_err) => {
                            tracing::error!(
                                "Emergency compaction also failed: {} — falling back to hard truncation",
                                compact_err
                            );

                            const KEEP_MESSAGES: usize = 24;
                            let total = context.messages.len();
                            if total > KEEP_MESSAGES {
                                let dropped = total - KEEP_MESSAGES;
                                context.messages = context.messages.split_off(dropped);
                                tracing::warn!(
                                    "Hard truncated context: dropped {} messages, kept {}",
                                    dropped,
                                    context.messages.len()
                                );
                            }

                            let truncation_marker = format!(
                                "[CONTEXT TRUNCATION — The conversation was too large for the provider \
                                 and compaction failed. The {} oldest messages were dropped. \
                                 The full conversation history is still in the database — use the \
                                 search_session tool if you need to recall earlier context. \
                                 Continue from where you left off.]",
                                total.saturating_sub(KEEP_MESSAGES)
                            );
                            context
                                .messages
                                .insert(0, Message::user(truncation_marker.clone()));

                            if let Err(e) = message_service
                                .create_message(session_id, "user".to_string(), truncation_marker)
                                .await
                            {
                                tracing::error!("Failed to persist truncation marker: {}", e);
                            }

                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Hard truncation: compaction failed, {} oldest messages were dropped. Full history is still in the database.",
                                            total.saturating_sub(KEEP_MESSAGES)
                                        ),
                                    },
                                );
                            }

                            context.token_count = context
                                .messages
                                .iter()
                                .map(|m| {
                                    m.content
                                        .iter()
                                        .map(|b| match b {
                                            ContentBlock::Text { text } => {
                                                crate::tokenizer::count_tokens(text)
                                            }
                                            ContentBlock::ToolUse { input, .. } => {
                                                crate::tokenizer::count_tokens(
                                                    &input.to_string(),
                                                )
                                            }
                                            ContentBlock::ToolResult { content, .. } => {
                                                crate::tokenizer::count_tokens(content)
                                            }
                                            ContentBlock::Thinking { thinking, .. } => {
                                                crate::tokenizer::count_tokens(thinking)
                                            }
                                            ContentBlock::Image { .. } => 1000,
                                        })
                                        .sum::<usize>()
                                })
                                .sum();
                        }
                    }

                    let mut retry_req =
                        LLMRequest::new(model_name.clone(), context.messages.clone())
                            .with_max_tokens(self.request_max_tokens_for_session(session_id));
                    retry_req.working_directory = Some(
                        self.get_working_directory_for_session(session_id)
                            .to_string_lossy()
                            .to_string(),
                    );
                    retry_req.session_id = Some(session_id);
                    if let Some(system) = &context.system_brain {
                        retry_req = retry_req.with_system(system.clone());
                    }
                    if self.tool_registry.count() > 0 {
                        retry_req = retry_req.with_tools(self.tool_schemas_for_session(session_id));
                    }
                    self.stream_complete(
                        session_id,
                        retry_req,
                        cancel_token.as_ref(),
                        progress_callback.as_ref(),
                        if is_cli_provider {
                            self.message_queue_callback.as_ref()
                        } else {
                            None
                        },
                        if is_cli_provider {
                            Some(&queued_buf)
                        } else {
                            None
                        },
                        false,
                    )
                    .await
                    .map_err(AgentError::Provider)?
                }
                Err(e)
                    if matches!(
                        &e,
                        crate::provider::ProviderError::RateLimitExceeded(_)
                    ) || matches!(
                        &e,
                        crate::provider::ProviderError::StreamError(s) if s.contains("rate limit") || s.contains("hit your limit")
                    ) || matches!(
                        &e,
                        crate::provider::ProviderError::StreamError(s)
                            if crate::provider::error::is_quota_exhausted_message(s)
                    ) || matches!(
                        &e,
                        crate::provider::ProviderError::ApiError { status, .. }
                            if *status == 429
                    ) || matches!(
                        &e,
                        crate::provider::ProviderError::ApiError { status, .. }
                            if *status == 401 || *status == 403 || *status == 402
                    ) || matches!(&e, crate::provider::ProviderError::InvalidApiKey)
                        || matches!(
                            &e,
                            crate::provider::ProviderError::ThinkingLoopTimeout(_)
                        )
                        || matches!(
                            &e,
                            crate::provider::ProviderError::AnnouncementLoop(_)
                        ) =>
                {
                    let is_model_mismatch = e.is_model_unsupported();
                    let is_payment_required = matches!(
                        &e,
                        crate::provider::ProviderError::ApiError { status, .. }
                            if *status == 402
                    );
                    let (is_auth, reason) = if is_model_mismatch {
                        (false, "model_unsupported")
                    } else if is_payment_required {
                        (false, "payment_required")
                    } else if matches!(
                        &e,
                        crate::provider::ProviderError::ApiError { status, .. }
                            if *status == 401 || *status == 403
                    ) || matches!(
                        &e,
                        crate::provider::ProviderError::InvalidApiKey
                    ) {
                        (true, "auth_error")
                    } else {
                        (false, "rate_limit_exceeded")
                    };
                    let flavour_label = if is_model_mismatch {
                        "Model not supported by provider"
                    } else if is_payment_required {
                        "Quota/payment limit"
                    } else if is_auth {
                        "Auth error"
                    } else {
                        "Rate/account limit"
                    };
                    tracing::warn!(
                        "{} hit ({}) — checking for fallback provider",
                        flavour_label,
                        e
                    );

                    let primary_from_name = self.provider_name_for_session(session_id);
                    let primary_from_model = model_name.clone();
                    let actual_model = {
                        let p = self.provider_for_session(session_id);
                        let supported = p.supported_models();
                        if !supported.is_empty() && !supported.iter().any(|m| m == &model_name) {
                            p.default_model().to_string()
                        } else {
                            model_name.clone()
                        }
                    };
                    let provider_model_dim = format!("{}/{}", primary_from_name, actual_model);

                    self.record_provider_feedback(
                        session_id,
                        "provider_error",
                        &provider_model_dim,
                        Some(reason),
                    );

                    if let Some(ref cb) = progress_callback {
                        let prefix = if is_model_mismatch {
                            format!(
                                "Model '{}' not supported by '{}'",
                                model_name, primary_from_name
                            )
                        } else if is_payment_required {
                            format!(
                                "Quota/payment limit on '{}/{}'",
                                primary_from_name, model_name
                            )
                        } else if is_auth {
                            format!("Auth error on '{}/{}'", primary_from_name, model_name)
                        } else {
                            format!(
                                "Rate limit on '{}/{}' (retried 3x in-place)",
                                primary_from_name, model_name
                            )
                        };
                        let message = if !self.has_fallback_provider() {
                            format!(
                                "{} — {}",
                                prefix,
                                crate::provider::error::no_chain_setup_guidance()
                            )
                        } else {
                            format!("{} — walking fallback chain...", prefix)
                        };
                        cb(session_id, ProgressEvent::SelfHealingAlert { message });
                    }

                    let active_name = self.provider_name_for_session(session_id);
                    let chain = self.fallback_chain_snapshot();
                    let candidates: Vec<_> =
                        chain.iter().filter(|p| p.name() != active_name).collect();

                    if candidates.is_empty() {
                        if self.has_fallback_provider()
                            && let Some(ref cb) = progress_callback
                        {
                            let reason = crate::provider::error::short_error_reason(&e);
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: crate::provider::error::chain_exhausted_summary(
                                        &primary_from_name,
                                        &reason,
                                        &[],
                                    ),
                                },
                            );
                        }
                        return Err(AgentError::Provider(e));
                    }

                    let primary_reason = crate::provider::error::short_error_reason(&e);
                    let mut last_err = e;
                    let mut tried: Vec<String> = Vec::new();
                    let mut succeeded: Option<(
                        (crate::provider::LLMResponse, Option<String>),
                        String,
                        String,
                    )> = None;
                    for fallback in &candidates {
                        let fb_name = fallback.name().to_string();
                        let fb_model = fallback.default_model().to_string();
                        tracing::info!(
                            "Trying fallback provider '{}' (model '{}')",
                            fb_name,
                            fb_model
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Trying fallback '{}/{}'...",
                                        fb_name, fb_model
                                    ),
                                },
                            );
                        }

                        let mut fb_req =
                            LLMRequest::new(fb_model.clone(), context.messages.clone())
                                .with_max_tokens(self.request_max_tokens_for_session(session_id));
                        fb_req.working_directory = Some(
                            self.get_working_directory_for_session(session_id)
                                .to_string_lossy()
                                .to_string(),
                        );
                        fb_req.session_id = Some(session_id);
                        if let Some(system) = &context.system_brain {
                            fb_req = fb_req.with_system(system.clone());
                        }
                        if self.tool_registry.count() > 0 {
                            fb_req = fb_req.with_tools(self.tool_schemas_for_session(session_id));
                        }

                        let original_provider = self.provider_for_session(session_id);
                        self.swap_provider_for_session(
                            session_id,
                            (*fallback).clone(),
                            (*fallback)
                                .active_subprovider_model()
                                .unwrap_or_else(|| (*fallback).default_model().to_string()),
                        );
                        let mut restore_guard = FallbackProviderGuard {
                            service: self,
                            session_id,
                            original: Some(original_provider),
                        };
                        let fb_result = self
                            .stream_complete(
                                session_id,
                                fb_req,
                                cancel_token.as_ref(),
                                progress_callback.as_ref(),
                                None,
                                None,
                                false,
                            )
                            .await;
                        match fb_result {
                            Ok(resp) => {
                                restore_guard.original = None;
                                drop(restore_guard);
                                succeeded = Some((resp, fb_name, fb_model));
                                break;
                            }
                            Err(fb_err) => {
                                drop(restore_guard);
                                tried.push(format!(
                                    "{}/{}: {}",
                                    fb_name,
                                    fb_model,
                                    crate::provider::error::short_error_reason(&fb_err)
                                ));
                                tracing::warn!(
                                    "Fallback '{}' failed: {} — trying next",
                                    fallback.name(),
                                    fb_err
                                );
                                last_err = fb_err;
                            }
                        }
                    }
                    match succeeded {
                        Some((resp, fb_name, fb_model)) => {
                            if let Some(ref cb) = progress_callback {
                                let reason = if is_model_mismatch {
                                    "model_unsupported".to_string()
                                } else if is_auth {
                                    "auth_error".to_string()
                                } else {
                                    "rate_limit".to_string()
                                };
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Sticky fallback → '{}/{}' (was '{}/{}', {}). \
                                             Pinned until you change via /models.",
                                            fb_name,
                                            fb_model,
                                            primary_from_name,
                                            primary_from_model,
                                            reason
                                        ),
                                    },
                                );
                                cb(
                                    session_id,
                                    ProgressEvent::ProviderSwitched {
                                        from_name: primary_from_name.clone(),
                                        from_model: primary_from_model.clone(),
                                        to_name: fb_name.clone(),
                                        to_model: fb_model.clone(),
                                        reason,
                                    },
                                );
                            }
                            self.persist_sticky_pair(session_id, fb_name.clone(), fb_model.clone());
                            model_name = fb_model;
                            resp
                        }
                        None => {
                            tracing::error!(
                                "All {} fallback providers exhausted: [{}]",
                                candidates.len(),
                                candidates
                                    .iter()
                                    .map(|p| p.name())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                            emit_retry_notices(
                                &self.provider_for_session(session_id),
                                session_id,
                                progress_callback.as_ref(),
                            );
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message:
                                            crate::provider::error::chain_exhausted_summary(
                                                &primary_from_name,
                                                &primary_reason,
                                                &tried,
                                            ),
                                    },
                                );
                            }
                            return Err(AgentError::Provider(last_err));
                        }
                    }
                }
                Err(e)
                    if matches!(
                        &e,
                        crate::provider::ProviderError::StreamError(_)
                            | crate::provider::ProviderError::Timeout(_)
                    ) && !e.to_string().contains("rate limit")
                        && !e.to_string().contains("hit your limit") =>
                {
                    let err_msg = e.to_string();
                    tracing::warn!(
                        "Mid-stream error: {} — retrying up to {} times",
                        err_msg,
                        MAX_STREAM_RETRIES
                    );
                    let primary_from_name = self.provider_name_for_session(session_id);
                    let actual_model = {
                        let p = self.provider_for_session(session_id);
                        let supported = p.supported_models();
                        if !supported.is_empty() && !supported.iter().any(|m| m == &model_name) {
                            p.default_model().to_string()
                        } else {
                            model_name.clone()
                        }
                    };
                    let provider_model_dim = format!("{}/{}", primary_from_name, actual_model);
                    self.record_provider_feedback(
                        session_id,
                        "provider_error",
                        &provider_model_dim,
                        Some(&err_msg),
                    );

                    let mut last_err = e;
                    let mut succeeded = None;

                    for attempt in 1..=MAX_STREAM_RETRIES {
                        if cancel_token.as_ref().is_some_and(|t| t.is_cancelled()) {
                            tracing::info!(
                                "🛑 Stream retry loop aborted — cancelled before attempt {attempt}"
                            );
                            return Err(AgentError::Cancelled);
                        }
                        tracing::info!(
                            "Stream retry attempt {}/{} after: {}",
                            attempt,
                            MAX_STREAM_RETRIES,
                            last_err
                        );

                        let backoff_ms = 500u64 * (1u64 << (attempt - 1));
                        if !crate::agent::service::helpers::cancellable_backoff(
                            cancel_token.as_ref(),
                            tokio::time::Duration::from_millis(backoff_ms),
                        )
                        .await
                        {
                            tracing::info!(
                                "🛑 Stream retry loop aborted — cancelled during backoff"
                            );
                            return Err(AgentError::Cancelled);
                        }

                        let mut retry_req =
                            LLMRequest::new(model_name.clone(), context.messages.clone())
                                .with_max_tokens(self.request_max_tokens_for_session(session_id));
                        retry_req.working_directory = Some(
                            self.get_working_directory_for_session(session_id)
                                .to_string_lossy()
                                .to_string(),
                        );
                        retry_req.session_id = Some(session_id);
                        if let Some(system) = &context.system_brain {
                            retry_req = retry_req.with_system(system.clone());
                        }
                        if self.tool_registry.count() > 0 {
                            retry_req =
                                retry_req.with_tools(self.tool_schemas_for_session(session_id));
                        }

                        match self
                            .stream_complete(
                                session_id,
                                retry_req,
                                cancel_token.as_ref(),
                                progress_callback.as_ref(),
                                if is_cli_provider {
                                    self.message_queue_callback.as_ref()
                                } else {
                                    None
                                },
                                if is_cli_provider {
                                    Some(&queued_buf)
                                } else {
                                    None
                                },
                                false,
                            )
                            .await
                        {
                            Ok(resp) => {
                                tracing::info!(
                                    "Stream retry {}/{} succeeded",
                                    attempt,
                                    MAX_STREAM_RETRIES
                                );
                                succeeded = Some(resp);
                                break;
                            }
                            Err(retry_err) => {
                                tracing::warn!(
                                    "Stream retry {}/{} failed: {}",
                                    attempt,
                                    MAX_STREAM_RETRIES,
                                    retry_err
                                );
                                last_err = retry_err;
                            }
                        }
                    }

                    if let Some(resp) = succeeded {
                        resp
                    } else if iter_is_truncation_continue {
                        tracing::warn!(
                            "All {} stream retries failed during a truncation-continue: \
                             aborting continuation rather than falling back to a different \
                             provider (would cause format drift).",
                            MAX_STREAM_RETRIES
                        );
                        if let Some(ref cb) = progress_callback {
                            let active_name = self.provider_name_for_session(session_id);
                            let err_snippet: String =
                                last_err.to_string().chars().take(120).collect();
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Continuation request to '{}/{}' failed after {} retries: {}. \
                                         Leaving the previous response truncated.",
                                        active_name, model_name, MAX_STREAM_RETRIES, err_snippet,
                                    ),
                                },
                            );
                        }
                        emit_retry_notices(
                            &self.provider_for_session(session_id),
                            session_id,
                            progress_callback.as_ref(),
                        );
                        return Err(AgentError::Provider(last_err));
                    } else {
                        tracing::warn!(
                            "All {} stream retries failed, checking for fallback provider",
                            MAX_STREAM_RETRIES
                        );

                        if let Some(ref cb) = progress_callback {
                            let active_name = self.provider_name_for_session(session_id);
                            let err_snippet: String =
                                last_err.to_string().chars().take(120).collect();
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Stream error on '{}/{}' after {} retries: {}. {}",
                                        active_name,
                                        model_name,
                                        MAX_STREAM_RETRIES,
                                        err_snippet,
                                        if self.has_fallback_provider() {
                                            "Switching to fallback provider..."
                                        } else {
                                            "No fallback provider configured."
                                        }
                                    ),
                                },
                            );
                        }

                        let stream_active_name = self
                            .provider
                            .read()
                            .ok()
                            .map(|p| p.name().to_string())
                            .unwrap_or_default();
                        let chain = self.fallback_chain_snapshot();
                        let stream_candidates: Vec<_> = chain
                            .iter()
                            .filter(|p| p.name() != stream_active_name)
                            .collect();

                        if stream_candidates.is_empty() {
                            emit_retry_notices(
                                &self.provider_for_session(session_id),
                                session_id,
                                progress_callback.as_ref(),
                            );
                            if let Some(ref cb) = progress_callback {
                                let reason =
                                    crate::provider::error::short_error_reason(&last_err);
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message:
                                            crate::provider::error::chain_exhausted_summary(
                                                &stream_active_name,
                                                &reason,
                                                &[],
                                            ),
                                    },
                                );
                            }
                            return Err(AgentError::Provider(last_err));
                        }

                        let stream_primary_reason =
                            crate::provider::error::short_error_reason(&last_err);
                        let mut stream_tried: Vec<String> = Vec::new();
                        let mut stream_succeeded = None;
                        for fallback in &stream_candidates {
                            let fb_name = fallback.name().to_string();
                            let fb_model = fallback.default_model().to_string();
                            tracing::info!(
                                "Stream fallback trying '{}' (model '{}')",
                                fb_name,
                                fb_model
                            );
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Trying fallback '{}/{}'...",
                                            fb_name, fb_model
                                        ),
                                    },
                                );
                            }

                            let mut fb_req =
                                LLMRequest::new(fb_model.clone(), context.messages.clone())
                                    .with_max_tokens(
                                        self.request_max_tokens_for_session(session_id),
                                    );
                            fb_req.working_directory = Some(
                                self.get_working_directory_for_session(session_id)
                                    .to_string_lossy()
                                    .to_string(),
                            );
                            fb_req.session_id = Some(session_id);
                            if let Some(system) = &context.system_brain {
                                fb_req = fb_req.with_system(system.clone());
                            }
                            if self.tool_registry.count() > 0 {
                                fb_req =
                                    fb_req.with_tools(self.tool_schemas_for_session(session_id));
                            }

                            let original_provider = self.provider_for_session(session_id);
                            self.swap_provider_for_session(
                                session_id,
                                (*fallback).clone(),
                                (*fallback)
                                    .active_subprovider_model()
                                    .unwrap_or_else(|| (*fallback).default_model().to_string()),
                            );
                            let mut restore_guard = FallbackProviderGuard {
                                service: self,
                                session_id,
                                original: Some(original_provider),
                            };
                            let fb_result = self
                                .stream_complete(
                                    session_id,
                                    fb_req,
                                    cancel_token.as_ref(),
                                    progress_callback.as_ref(),
                                    None,
                                    None,
                                    false,
                                )
                                .await;
                            match fb_result {
                                Ok(resp) => {
                                    let streak = self.bump_primary_failure_streak(session_id);
                                    let sticky = streak >= STICKY_FALLBACK_THRESHOLD;
                                    if sticky {
                                        restore_guard.original = None;
                                    }
                                    drop(restore_guard);
                                    stream_succeeded = Some(resp);
                                    if let Some(ref cb) = progress_callback {
                                        let primary_from_name =
                                            self.provider_name_for_session(session_id);
                                        cb(
                                            session_id,
                                            ProgressEvent::SelfHealingAlert {
                                                message: if sticky {
                                                    format!(
                                                        "Stream error → switched to {}/{} (sticky after {} rescues within {}m)",
                                                        fb_name,
                                                        fb_model,
                                                        streak,
                                                        failure_window::STICKY_FALLBACK_WINDOW
                                                            .as_secs()
                                                            / 60
                                                    )
                                                } else {
                                                    format!(
                                                        "Stream error → rescued by {}/{} ({}/{} within {}m; primary will be tried again next turn)",
                                                        fb_name,
                                                        fb_model,
                                                        streak,
                                                        STICKY_FALLBACK_THRESHOLD,
                                                        failure_window::STICKY_FALLBACK_WINDOW
                                                            .as_secs()
                                                            / 60
                                                    )
                                                },
                                            },
                                        );
                                        if sticky {
                                            cb(
                                                session_id,
                                                ProgressEvent::ProviderSwitched {
                                                    from_name: primary_from_name,
                                                    from_model: self
                                                        .provider_model_for_session(session_id),
                                                    to_name: fb_name.to_string(),
                                                    to_model: fb_model.to_string(),
                                                    reason: "stream_error".to_string(),
                                                },
                                            );
                                        }
                                    }
                                    if sticky {
                                        self.persist_sticky_pair(
                                            session_id,
                                            fb_name.to_string(),
                                            fb_model.to_string(),
                                        );
                                    }
                                    break;
                                }
                                Err(fb_err) => {
                                    drop(restore_guard);
                                    tracing::warn!(
                                        "Stream fallback '{}' failed: {} — trying next",
                                        fb_name,
                                        fb_err
                                    );
                                    stream_tried.push(format!(
                                        "{fb_name}/{fb_model}: {}",
                                        crate::provider::error::short_error_reason(&fb_err)
                                    ));
                                    last_err = fb_err;
                                }
                            }
                        }
                        match stream_succeeded {
                            Some(resp) => resp,
                            None => {
                                tracing::error!(
                                    "All {} stream fallback providers exhausted: [{}]",
                                    stream_candidates.len(),
                                    stream_candidates
                                        .iter()
                                        .map(|p| p.name())
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                );
                                emit_retry_notices(
                                    &self.provider_for_session(session_id),
                                    session_id,
                                    progress_callback.as_ref(),
                                );
                                if let Some(ref cb) = progress_callback {
                                    cb(
                                        session_id,
                                        ProgressEvent::SelfHealingAlert {
                                            message: crate::provider::error::chain_exhausted_summary(
                                                &stream_active_name,
                                                &stream_primary_reason,
                                                &stream_tried,
                                            ),
                                        },
                                    );
                                }
                                return Err(AgentError::Provider(last_err));
                            }
                        }
                    }
                }
                Err(e) if matches!(&e, crate::provider::ProviderError::ApiError { status, .. } if *status >= 500 && *status < 600) =>
                {
                    let err_msg = e.to_string();
                    tracing::warn!(
                        "Upstream 5xx error: {} — retrying up to {} times",
                        err_msg,
                        MAX_STREAM_RETRIES
                    );
                    let primary_from_name = self.provider_name_for_session(session_id);
                    let actual_model = {
                        let p = self.provider_for_session(session_id);
                        let supported = p.supported_models();
                        if !supported.is_empty() && !supported.iter().any(|m| m == &model_name) {
                            p.default_model().to_string()
                        } else {
                            model_name.clone()
                        }
                    };
                    let provider_model_dim = format!("{}/{}", primary_from_name, actual_model);
                    self.record_provider_feedback(
                        session_id,
                        "provider_error",
                        &provider_model_dim,
                        Some(&err_msg),
                    );

                    let mut last_err = e;
                    let mut succeeded = None;

                    for attempt in 1..=MAX_STREAM_RETRIES {
                        if cancel_token.as_ref().is_some_and(|t| t.is_cancelled()) {
                            tracing::info!(
                                "🛑 5xx retry loop aborted — cancelled before attempt {attempt}"
                            );
                            return Err(AgentError::Cancelled);
                        }
                        tracing::info!(
                            "5xx retry attempt {}/{} after: {}",
                            attempt,
                            MAX_STREAM_RETRIES,
                            last_err
                        );

                        let backoff_ms = 500u64 * (1u64 << (attempt - 1));
                        if !crate::agent::service::helpers::cancellable_backoff(
                            cancel_token.as_ref(),
                            tokio::time::Duration::from_millis(backoff_ms),
                        )
                        .await
                        {
                            tracing::info!("🛑 5xx retry loop aborted — cancelled during backoff");
                            return Err(AgentError::Cancelled);
                        }

                        let mut retry_req =
                            LLMRequest::new(model_name.clone(), context.messages.clone())
                                .with_max_tokens(self.request_max_tokens_for_session(session_id));
                        retry_req.working_directory = Some(
                            self.get_working_directory_for_session(session_id)
                                .to_string_lossy()
                                .to_string(),
                        );
                        retry_req.session_id = Some(session_id);
                        if let Some(system) = &context.system_brain {
                            retry_req = retry_req.with_system(system.clone());
                        }
                        if self.tool_registry.count() > 0 {
                            retry_req =
                                retry_req.with_tools(self.tool_schemas_for_session(session_id));
                        }

                        match self
                            .stream_complete(
                                session_id,
                                retry_req,
                                cancel_token.as_ref(),
                                progress_callback.as_ref(),
                                if is_cli_provider {
                                    self.message_queue_callback.as_ref()
                                } else {
                                    None
                                },
                                if is_cli_provider {
                                    Some(&queued_buf)
                                } else {
                                    None
                                },
                                false,
                            )
                            .await
                        {
                            Ok(resp) => {
                                tracing::info!(
                                    "5xx retry {}/{} succeeded",
                                    attempt,
                                    MAX_STREAM_RETRIES
                                );
                                succeeded = Some(resp);
                                break;
                            }
                            Err(retry_err) => {
                                tracing::warn!(
                                    "5xx retry {}/{} failed: {}",
                                    attempt,
                                    MAX_STREAM_RETRIES,
                                    retry_err
                                );
                                last_err = retry_err;
                            }
                        }
                    }

                    if let Some(resp) = succeeded {
                        resp
                    } else {
                        tracing::warn!(
                            "All {} 5xx retries failed, checking for fallback provider",
                            MAX_STREAM_RETRIES
                        );

                        if let Some(ref cb) = progress_callback {
                            let active_name = self.provider_name_for_session(session_id);
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "5xx error on '{}/{}' after {} retries. {}",
                                        active_name,
                                        model_name,
                                        MAX_STREAM_RETRIES,
                                        if self.has_fallback_provider() {
                                            "Switching to fallback provider..."
                                        } else {
                                            "No fallback provider configured."
                                        }
                                    ),
                                },
                            );
                        }

                        let stream_active_name = self
                            .provider
                            .read()
                            .ok()
                            .map(|p| p.name().to_string())
                            .unwrap_or_default();
                        let chain = self.fallback_chain_snapshot();
                        let stream_candidates: Vec<_> = chain
                            .iter()
                            .filter(|p| p.name() != stream_active_name)
                            .collect();

                        if stream_candidates.is_empty() {
                            emit_retry_notices(
                                &self.provider_for_session(session_id),
                                session_id,
                                progress_callback.as_ref(),
                            );
                            if let Some(ref cb) = progress_callback {
                                let reason =
                                    crate::provider::error::short_error_reason(&last_err);
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message:
                                            crate::provider::error::chain_exhausted_summary(
                                                &stream_active_name,
                                                &reason,
                                                &[],
                                            ),
                                    },
                                );
                            }
                            return Err(AgentError::Provider(last_err));
                        }

                        let stream_primary_reason =
                            crate::provider::error::short_error_reason(&last_err);
                        let mut stream_tried: Vec<String> = Vec::new();
                        let mut stream_succeeded = None;
                        for fallback in &stream_candidates {
                            let fb_name = fallback.name().to_string();
                            let fb_model = fallback.default_model().to_string();
                            tracing::info!("5xx fallback trying '{}/{}'", fb_name, fb_model);
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Trying fallback '{}/{}'...",
                                            fb_name, fb_model
                                        ),
                                    },
                                );
                            }

                            let mut fb_req =
                                LLMRequest::new(fb_model.clone(), context.messages.clone())
                                    .with_max_tokens(
                                        self.request_max_tokens_for_session(session_id),
                                    );
                            fb_req.working_directory = Some(
                                self.get_working_directory_for_session(session_id)
                                    .to_string_lossy()
                                    .to_string(),
                            );
                            fb_req.session_id = Some(session_id);
                            if let Some(system) = &context.system_brain {
                                fb_req = fb_req.with_system(system.clone());
                            }
                            if self.tool_registry.count() > 0 {
                                fb_req =
                                    fb_req.with_tools(self.tool_schemas_for_session(session_id));
                            }

                            match self
                                .stream_complete(
                                    session_id,
                                    fb_req,
                                    cancel_token.as_ref(),
                                    progress_callback.as_ref(),
                                    if is_cli_provider {
                                        self.message_queue_callback.as_ref()
                                    } else {
                                        None
                                    },
                                    if is_cli_provider {
                                        Some(&queued_buf)
                                    } else {
                                        None
                                    },
                                    false,
                                )
                                .await
                            {
                                Ok(resp) => {
                                    tracing::info!(
                                        "5xx fallback succeeded with '{}/{}'",
                                        fb_name,
                                        fb_model
                                    );
                                    stream_succeeded = Some(resp);
                                    let streak = self.bump_primary_failure_streak(session_id);
                                    let sticky = streak >= STICKY_FALLBACK_THRESHOLD;
                                    if let Some(ref cb) = progress_callback {
                                        let primary_from_name =
                                            self.provider_name_for_session(session_id);
                                        cb(
                                            session_id,
                                            ProgressEvent::SelfHealingAlert {
                                                message: if sticky {
                                                    format!(
                                                        "5xx error → switched to {}/{} (sticky after {} rescues within {}m)",
                                                        fb_name,
                                                        fb_model,
                                                        streak,
                                                        failure_window::STICKY_FALLBACK_WINDOW
                                                            .as_secs()
                                                            / 60
                                                    )
                                                } else {
                                                    format!(
                                                        "5xx error → rescued by {}/{} ({}/{} within {}m; primary will be tried again next turn)",
                                                        fb_name,
                                                        fb_model,
                                                        streak,
                                                        STICKY_FALLBACK_THRESHOLD,
                                                        failure_window::STICKY_FALLBACK_WINDOW
                                                            .as_secs()
                                                            / 60
                                                    )
                                                },
                                            },
                                        );
                                        if sticky {
                                            cb(
                                                session_id,
                                                ProgressEvent::ProviderSwitched {
                                                    from_name: primary_from_name,
                                                    from_model: self
                                                        .provider_model_for_session(session_id),
                                                    to_name: fb_name.clone(),
                                                    to_model: fb_model.clone(),
                                                    reason: "5xx_error".to_string(),
                                                },
                                            );
                                        }
                                    }
                                    if sticky {
                                        self.swap_provider_for_session(
                                            session_id,
                                            (*fallback).clone(),
                                            (*fallback).active_subprovider_model().unwrap_or_else(
                                                || (*fallback).default_model().to_string(),
                                            ),
                                        );
                                        self.persist_sticky_pair(
                                            session_id,
                                            fb_name.clone(),
                                            fb_model.clone(),
                                        );
                                    }
                                    break;
                                }
                                Err(fb_err) => {
                                    tracing::warn!(
                                        "5xx fallback '{}/{}' failed: {}",
                                        fb_name,
                                        fb_model,
                                        fb_err
                                    );
                                    stream_tried.push(format!(
                                        "{fb_name}/{fb_model}: {}",
                                        crate::provider::error::short_error_reason(&fb_err)
                                    ));
                                }
                            }
                        }

                        if let Some(resp) = stream_succeeded {
                            resp
                        } else {
                            tracing::error!(
                                "All {} 5xx fallback providers exhausted: [{}]",
                                stream_candidates.len(),
                                stream_candidates
                                    .iter()
                                    .map(|p| p.name())
                                    .collect::<Vec<_>>()
                                    .join(", "),
                            );
                            emit_retry_notices(
                                &self.provider_for_session(session_id),
                                session_id,
                                progress_callback.as_ref(),
                            );
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message:
                                            crate::provider::error::chain_exhausted_summary(
                                                &stream_active_name,
                                                &stream_primary_reason,
                                                &stream_tried,
                                            ),
                                    },
                                );
                            }
                            return Err(AgentError::Provider(last_err));
                        }
                    }
                }
                Err(e) => {
                    let err_msg = e.to_string();
                    let active_name = self.provider_name_for_session(session_id);
                    tracing::warn!(
                        "Provider error from {}: {} — walking fallback chain",
                        active_name,
                        err_msg
                    );
                    self.record_provider_feedback(
                        session_id,
                        "provider_error",
                        &format!("{}/{}", active_name, model_name),
                        Some(&err_msg),
                    );

                    let chain = self.fallback_chain_snapshot();
                    let fallback_candidates: Vec<_> =
                        chain.iter().filter(|p| p.name() != active_name).collect();

                    if fallback_candidates.is_empty() {
                        tracing::warn!(
                            "No fallback providers configured for {} error — \
                             user should configure a fallback chain",
                            active_name
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: "No fallback provider available. \
                                         Configure one with /models"
                                        .to_string(),
                                },
                            );
                        }
                        return Err(AgentError::Provider(e));
                    }

                    let primary_reason = crate::provider::error::short_error_reason(&e);
                    let mut last_err = e;
                    let mut tried: Vec<String> = Vec::new();
                    let mut succeeded = None;

                    for fallback in &fallback_candidates {
                        let fb_name = fallback.name().to_string();
                        let fb_model = fallback.default_model().to_string();
                        tracing::info!(
                            "Fallback trying '{}/{}' for provider error",
                            fb_name,
                            fb_model
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Trying fallback '{}/{}'...",
                                        fb_name, fb_model
                                    ),
                                },
                            );
                        }

                        let mut fb_req =
                            LLMRequest::new(fb_model.clone(), context.messages.clone())
                                .with_max_tokens(self.request_max_tokens_for_session(session_id));
                        fb_req.working_directory = Some(
                            self.get_working_directory_for_session(session_id)
                                .to_string_lossy()
                                .to_string(),
                        );
                        fb_req.session_id = Some(session_id);
                        if let Some(system) = &context.system_brain {
                            fb_req = fb_req.with_system(system.clone());
                        }
                        if self.tool_registry.count() > 0 {
                            fb_req = fb_req.with_tools(self.tool_schemas_for_session(session_id));
                        }

                        self.swap_provider_for_session(
                            session_id,
                            (*fallback).clone(),
                            (*fallback)
                                .active_subprovider_model()
                                .unwrap_or_else(|| (*fallback).default_model().to_string()),
                        );

                        match self
                            .stream_complete(
                                session_id,
                                fb_req,
                                cancel_token.as_ref(),
                                progress_callback.as_ref(),
                                if is_cli_provider {
                                    self.message_queue_callback.as_ref()
                                } else {
                                    None
                                },
                                if is_cli_provider {
                                    Some(&queued_buf)
                                } else {
                                    None
                                },
                                false,
                            )
                            .await
                        {
                            Ok(resp) => {
                                tracing::info!("Fallback '{}/{}' succeeded", fb_name, fb_model);
                                succeeded = Some(resp);
                                break;
                            }
                            Err(fb_err) => {
                                tracing::warn!(
                                    "Fallback '{}/{}' also failed: {}",
                                    fb_name,
                                    fb_model,
                                    fb_err
                                );
                                tried.push(format!(
                                    "{fb_name}/{fb_model}: {}",
                                    crate::provider::error::short_error_reason(&fb_err)
                                ));
                                last_err = fb_err;
                            }
                        }
                    }

                    if let Some(resp) = succeeded {
                        resp
                    } else {
                        tracing::error!(
                            "All {} fallback providers exhausted: [{}]",
                            fallback_candidates.len(),
                            fallback_candidates
                                .iter()
                                .map(|p| p.name())
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                        emit_retry_notices(
                            &self.provider_for_session(session_id),
                            session_id,
                            progress_callback.as_ref(),
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: crate::provider::error::chain_exhausted_summary(
                                        &active_name,
                                        &primary_reason,
                                        &tried,
                                    ),
                                },
                            );
                        }
                        return Err(AgentError::Provider(last_err));
                    }
                }
            };

            emit_retry_notices(
                &self.provider_for_session(session_id),
                session_id,
                progress_callback.as_ref(),
            );

            refresh_cli_flags(
                &self.provider_for_session(session_id),
                &mut is_cli_provider,
                &mut cli_owns_context,
            );

            let rotated_this_iteration = self.provider_for_session(session_id).take_swap_event();
            if let Some(ref swap) = rotated_this_iteration {
                let reason = if swap.reason.is_empty() {
                    "unavailable".to_string()
                } else {
                    swap.reason.clone()
                };
                if let Some(ref cb) = progress_callback {
                    cb(
                        session_id,
                        ProgressEvent::SelfHealingAlert {
                            message: format!(
                                "Switched to {}/{} — {}/{} {}",
                                swap.to_name,
                                swap.to_model,
                                swap.from_name,
                                swap.from_model,
                                reason
                            ),
                        },
                    );
                    cb(
                        session_id,
                        ProgressEvent::ProviderSwitched {
                            from_name: swap.from_name.clone(),
                            from_model: swap.from_model.clone(),
                            to_name: swap.to_name.clone(),
                            to_model: swap.to_model.clone(),
                            reason,
                        },
                    );
                }
                self.persist_sticky_pair(session_id, swap.to_name.clone(), swap.to_model.clone());
            }

            let is_cli_too_long = is_cli_provider
                && response.content.iter().any(|b| {
                    if let ContentBlock::Text { text } = b {
                        text.trim().starts_with("Prompt is too long")
                            || text.contains("prompt is too long")
                    } else {
                        false
                    }
                });

            if is_cli_too_long {
                tracing::warn!(
                    "CLI returned 'Prompt is too long' as content — triggering emergency compaction"
                );
                let too_long_pre_truncate =
                    (context.max_tokens as f64 * 0.85).max(16_000.0) as usize;
                if context.token_count > too_long_pre_truncate {
                    context.hard_truncate_to(too_long_pre_truncate);
                }
                let compacted = self
                    .compact_context(
                        session_id,
                        &mut context,
                        &model_name,
                        cancel_token.as_ref(),
                        CompactionNotifier::auto_from(session_id, progress_callback.as_ref()),
                    )
                    .await;
                emit_retry_notices(
                    &self.provider_for_session(session_id),
                    session_id,
                    progress_callback.as_ref(),
                );
                match compacted {
                    Ok((_summary, applied_marker)) => {
                        let _ = message_service
                            .create_message(session_id, "user".to_string(), applied_marker)
                            .await;
                    }
                    Err(e) => {
                        tracing::error!(
                            "Emergency compaction also failed: {} — hard truncating",
                            e
                        );
                        const KEEP_MESSAGES: usize = 24;
                        let total = context.messages.len();
                        if total > KEEP_MESSAGES {
                            context.messages.drain(..total - KEEP_MESSAGES);
                        }
                    }
                }
                if let Some(ref cb) = progress_callback {
                    cb(session_id, ProgressEvent::TokenCount(context.token_count));
                }
                continue;
            }

            let is_claude_cli = self.provider_for_session(session_id).name() == "claude-cli";
            let reported_usage = response.usage.context_input() > 0;
            let tiktoken_estimate = || {
                let baseline = self.base_context_tokens();
                let estimate = context.token_count as u32 + baseline;
                tracing::debug!(
                    "Provider reported no usage, using tiktoken estimate: {} ({} msg + {} baseline (system + tool schemas))",
                    estimate,
                    context.token_count,
                    baseline
                );
                estimate
            };
            let call_input_tokens = if reported_usage {
                response.usage.input_tokens
            } else {
                tiktoken_estimate()
            };
            let call_context_tokens = if reported_usage && !is_claude_cli {
                response.usage.context_input()
            } else {
                tiktoken_estimate()
            };
            if reported_usage
                && !is_claude_cli
                && !is_implausible_token_report(
                    context.token_count,
                    self.base_context_tokens() as usize,
                    call_context_tokens as usize,
                )
            {
                context.record_provider_reported_tokens(call_context_tokens as usize);
            }
            total_input_tokens += call_input_tokens;
            last_iter_input_tokens = call_context_tokens;
            total_output_tokens += response.usage.output_tokens;
            if let Some(secs) = response.streaming_active_secs {
                total_streaming_active_secs += secs;
            }
            total_cache_creation += if response.usage.billing_cache_creation > 0 {
                response.usage.billing_cache_creation
            } else {
                response.usage.cache_creation_tokens
            };
            if !response.usage.cache_read_unreported {
                cache_read_reported = true;
            }
            total_cache_read += if response.usage.billing_cache_read > 0 {
                response.usage.billing_cache_read
            } else {
                response.usage.cache_read_tokens
            };
            match response.usage.cost_usd {
                Some(c) => reported_cost_sum = Some(reported_cost_sum.unwrap_or(0.0) + c),
                None => cost_missing_iters += 1,
            };

            if is_cli_provider && !is_claude_cli {
                let cli_context = response.usage.context_input() as usize;
                if cli_context > 0 {
                    let estimate = context.token_count;
                    if estimate >= 1000 && cli_context > estimate.saturating_mul(10) {
                        tracing::warn!(
                            "CLI context calibration REJECTED: {} → {} ({}× estimate, \
                             likely cumulative/inflated; keeping local estimate). \
                             Provider: {}, model: {}",
                            estimate,
                            cli_context,
                            cli_context / estimate.max(1),
                            self.provider_for_session(session_id).name(),
                            model_name,
                        );
                    } else {
                        tracing::info!(
                            "CLI context calibration: {} → {} (from per-call cache tokens)",
                            context.token_count,
                            cli_context,
                        );
                        context.token_count = cli_context;
                    }
                }
            } else if is_claude_cli {
                tracing::debug!(
                    "Claude CLI: keeping local estimate {} (reported context_input={} \
                     ignored — represents Claude's internal cache, not our sent context)",
                    context.token_count,
                    response.usage.context_input(),
                );
            } else {
                let api_input = response.usage.context_input() as usize;
                let overhead = self.base_context_tokens() as usize;
                let real_message_tokens = api_input.saturating_sub(overhead);
                let tool_tokens = self.actual_tool_schema_tokens();
                match evaluate_token_report(context.token_count, tool_tokens, real_message_tokens) {
                    TokenReport::Adopt(actual) => {
                        tracing::debug!(
                            "Token calibration: estimated {} → API actual {}",
                            context.token_count,
                            actual,
                        );
                        context.token_count = actual;
                    }
                    TokenReport::RejectImplausible => {
                        let expected = context.token_count + tool_tokens;
                        tracing::warn!(
                            "Token usage REJECTED: provider '{}' reported {} input tokens, but \
                             the real content is ~{} ({} system+messages + {} tool schemas) — \
                             {}× over. Endpoint is over-reporting; keeping local estimate {} so \
                             the ctx counter and cost stay accurate.",
                            self.provider_for_session(session_id).name(),
                            api_input,
                            expected,
                            context.token_count,
                            tool_tokens,
                            real_message_tokens / expected.max(1),
                            context.token_count,
                        );
                    }
                    TokenReport::BelowSanityFloor => {
                        if real_message_tokens > 0 {
                            tracing::warn!(
                                "Token calibration skipped: api_input={}, overhead={}, result={} (below sanity threshold)",
                                api_input,
                                overhead,
                                real_message_tokens,
                            );
                        }
                    }
                    TokenReport::ImplausibleDrop => {
                        tracing::warn!(
                            "Token calibration skipped: provider '{}' reported {} message tokens \
                             against a local estimate of {} — too steep a drop to be a real \
                             prompt, keeping the estimate.",
                            self.provider_for_session(session_id).name(),
                            real_message_tokens,
                            context.token_count,
                        );
                    }
                }
            }
            if let Some(ref cb) = progress_callback {
                cb(session_id, ProgressEvent::TokenCount(context.token_count));
            }
            if has_progress_override && let Some(ref cb) = self.progress_callback {
                cb(session_id, ProgressEvent::TokenCount(context.token_count));
            }

            if let Some(ref outcome) = if cli_owns_context {
                None
            } else {
                self.enforce_context_budget(
                    session_id,
                    &mut context,
                    &model_name,
                    cancel_token.as_ref(),
                    &progress_callback,
                    super::compaction::BudgetPhase::MidLoop,
                )
                .await
            } {
                if let Err(e) = message_service
                    .create_message(
                        session_id,
                        "user".to_string(),
                        outcome.marker(" after token calibration revealed high context usage"),
                    )
                    .await
                {
                    tracing::error!(
                        "Failed to persist post-calibration compaction marker: {}",
                        e
                    );
                }
                context.add_message(Message::user(
                    "[SYSTEM: Context was auto-compacted after calibration. \
                     Review the summary above. The \"IMMEDIATE TASK\" section tells you \
                     exactly what to do next. Continue that task immediately. \
                     Do NOT start a new topic or deviate to unrelated work.]"
                        .to_string(),
                ));
            }

            if response.stop_reason.is_none()
                && let Some(ref token) = cancel_token
                && token.is_cancelled()
            {
                if is_cli_provider {
                    let segments: Vec<CliSegment> = cli_segments
                        .lock()
                        .map(|mut s| s.drain(..).collect())
                        .unwrap_or_default();
                    let mut pending_tools: Vec<serde_json::Value> = Vec::new();
                    for seg in segments {
                        match seg {
                            CliSegment::Text(text) => {
                                if !pending_tools.is_empty() {
                                    let marker = format!(
                                        "\n<!-- tools-v2: {} -->\n",
                                        serde_json::to_string(&pending_tools).unwrap_or_default()
                                    );
                                    accumulated_text.push_str(&marker);
                                    pending_tools.clear();
                                }
                                if is_duplicate_iteration_text(&accumulated_text, &text) {
                                    continue;
                                }
                                if !accumulated_text.is_empty() {
                                    accumulated_text.push_str("\n\n");
                                }
                                accumulated_text.push_str(&text);
                            }
                            CliSegment::Tool(entry) => {
                                pending_tools.push(entry);
                            }
                        }
                    }
                    if !pending_tools.is_empty() {
                        let marker = format!(
                            "\n<!-- tools-v2: {} -->\n",
                            serde_json::to_string(&pending_tools).unwrap_or_default()
                        );
                        accumulated_text.push_str(&marker);
                    }

                    if let Some(ref tx) = cli_persist_tx {
                        let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
                        if tx.send(CliPersist::Flush(ack_tx)).is_ok() && ack_rx.await.is_err() {
                            tracing::warn!("CLI live persist: flush ack dropped (cancel)");
                        }
                    }

                    let mut cancel_content = String::new();

                    if let Some(ref reasoning) = reasoning_text
                        && !reasoning.trim().is_empty()
                    {
                        cancel_content.push_str(&format!(
                            "<!-- reasoning -->\n{}\n<!-- /reasoning -->\n\n",
                            reasoning
                        ));
                    }

                    for block in &response.content {
                        if let ContentBlock::Text { text } = block
                            && !text.trim().is_empty()
                        {
                            if !is_duplicate_iteration_text(&accumulated_text, text) {
                                cancel_content.push_str(&format!("{}\n\n", text));
                                if !accumulated_text.is_empty() {
                                    accumulated_text.push_str("\n\n");
                                }
                                accumulated_text.push_str(text);
                            }
                        }
                    }

                    if !cancel_content.is_empty()
                        && let Err(e) = message_service
                            .append_content(assistant_db_msg.id, &cancel_content)
                            .await
                    {
                        tracing::warn!("CLI cancel persist: append failed: {e}");
                    }
                } else {
                    let mut cancel_content = String::new();
                    if let Some(ref reasoning) = reasoning_text
                        && !reasoning.trim().is_empty()
                    {
                        cancel_content.push_str(&format!(
                            "<!-- reasoning -->\n{}\n<!-- /reasoning -->\n\n",
                            reasoning
                        ));
                    }
                    for block in &response.content {
                        if let ContentBlock::Text { text } = block
                            && !text.trim().is_empty()
                            && !is_duplicate_iteration_text(&accumulated_text, text)
                        {
                            if !accumulated_text.is_empty() {
                                accumulated_text.push_str("\n\n");
                            }
                            accumulated_text.push_str(text);
                            cancel_content.push_str(&format!("{}\n\n", text));
                        }
                    }
                    if !cancel_content.is_empty() {
                        let _ = message_service
                            .append_content(assistant_db_msg.id, &cancel_content)
                            .await;
                    }
                }
                tracing::info!(
                    "Stream cancelled by user — saving partial text ({} chars)",
                    accumulated_text.len()
                );
                break;
            }

            if response.stop_reason.is_none() {
                if stream_retry_count < MAX_STREAM_RETRIES {
                    stream_retry_count += 1;
                    tracing::warn!(
                        "🔄 Stream dropped without completion (no stop_reason) at iteration {}. \
                         Retrying ({}/{}) — partial content discarded.",
                        iteration,
                        stream_retry_count,
                        MAX_STREAM_RETRIES,
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::RetryAttempt {
                                attempt: stream_retry_count,
                                max: MAX_STREAM_RETRIES,
                                reason: "stream dropped".to_string(),
                            },
                        );
                    }
                    total_input_tokens -= response.usage.input_tokens;
                    total_output_tokens -= response.usage.output_tokens;
                    total_cache_creation =
                        total_cache_creation.saturating_sub(response.usage.cache_creation_tokens);
                    total_cache_read =
                        total_cache_read.saturating_sub(response.usage.cache_read_tokens);
                    match response.usage.cost_usd {
                        Some(c) => reported_cost_sum = reported_cost_sum.map(|s| s - c),
                        None => cost_missing_iters = cost_missing_iters.saturating_sub(1),
                    }
                    iteration -= 1;
                    continue;
                } else {
                    tracing::warn!(
                        "⚠️ Provider stream dropped {} times consecutively with 0 content \
                         (content_blocks: {}, stop_reason: None) — attempting fallback before failing.",
                        MAX_STREAM_RETRIES,
                        response.content.len(),
                    );

                    self.record_provider_feedback(
                        session_id,
                        "stream_drop",
                        &model_name,
                        Some(&format!(
                            "retries={}, content_blocks={}, provider={}",
                            MAX_STREAM_RETRIES,
                            response.content.len(),
                            self.provider_for_session(session_id).name(),
                        )),
                    );

                    let fallback_reason =
                        format!("stream dropped {} times with 0 content", MAX_STREAM_RETRIES,);
                    if self.provider_for_session(session_id).force_next_fallback(
                        &fallback_reason,
                        &self.provider_model_for_session(session_id),
                    ) {
                        tracing::info!(
                            "🔄 Fallback triggered after stream drops — retrying with next provider"
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Stream dropped {} times — switching to fallback provider",
                                        MAX_STREAM_RETRIES,
                                    ),
                                },
                            );
                        }
                        stream_retry_count = 0;
                        total_input_tokens -= response.usage.input_tokens;
                        total_output_tokens -= response.usage.output_tokens;
                        total_cache_creation = total_cache_creation
                            .saturating_sub(response.usage.cache_creation_tokens);
                        total_cache_read =
                            total_cache_read.saturating_sub(response.usage.cache_read_tokens);
                        match response.usage.cost_usd {
                            Some(c) => reported_cost_sum = reported_cost_sum.map(|s| s - c),
                            None => cost_missing_iters = cost_missing_iters.saturating_sub(1),
                        }
                        iteration -= 1;
                        continue;
                    }

                    let drop_msg = format!(
                        "Provider stream dropped {} times consecutively. \
                         The request could not be completed. \
                         Check the logs (see Known paths) for details.",
                        MAX_STREAM_RETRIES,
                    );
                    tracing::error!(
                        "🚨 {} No fallback provider available. Content blocks: {}, stop_reason: None",
                        drop_msg,
                        response.content.len(),
                    );
                    if response.content.iter().all(
                        |b| !matches!(b, ContentBlock::Text { text } if !text.trim().is_empty()),
                    ) {
                        response.content.push(ContentBlock::Text {
                            text: format!("⚠️ {}", drop_msg),
                        });
                    }
                    stream_retry_count = 0;
                }
            } else {
                if stream_retry_count > 0 {
                    let tool_count = response
                        .content
                        .iter()
                        .filter(|b| matches!(b, ContentBlock::ToolUse { .. }))
                        .count() as i64;
                    let prov = self.provider_name_for_session(session_id);
                    let mdl = Some(self.provider_model_for_session(session_id));
                    let sid = session_id.to_string();
                    crate::db::repository::AnalyticsEventRepository::emit_streaming_recovery(
                        &sid,
                        Some(&prov),
                        mdl.as_deref(),
                        tool_count,
                    );
                }
                stream_retry_count = 0;
            }

            tracing::debug!("Response has {} content blocks", response.content.len());

            if is_dialagram {
                let mut stripped_bytes = 0usize;
                let mut stripped_preview = String::new();
                response.content.retain_mut(|b| match b {
                    ContentBlock::Text { text } => {
                        if let Some(remainder) =
                            super::gaslighting::strip_gaslighting_preamble(text)
                        {
                            let removed = text.len().saturating_sub(remainder.len());
                            stripped_bytes += removed;
                            if stripped_preview.is_empty() {
                                stripped_preview = text.chars().take(80).collect::<String>();
                            }
                            if remainder.trim().is_empty() {
                                return false;
                            }
                            *text = remainder;
                            return true;
                        }
                        if super::gaslighting::is_gaslighting_preamble(text) {
                            stripped_bytes += text.len();
                            if stripped_preview.is_empty() {
                                stripped_preview = text.chars().take(80).collect::<String>();
                            }
                            return false;
                        }
                        true
                    }
                    _ => true,
                });
                if stripped_bytes > 0 {
                    let had_tool_use = response
                        .content
                        .iter()
                        .any(|b| matches!(b, ContentBlock::ToolUse { .. }));
                    tracing::warn!(
                        "[GASLIGHT_STRIP] dropped {} bytes of refusal (had_tool_use={}) — preview: {:?}",
                        stripped_bytes,
                        had_tool_use,
                        stripped_preview
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::StripStreamedContent {
                                bytes: stripped_bytes,
                                reason: format!(
                                    "gaslighting refusal ({} bytes) stripped (had_tool_use={})",
                                    stripped_bytes, had_tool_use
                                ),
                            },
                        );
                    }
                }
            }

            let mut iteration_text = String::new();
            let mut tool_uses: Vec<(String, String, Value)> = Vec::new();

            for (i, block) in response.content.iter().enumerate() {
                match block {
                    ContentBlock::Text { text } => {
                        tracing::debug!(
                            "Block {}: Text ({}...)",
                            i,
                            &text.chars().take(50).collect::<String>()
                        );
                        if !text.trim().is_empty() {
                            if !iteration_text.is_empty() {
                                iteration_text.push_str("\n\n");
                            }
                            iteration_text.push_str(text);
                        }
                    }
                    ContentBlock::ToolUse { id, name, input } => {
                        let input_keys: Vec<_> = input
                            .as_object()
                            .map(|o| o.keys().cloned().collect())
                            .unwrap_or_default();
                        tracing::info!(
                            "[TOOL_EXEC] 📥 Tool call received: name={}, id={}, input_keys={:?}",
                            name,
                            id,
                            input_keys
                        );

                        if input.as_object().map(|o| o.is_empty()).unwrap_or(true) {
                            let has_required = self
                                .tool_registry
                                .get(name.as_str())
                                .map(|t| {
                                    t.input_schema()
                                        .get("required")
                                        .and_then(|r| r.as_array())
                                        .map(|a| !a.is_empty())
                                        .unwrap_or(false)
                                })
                                .unwrap_or(true);
                            if has_required {
                                tracing::error!(
                                    "[TOOL_EXEC] ⚠️ Tool '{}' received empty input — tool call will fail",
                                    name
                                );
                            } else {
                                tracing::debug!(
                                    "[TOOL_EXEC] Tool '{}' called with empty input (schema has no required fields, this is fine)",
                                    name
                                );
                            }
                        }

                        let (norm_name, norm_input) =
                            Self::normalize_tool_call(name.clone(), input.clone());

                        tool_uses.push((id.clone(), norm_name, norm_input));
                    }
                    _ => {
                        tracing::debug!("Block {}: Other content block", i);
                    }
                }
            }

            if iteration_text.contains("<!--") {
                iteration_text = Self::strip_html_comments(&iteration_text);
            }

            if Self::has_xml_tool_block(&iteration_text) {
                let parsed = Self::parse_xml_tool_calls(&iteration_text);
                if !parsed.is_empty() {
                    tracing::info!(
                        "Recovered {} XML tool call(s) from content text",
                        parsed.len()
                    );
                    for (name, input) in parsed {
                        let synthetic_id = format!("xml-{}", uuid::Uuid::new_v4().simple());
                        tool_uses.push((synthetic_id.clone(), name.clone(), input.clone()));
                        response.content.push(ContentBlock::ToolUse {
                            id: synthetic_id,
                            name,
                            input,
                        });
                    }
                    iteration_text = Self::strip_xml_tool_calls(&iteration_text);
                }
            }

            if is_cli_provider {
                let segments: Vec<CliSegment> = cli_segments
                    .lock()
                    .map(|mut s| s.drain(..).collect())
                    .unwrap_or_default();
                let mut pending_tools: Vec<serde_json::Value> = Vec::new();
                for seg in segments {
                    match seg {
                        CliSegment::Text(text) => {
                            if !pending_tools.is_empty() {
                                let marker = format!(
                                    "\n<!-- tools-v2: {} -->\n",
                                    serde_json::to_string(&pending_tools).unwrap_or_default()
                                );
                                accumulated_text.push_str(&marker);
                                pending_tools.clear();
                            }
                            if is_duplicate_iteration_text(&accumulated_text, &text) {
                                continue;
                            }
                            if !accumulated_text.is_empty() {
                                accumulated_text.push_str("\n\n");
                            }
                            accumulated_text.push_str(&text);
                        }
                        CliSegment::Tool(entry) => {
                            pending_tools.push(entry);
                        }
                    }
                }
                if !pending_tools.is_empty() {
                    let marker = format!(
                        "\n<!-- tools-v2: {} -->\n",
                        serde_json::to_string(&pending_tools).unwrap_or_default()
                    );
                    accumulated_text.push_str(&marker);
                }

                if let Some(ref tx) = cli_persist_tx {
                    let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
                    if tx.send(CliPersist::Flush(ack_tx)).is_ok() && ack_rx.await.is_err() {
                        tracing::warn!("CLI live persist: flush ack dropped (final)");
                    }
                }

                if let Some(ref reasoning) = reasoning_text
                    && !reasoning.trim().is_empty()
                {
                    let reasoning_block =
                        format!("<!-- reasoning -->\n{}\n<!-- /reasoning -->\n\n", reasoning);
                    if let Err(e) = message_service
                        .append_content(assistant_db_msg.id, &reasoning_block)
                        .await
                    {
                        tracing::warn!("CLI persist: reasoning append failed: {e}");
                    }
                }
            } else {
                let iteration_is_phantom = !iteration_text.is_empty()
                    && tool_uses.is_empty()
                    && super::phantom::has_phantom_tool_intent_no_tools(&iteration_text)
                    && (tool_calls_completed_this_turn == 0
                        || super::phantom::has_forward_intent_post_success(&iteration_text));

                let mut iter_content = String::new();
                if let Some(ref reasoning) = reasoning_text
                    && !reasoning.trim().is_empty()
                {
                    iter_content.push_str(&format!(
                        "<!-- reasoning -->\n{}\n<!-- /reasoning -->\n\n",
                        reasoning
                    ));
                }
                if iteration_is_phantom {
                    tracing::debug!(
                        "[phantom] Persisting phantom-blocked iteration with flag \
                         (text_len={}, has_reasoning={})",
                        iteration_text.len(),
                        reasoning_text
                            .as_deref()
                            .map(|r| !r.trim().is_empty())
                            .unwrap_or(false),
                    );
                    if !iteration_text.is_empty() {
                        iter_content.push_str(&format!("{}\n\n", iteration_text));
                    }
                    if !iter_content.is_empty() {
                        iter_content.insert_str(0, "<!-- phantom_blocked=1 -->\n");
                        iter_content.push_str("\n<!-- /phantom_blocked=1 -->\n");
                        if let Err(e) = message_service
                            .append_content(assistant_db_msg.id, &iter_content)
                            .await
                        {
                            tracing::warn!("failed to persist phantom-blocked iteration: {e}");
                        }
                    }
                } else {
                    if !iteration_text.is_empty()
                        && !is_duplicate_iteration_text(&accumulated_text, &iteration_text)
                    {
                        if !accumulated_text.is_empty() {
                            accumulated_text.push_str("\n\n");
                        }
                        accumulated_text.push_str(&iteration_text);
                        iter_content.push_str(&format!("{}\n\n", iteration_text));
                    }
                    if !iter_content.is_empty()
                        && let Err(e) = message_service
                            .append_content(assistant_db_msg.id, &iter_content)
                            .await
                    {
                        tracing::warn!("failed to append iteration content to DB: {e}");
                    }
                }
            }

            tracing::debug!("Found {} tool uses to execute", tool_uses.len());

            if is_cli_provider && !tool_uses.is_empty() {
                iteration_text.clear();
                tool_uses.clear();
            }

            if tool_uses.is_empty() {
                let (queued_msg, from_buf) = {
                    let buffered = queued_buf.lock().await.take();
                    if buffered.is_some() {
                        (buffered, true)
                    } else if let Some(ref queue_cb) = self.message_queue_callback {
                        (queue_cb(session_id).await, false)
                    } else {
                        (None, false)
                    }
                };
                if let Some(queued_msg) = queued_msg {
                    tracing::info!("Injecting queued user message (from_buf={})", from_buf);
                    if !iteration_text.is_empty()
                        && let Some(ref cb) = progress_callback
                        && crate::provider::kimi_reasoning::streams_reasoning_inline(
                            self.provider_for_session(session_id).base_url(),
                        )
                    {
                        let combined = match reasoning_text.as_deref() {
                            Some(r) if !r.trim().is_empty() => {
                                format!("{r}\n{iteration_text}")
                            }
                            _ => iteration_text.clone(),
                        };
                        cb(
                            session_id,
                            ProgressEvent::IntermediateText {
                                text: String::new(),
                                reasoning: Some(combined),
                            },
                        );
                    }
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::QueuedUserMessage {
                                text: queued_msg.display_text.clone(),
                            },
                        );
                    }
                    let assistant_text = response
                        .content
                        .iter()
                        .filter_map(|b| match b {
                            ContentBlock::Text { text } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let had_draft = !assistant_text.trim().is_empty();
                    context.add_message(Message::assistant(assistant_text));
                    let injected = Message::user(super::queued_fold::injected_context(
                        had_draft,
                        &queued_msg.context_text,
                    ));
                    context.add_message(injected);
                    if let Err(e) = message_service
                        .create_message(session_id, "user".to_string(), queued_msg.display_text)
                        .await
                    {
                        tracing::error!("Failed to persist queued user message: {e}");
                    }
                    assistant_db_msg = message_service
                        .create_message(session_id, "assistant".to_string(), String::new())
                        .await
                        .map_err(AgentError::db)?;
                    *cli_persist_msg_id.lock().unwrap_or_else(|e| e.into_inner()) =
                        assistant_db_msg.id;
                    continue;
                }

                let uncalled_commands =
                    super::phantom::claims_uncalled_commands(&iteration_text, &turn_tool_input);
                let unbacked_facts = {
                    let asserted = super::phantom::asserted_facts(&iteration_text);
                    if asserted.is_empty() {
                        Vec::new()
                    } else {
                        let evidence = Self::conversation_evidence(&context, &turn_tool_output);
                        super::phantom::unbacked_facts(&asserted, &evidence)
                    }
                };
                let phantom_eligible = !is_cli_provider
                    && (tool_calls_completed_this_turn == 0
                        || super::phantom::all_calls_were_null_effect(&turn_tool_input)
                        || super::phantom::claims_unsent_file(
                            &iteration_text,
                            &turn_tool_input,
                        )
                        || super::phantom::has_forward_intent_post_success(&iteration_text)
                        || super::phantom::claims_unbacked_evidence(
                            &iteration_text,
                            &turn_tool_output,
                        )
                        || !uncalled_commands.is_empty()
                        || !unbacked_facts.is_empty());
                if let Some(retries) = phantom_pending
                    && tool_calls_completed_this_turn > 0
                {
                    phantom_pending = None;
                    let sid = session_id.to_string();
                    crate::db::repository::AnalyticsEventRepository::emit_resolve_phantom(
                        &sid,
                        retries as i64,
                        tool_calls_completed_this_turn as i64,
                    );
                }
                if !phantom_eligible && tool_calls_completed_this_turn > 0 {
                    if option_surface_halt_seen {
                        tracing::info!(
                            target: "phantom",
                            tools_completed = tool_calls_completed_this_turn,
                            text_len = iteration_text.len(),
                            trailer_preview = %iteration_text.chars().take(160).collect::<String>(),
                            "phantom ack classification exempted: text-only iteration follows an \
                             option-surface halt — kept as trailing trailer entry (#31)"
                        );
                    } else {
                        tracing::info!(
                            target: "phantom",
                            tools_completed = tool_calls_completed_this_turn,
                            text_len = iteration_text.len(),
                            "phantom detection skipped: turn already produced successful tool calls \
                             and the text-only iteration is a pure completion acknowledgement \
                             (no forward-looking intent phrase)"
                        );
                    }
                }
                let stuck_loop_now =
                    phantom_eligible && super::phantom::is_stuck_in_intent_loop(&iteration_text);
                if stuck_loop_now {
                    let reps = super::phantom::max_repeated_intent_line(&iteration_text);
                    tracing::warn!(
                        "Phantom intent-loop detected (same intent line repeated {}x) — escalating \
                         self-heal (nudge + fast-escalate to sticky fallback if budget half-burned).",
                        reps
                    );
                    self.record_provider_feedback(
                        session_id,
                        "phantom_intent_loop",
                        "self_heal",
                        Some(&format!(
                            "{} line-start repetitions in a single iteration",
                            reps
                        )),
                    );
                }

                let should_force_fallback = phantom_eligible
                    && phantom_swaps_done < MAX_PHANTOM_SWAPS
                    && super::phantom::has_phantom_tool_intent_no_tools(&iteration_text)
                    && (phantom_retries_used >= MAX_PHANTOM_RETRIES
                        || (stuck_loop_now && phantom_retries_used >= MAX_PHANTOM_RETRIES / 2));
                if should_force_fallback {
                    let fb_provider = self.provider_for_session(session_id);
                    if fb_provider.force_next_fallback(
                        "phantom_intent_loop_or_exhausted",
                        &self.provider_model_for_session(session_id),
                    ) {
                        phantom_swaps_done += 1;
                        phantom_retries_used = 0;
                        phantom_rolls = 0;
                        tool_repeat.reset();
                        let new_name = fb_provider
                            .active_subprovider_name()
                            .unwrap_or_else(|| fb_provider.name().to_string());
                        let new_model = fb_provider
                            .active_subprovider_model()
                            .unwrap_or_else(|| fb_provider.default_model().to_string());
                        tracing::warn!(
                            "Self-heal escalation: swapping from '{}' to '{}/{}' (stuck={}, retries={}).",
                            self.provider_name_for_session(session_id),
                            new_name,
                            new_model,
                            stuck_loop_now,
                            phantom_retries_used
                        );
                        self.record_provider_feedback(
                            session_id,
                            "phantom_sticky_swap",
                            "self_heal",
                            Some(&format!("→ {}/{}", new_name, new_model)),
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Self-heal switching to {}/{} (current provider can't reach \
                                         its tool channel)",
                                        new_name, new_model
                                    ),
                                },
                            );
                        }
                        self.persist_sticky_pair(session_id, new_name.clone(), new_model.clone());
                        model_name = new_model;
                        context.add_message(Message::user(
                            "[System: A different provider is now handling this turn. Invoke the \
                             correct tool through the structured tool-call API now. Do not \
                             narrate.]"
                                .to_string(),
                        ));
                        continue;
                    }
                }
                let fired_branches: Vec<&str> = {
                    let candidates = [
                        (
                            "intent_no_tools",
                            super::phantom::has_phantom_tool_intent_no_tools(&iteration_text),
                        ),
                        (
                            "intent_full_text",
                            super::phantom::has_phantom_tool_intent(&iteration_text),
                        ),
                        (
                            "tool_name_narrated",
                            tool_calls_completed_this_turn == 0
                                && super::phantom::mentions_registered_tool(
                                    &iteration_text,
                                    &phantom_tool_names,
                                ),
                        ),
                        (
                            "shell_fence_narrated",
                            tool_calls_completed_this_turn == 0
                                && super::fenced_command::narrates_unrun_shell_block(
                                    &iteration_text,
                                ),
                        ),
                        (
                            "unbacked_side_effects",
                            tool_calls_completed_this_turn == 0
                                && super::phantom::claims_unbacked_side_effects(&iteration_text),
                        ),
                        (
                            "bare_completion_delivery",
                            tool_calls_completed_this_turn == 0
                                && super::phantom::is_bare_completion_only(&iteration_text)
                                && super::phantom::is_delivery_intent(
                                    display_text_override.as_deref().unwrap_or(&user_message),
                                ),
                        ),
                        (
                            "media_claim_no_marker",
                            tool_calls_completed_this_turn == 0
                                && super::phantom::claims_unbacked_media_result(&iteration_text),
                        ),
                        ("uncalled_commands", !uncalled_commands.is_empty()),
                        (
                            "unbacked_evidence",
                            super::phantom::claims_unbacked_evidence(
                                &iteration_text,
                                &turn_tool_output,
                            ),
                        ),
                        ("unbacked_facts", !unbacked_facts.is_empty()),
                    ];
                    candidates
                        .into_iter()
                        .filter(|(_, fired)| *fired)
                        .map(|(branch, _)| branch)
                        .collect()
                };
                let structured_report = super::phantom::is_structured_report(&iteration_text);
                let kill = phantom_retries_used < MAX_PHANTOM_RETRIES
                    && phantom_detections_total < MAX_PHANTOM_DETECTIONS_TOTAL
                    && phantom_eligible
                    && !fired_branches.is_empty();
                if kill
                    && option_surface_halt_seen
                    && super::phantom::option_halt_exempts(&fired_branches)
                {
                    tracing::warn!(
                        branches = ?fired_branches,
                        text_len = iteration_text.len(),
                        "phantom suppressed: sign-off after an option-surface halt delivered \
                         despite fired detectors (#31)",
                    );
                } else if kill
                    && super::phantom::structured_report_exempts(structured_report, &fired_branches)
                {
                    tracing::warn!(
                        branches = ?fired_branches,
                        text_len = iteration_text.len(),
                        "phantom suppressed: structured completion report delivered despite fired detectors",
                    );
                } else if kill {
                    phantom_detections_total += 1;
                    phantom_retries_used += 1;
                    tracing::warn!(
                        "Phantom tool call detected (local={}, branches={:?}) — model described \
                         actions without executing tools. Injecting retry prompt.",
                        is_local_provider,
                        fired_branches
                    );
                    {
                        let prov = self.provider_name_for_session(session_id);
                        let mdl = Some(self.provider_model_for_session(session_id));
                        let sid = session_id.to_string();
                        crate::db::repository::AnalyticsEventRepository::emit_phantom(
                            &sid,
                            Some(&prov),
                            mdl.as_deref(),
                        );
                    }
                    phantom_pending = Some(phantom_retries_used);
                    self.record_provider_feedback(
                        session_id,
                        "phantom_tool_call",
                        "self_heal",
                        Some(&iteration_text.chars().take(300).collect::<String>()),
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::StripStreamedContent {
                                bytes: usize::MAX,
                                reason: format!(
                                    "phantom self-heal narration discarded ({} bytes)",
                                    iteration_text.len()
                                ),
                            },
                        );
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: PHANTOM_RETRY_ENFORCEMENT_ALERT.into(),
                            },
                        );
                    }
                    let nudge = if !uncalled_commands.is_empty() {
                        super::nudge::uncalled_commands_nudge(&uncalled_commands)
                    } else if !unbacked_facts.is_empty() {
                        super::nudge::unbacked_facts_nudge(&unbacked_facts)
                    } else {
                        super::nudge::no_tool_calls_nudge(is_local_provider)
                    };
                    context.add_message(Message::user(nudge));
                    continue;
                }

                if phantom_eligible
                    && (phantom_retries_used >= MAX_PHANTOM_RETRIES
                        || phantom_detections_total >= MAX_PHANTOM_DETECTIONS_TOTAL)
                    && super::phantom::has_phantom_tool_intent_no_tools(&iteration_text)
                {
                    if phantom_rolls < MAX_PHANTOM_ROLLS
                        && phantom_detections_total < MAX_PHANTOM_DETECTIONS_TOTAL
                    {
                        phantom_rolls += 1;
                        tracing::warn!(
                            "Phantom retry cap rolling ({}/{} rolls, swaps_done={}) — \
                             resetting counter and re-nudging the active provider.",
                            phantom_rolls,
                            MAX_PHANTOM_ROLLS,
                            phantom_swaps_done
                        );
                        self.record_provider_feedback(
                            session_id,
                            "phantom_retry_rolling",
                            "self_heal",
                            Some(&iteration_text.chars().take(300).collect::<String>()),
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::StripStreamedContent {
                                    bytes: usize::MAX,
                                    reason: "phantom self-heal roll — narration discarded"
                                        .to_string(),
                                },
                            );
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: SELF_HEAL_BUDGET_ROLLED_ALERT.to_string(),
                                },
                            );
                        }
                        phantom_retries_used = 0;
                        context.add_message(Message::user(
                            "[System: You have repeatedly described actions without invoking any \
                             tool. STOP narrating. Pick the correct tool and call it now through the \
                             structured tool-call API. No JSON, no markdown code blocks, only a real \
                             tool_use block. If the task is already completed and you've reported the \
                             results, respond with a short confirmation (e.g., 'Done.', 'Fixed.', \
                             'Committed.') and stop — do not run additional tool calls to verify work \
                             you already did.]"
                                .to_string(),
                        ));
                        continue;
                    }
                    tracing::warn!(
                        "Phantom self-heal exhausted after {} rolls — ending turn with the \
                         narration as the answer.",
                        phantom_rolls
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: SELF_HEAL_EXHAUSTED_ALERT.to_string(),
                            },
                        );
                    }
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::StripStreamedContent {
                                bytes: usize::MAX,
                                reason: "unexecuted narration discarded".to_string(),
                            },
                        );
                    }
                    let give_up_text =
                        if super::phantom::claims_unbacked_media_result(&iteration_text) {
                            "I did not actually generate or edit an image — no image tool ran this \
                         turn, so there is nothing to show. If you want an image, ask me to \
                         generate one and I will call the image tool."
                                .to_string()
                        } else {
                            "I could not complete this. I described the steps but never invoked a \
                         tool, and retrying against every provider available did not change \
                         that, so nothing was actually done. Nothing here was carried out — \
                         please ask again, and narrow the request if it was a broad one."
                                .to_string()
                        };
                    if !give_up_text.is_empty()
                        && !is_duplicate_iteration_text(&accumulated_text, &give_up_text)
                    {
                        if !accumulated_text.is_empty() {
                            accumulated_text.push_str("\n\n");
                        }
                        accumulated_text.push_str(&give_up_text);
                        if let Err(e) = message_service
                            .append_content(assistant_db_msg.id, &give_up_text)
                            .await
                        {
                            tracing::warn!("failed to persist give-up message: {e}");
                        }
                    }
                    break;
                }

                if !rotation_retry_used && rotated_this_iteration.is_some() && iteration > 1 {
                    rotation_retry_used = true;
                    tracing::warn!(
                        "Rotation yielded 0 tool calls after {} iterations — injecting continuation prompt",
                        iteration
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: ACCOUNT_ROTATION_ALERT.into(),
                            },
                        );
                    }
                    context.add_message(Message::assistant(iteration_text));
                    context.add_message(Message::user(
                        "[System: Provider account rotation just occurred mid-task. You were \
                         actively executing tools in previous iterations but your last response \
                         contained zero tool calls. This is a continuation — review the conversation \
                         above and resume executing tools from where you left off. Do NOT summarize \
                         or re-explain. Execute the next tool call immediately.]"
                            .to_string(),
                    ));
                    continue;
                }

                if super::helpers::should_nudge_empty_answer(
                    iteration,
                    is_cli_provider,
                    &iteration_text,
                ) {
                    if empty_reasoning_retries < EMPTY_REASONING_MAX_NUDGES {
                        empty_reasoning_retries += 1;
                        let attempt = empty_reasoning_retries;
                        tracing::warn!(
                            "Model ended turn with reasoning but no visible response \
                             (reasoning_len={}, iteration={}, nudge {}/{}) — nudging \
                             for the actual answer.",
                            reasoning_text.as_deref().map(|r| r.len()).unwrap_or(0),
                            iteration,
                            attempt,
                            EMPTY_REASONING_MAX_NUDGES,
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Model reasoned without answering — nudge {}/{}",
                                        attempt, EMPTY_REASONING_MAX_NUDGES,
                                    ),
                                },
                            );
                        }
                        let no_tools_yet = tool_calls_completed_this_turn == 0;
                        let nudge = super::helpers::empty_reasoning_nudge(no_tools_yet, attempt);
                        if pre_nudge_len.is_none() {
                            pre_nudge_len = Some(context.messages.len());
                        }
                        if let Some(stub) =
                            super::helpers::assistant_reasoning_stub(reasoning_text.as_deref())
                        {
                            context.add_message(stub);
                        }
                        context.add_message(Message::user(nudge.to_string()));
                        continue;
                    }

                    tracing::warn!(
                        "Empty-reasoning nudge budget exhausted ({}/{}) — walking \
                         fallback chain",
                        empty_reasoning_retries,
                        EMPTY_REASONING_MAX_NUDGES,
                    );
                    let active_name = self.provider_name_for_session(session_id);
                    let chain = self.fallback_chain_snapshot();
                    let candidates: Vec<_> =
                        chain.iter().filter(|p| p.name() != active_name).collect();

                    if candidates.is_empty() {
                        if let Some(ref cb) = progress_callback {
                            let message = format!(
                                "Model '{}/{}' refused to answer after {} nudges \
                                 and no fallback provider is configured. Use \
                                 /models to switch.",
                                active_name, model_name, EMPTY_REASONING_MAX_NUDGES,
                            );
                            cb(session_id, ProgressEvent::SelfHealingAlert { message });
                        }
                    } else {
                        let mut fb_succeeded = None;
                        'candidates: for fallback in &candidates {
                            let fb_name = fallback.name().to_string();
                            let fb_model = fallback.default_model().to_string();
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Trying fallback '{}/{}' for empty-reasoning \
                                             recovery...",
                                            fb_name, fb_model,
                                        ),
                                    },
                                );
                            }

                            let mut fb_messages =
                                super::helpers::fallback_messages(pre_nudge_len, &context.messages);
                            let mut fb_attempt: u32 = 0;
                            loop {
                                fb_attempt += 1;
                                let mut fb_req =
                                    LLMRequest::new(fb_model.clone(), fb_messages.clone())
                                        .with_max_tokens(
                                            self.request_max_tokens_for_session(session_id),
                                        );
                                fb_req.working_directory = Some(
                                    self.get_working_directory_for_session(session_id)
                                        .to_string_lossy()
                                        .to_string(),
                                );
                                fb_req.session_id = Some(session_id);
                                if let Some(system) = &context.system_brain {
                                    fb_req = fb_req.with_system(system.clone());
                                }
                                if self.tool_registry.count() > 0 {
                                    fb_req = fb_req
                                        .with_tools(self.tool_schemas_for_session(session_id));
                                }

                                let original_provider = self.provider_for_session(session_id);
                                self.swap_provider_for_session(
                                    session_id,
                                    (*fallback).clone(),
                                    (*fallback)
                                        .active_subprovider_model()
                                        .unwrap_or_else(|| (*fallback).default_model().to_string()),
                                );
                                let mut restore_guard = FallbackProviderGuard {
                                    service: self,
                                    session_id,
                                    original: Some(original_provider),
                                };
                                let fb_result = self
                                    .stream_complete(
                                        session_id,
                                        fb_req,
                                        cancel_token.as_ref(),
                                        progress_callback.as_ref(),
                                        None,
                                        None,
                                        false,
                                    )
                                    .await;
                                match fb_result {
                                    Ok((fb_resp, _fb_reasoning)) => {
                                        let has_visible_text = fb_resp.content.iter().any(|b| {
                                            matches!(
                                                b,
                                                crate::provider::ContentBlock::Text {
                                                    text,
                                                } if !text.trim().is_empty()
                                            )
                                        });
                                        if has_visible_text {
                                            restore_guard.original = None;
                                            drop(restore_guard);
                                            if let Some(ref cb) = progress_callback {
                                                let from_name =
                                                    self.provider_name_for_session(session_id);
                                                cb(
                                                    session_id,
                                                    ProgressEvent::SelfHealingAlert {
                                                        message: format!(
                                                            "Empty-reasoning recovery → switched \
                                                         to {}/{}",
                                                            fb_name, fb_model,
                                                        ),
                                                    },
                                                );
                                                cb(
                                                    session_id,
                                                    ProgressEvent::ProviderSwitched {
                                                        from_name,
                                                        from_model: self
                                                            .provider_model_for_session(session_id),
                                                        to_name: fb_name.clone(),
                                                        to_model: fb_model.clone(),
                                                        reason: "empty_reasoning".to_string(),
                                                    },
                                                );
                                            }
                                            self.persist_sticky_pair(
                                                session_id,
                                                fb_name.clone(),
                                                fb_model.clone(),
                                            );
                                            fb_succeeded = Some(fb_resp);
                                            break 'candidates;
                                        } else {
                                            drop(restore_guard);
                                            if fb_attempt < EMPTY_REASONING_MAX_NUDGES {
                                                tracing::warn!(
                                                    "Empty-reasoning fallback '{}' returned empty \
                                                 (attempt {}/{}) — nudging",
                                                    fb_name,
                                                    fb_attempt,
                                                    EMPTY_REASONING_MAX_NUDGES,
                                                );
                                                if let Some(ref cb) = progress_callback {
                                                    cb(
                                                        session_id,
                                                        ProgressEvent::SelfHealingAlert {
                                                            message: format!(
                                                                "Trying fallback '{}/{}' for \
                                                             empty-reasoning recovery... \
                                                             (attempt {}/{})",
                                                                fb_name,
                                                                fb_model,
                                                                fb_attempt + 1,
                                                                EMPTY_REASONING_MAX_NUDGES,
                                                            ),
                                                        },
                                                    );
                                                }
                                                fb_messages.push(Message::user(
                                                    super::helpers::empty_reasoning_nudge(
                                                        false, fb_attempt,
                                                    )
                                                    .to_string(),
                                                ));
                                                continue;
                                            }
                                            tracing::warn!(
                                                "Empty-reasoning fallback '{}' still empty after \
                                             {} attempts — trying next",
                                                fb_name,
                                                fb_attempt,
                                            );
                                            break;
                                        }
                                    }
                                    Err(fb_err) => {
                                        drop(restore_guard);
                                        tracing::warn!(
                                            "Empty-reasoning fallback '{}' failed: {} — \
                                         trying next",
                                            fb_name,
                                            fb_err,
                                        );
                                        break;
                                    }
                                }
                            }
                        }

                        if let Some(fb_resp) = fb_succeeded {
                            response = fb_resp;
                            iteration_text = response
                                .content
                                .iter()
                                .filter_map(|b| match b {
                                    crate::provider::ContentBlock::Text { text } => {
                                        Some(text.as_str())
                                    }
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("");
                        } else if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "All {} fallback providers also returned empty \
                                         reasoning. Use /models to pick a different model.",
                                        candidates.len(),
                                    ),
                                },
                            );
                        }
                    }
                }

                if response.tool_text_leak && self.tool_registry.count() > 0 {
                    if !tool_text_leak_retry_used {
                        tool_text_leak_retry_used = true;
                        tracing::warn!(
                            "Tool-call JSON leaked as text — one corrective retry with \
                             structured-calls nudge (iteration {})",
                            iteration,
                        );
                        self.record_provider_feedback(
                            session_id,
                            "tool_text_leak_retry",
                            "provider-integrity",
                            Some("model returned tool requests as text; corrective retry"),
                        );
                        context.add_message(Message::user(
                            "[System: Your previous response contained tool-call JSON as plain \
                             text instead of executable calls. You have access to tools — invoke \
                             them ONLY through the structured function-call API, never as text \
                             or JSON in your reply. Re-issue your response using real tool_use \
                             calls; if no tool is needed, answer in plain prose without any \
                             JSON.]"
                                .to_string(),
                        ));
                        continue;
                    }
                    let msg = "Model returned tool requests as text and recovery failed \
                               after one retry — try a model with native function calling \
                               (e.g. Claude, GPT-4, Gemini)."
                        .to_string();
                    tracing::warn!("Tool-text leak retry exhausted — failing clean: {}", msg);
                    self.record_provider_feedback(
                        session_id,
                        "tool_text_leak_fail",
                        "provider-integrity",
                        Some("leak persisted after corrective retry; failing clean"),
                    );
                    return Err(AgentError::Provider(
                        crate::provider::ProviderError::StreamError(msg),
                    ));
                }

                if truncation_continue_attempts < super::truncation::MAX_CONTINUATION_ATTEMPTS
                    && iteration > 0
                    && !is_cli_provider
                    && matches!(
                        response.stop_reason,
                        Some(crate::provider::StopReason::EndTurn)
                    )
                    && super::truncation::try_emit_truncation_continue(
                        &iteration_text,
                        reasoning_text.as_ref(),
                        &response.usage,
                        &mut context,
                        session_id,
                        truncation_continue_attempts + 1,
                        &progress_callback,
                    )
                {
                    truncation_partial = Some(iteration_text.clone());
                    truncation_continue_attempts += 1;
                    current_iter_is_truncation_continue = true;
                    self.record_provider_feedback(
                        session_id,
                        "truncation_retry",
                        "stream-integrity",
                        Some(&format!(
                            "mid-sentence cut (tail {:?}); corrective continuation attempted (#36)",
                            iteration_text
                                .chars()
                                .rev()
                                .take(60)
                                .collect::<String>()
                                .chars()
                                .rev()
                                .collect::<String>()
                        )),
                    );
                    continue;
                }

                if iter_is_truncation_continue
                    && truncation_continue_attempts < super::truncation::MAX_CONTINUATION_ATTEMPTS
                    && let Some(partial) = truncation_partial.as_deref()
                    && matches!(
                        super::truncation::join_continuation(partial, &iteration_text),
                        super::truncation::Continuation::Echoed(_)
                    )
                {
                    truncation_continue_attempts += 1;
                    let attempt = truncation_continue_attempts;
                    tracing::warn!(
                        "[TRUNCATION] verdict=retry-again attempt={}/{}: {} char continuation \
                         added nothing to the {} char partial (echoed tail / closed markup \
                         only) — retrying with anchored prompt",
                        attempt,
                        super::truncation::MAX_CONTINUATION_ATTEMPTS,
                        iteration_text.trim().chars().count(),
                        partial.trim_end().chars().count(),
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: CONTINUATION_EMPTY_ALERT.into(),
                            },
                        );
                    }
                    context.add_message(Message::assistant(iteration_text.clone()));
                    context.add_message(Message::user(super::truncation::continuation_nudge(
                        partial,
                        Some(&iteration_text),
                    )));
                    current_iter_is_truncation_continue = true;
                    continue;
                }

                #[cfg(feature = "telegram")]
                if mermaid_regen_retries < MERMAID_REGEN_MAX_NUDGES
                    && !is_cli_provider
                    && progress_callback.is_some()
                    && crate::channels::telegram::rich::mermaid::should_render_mermaid(
                        &iteration_text,
                    )
                {
                    let parse_errors =
                        crate::channels::telegram::rich::mermaid::preflight_parse_errors(
                            &iteration_text,
                        )
                        .await;
                    if !parse_errors.is_empty() {
                        mermaid_regen_retries += 1;
                        let attempt = mermaid_regen_retries;
                        tracing::warn!(
                            fences_broken = parse_errors.len(),
                            attempt,
                            budget = MERMAID_REGEN_MAX_NUDGES,
                            "mermaid preflight parse errors; nudging regen"
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Mermaid render failed — regen \
                                         {attempt}/{MERMAID_REGEN_MAX_NUDGES}"
                                    ),
                                },
                            );
                        }
                        let nudge = crate::agent::service::nudge::mermaid_regen_nudge(
                            &parse_errors,
                            attempt,
                            MERMAID_REGEN_MAX_NUDGES,
                        );
                        context.add_message(Message::assistant(iteration_text));
                        context.add_message(Message::user(nudge));
                        continue;
                    }
                }

                if iteration > 0 {
                    if !reaction_only_nudge_used
                        && tool_calls_completed_this_turn > 0
                        && !iteration_text.trim().is_empty()
                        && {
                            let (rest, emoji) = crate::utils::extract_react_marker(&iteration_text);
                            emoji.is_some() && rest.trim().is_empty()
                        }
                    {
                        reaction_only_nudge_used = true;
                        tracing::warn!(
                            target: "reaction_only_close",
                            tools_completed = tool_calls_completed_this_turn,
                            iteration,
                            "work turn closed with a bare react directive — nudging once \
                             for the completion summary (#439)"
                        );
                        self.record_provider_feedback(
                            session_id,
                            "reaction_only_close",
                            "self_heal",
                            Some(&format!(
                                "iteration={iteration}, tools_completed={tool_calls_completed_this_turn}"
                            )),
                        );
                        context.add_message(Message::user(
                            "[System: You executed tool calls this turn but your final reply \
                             was ONLY a reaction directive. A reaction never replaces the \
                             completion for work you performed. Keep the reaction, and now \
                             write the short completion message reporting what you did \
                             (what ran, what changed, results). Do NOT run more tool calls.]"
                                .to_string(),
                        ));
                        continue;
                    }

                    let user_text_for_intent =
                        display_text_override.as_deref().unwrap_or(&user_message);
                    if !analysis_nudge_used
                        && iteration_text.trim().is_empty()
                        && tool_calls_completed_this_turn > 0
                        && super::phantom::is_analysis_intent(user_text_for_intent)
                    {
                        analysis_nudge_used = true;
                        tracing::warn!(
                            target: "analysis_empty_close",
                            tools_completed = tool_calls_completed_this_turn,
                            iteration,
                            "model ended turn with zero text after analysis-intent request — \
                             nudging once to produce the answer the user asked for"
                        );
                        self.record_provider_feedback(
                            session_id,
                            "analysis_empty_close",
                            "self_heal",
                            Some(&format!(
                                "iteration={iteration}, tools_completed={tool_calls_completed_this_turn}"
                            )),
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: EMPTY_ANSWER_ANALYSIS_ALERT.to_string(),
                                },
                            );
                        }
                        context.add_message(Message::user(
                            "[System: You fetched data via tool calls but ended the turn with NO \
                             text response. The user's request was an analysis task (audit / \
                             review / explain / compare / summarise) where the tool result is \
                             INPUT to your answer, not the answer itself. Write the actual \
                             analysis now — cite specific fields, line numbers, or values from \
                             what you fetched. Do NOT run more tool calls; you already have the \
                             data. Do NOT reply with 'Done.' or 'Got it.' — those are for \
                             side-effect tasks, this is data interpretation. End once the \
                             analysis is written.]"
                                .to_string(),
                        ));
                        continue;
                    }

                    tracing::info!("Agent completed after {} tool iterations", iteration);
                    if !is_cli_provider
                        && !iteration_text.is_empty()
                        && let Some(ref cb) = progress_callback
                    {
                        cb(
                            session_id,
                            ProgressEvent::IntermediateText {
                                text: iteration_text,
                                reasoning: reasoning_text,
                            },
                        );
                    }
                } else {
                    tracing::info!("Agent responded with text only (no tool calls)");
                }

                final_response = Some(response);

                {
                    use crate::goal::GoalManager;
                    let goal_mgr = GoalManager::new(self.context.clone());
                    match goal_mgr
                        .evaluate_after_turn(
                            self.provider_for_session(session_id).as_ref(),
                            &model_name,
                            session_id,
                            &accumulated_text,
                        )
                        .await
                    {
                        crate::goal::GoalDecision::Continue {
                            continuation_prompt,
                            ..
                        } => {
                            tracing::info!("Goal not yet satisfied, injecting continuation prompt");
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: "Goal continues, re-entering tool loop"
                                            .to_string(),
                                    },
                                );
                            }
                            context.add_message(Message::user(continuation_prompt));
                            final_response = None;
                            continue;
                        }
                        crate::goal::GoalDecision::Done { ref reason } => {
                            tracing::info!("Goal satisfied: {}", reason);
                        }
                        crate::goal::GoalDecision::Paused { ref reason } => {
                            tracing::warn!("Goal paused: {}", reason);
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!("⚠️ {reason}"),
                                    },
                                );
                            }
                        }
                    }
                }
                break;
            }

            let mixed_fact_verdict =
                if is_cli_provider || tool_uses.is_empty() || iteration_text.trim().is_empty() {
                    None
                } else {
                    let mut executed = turn_tool_input.clone();
                    executed.extend(tool_uses.iter().map(|(_, _, input)| input.to_string()));
                    let mut history = Vec::new();
                    if !super::phantom::asserted_history_denials(&iteration_text).is_empty() {
                        if session_tool_input.is_none() {
                            session_tool_input =
                                Some(Self::session_recorded_tool_inputs(session_id).await);
                        }
                        if let Some(ref recorded) = session_tool_input {
                            history.extend(recorded.iter().cloned());
                        }
                    }
                    let evidence = Self::conversation_evidence(&context, &turn_tool_output);
                    super::phantom::mixed_iteration_facts_with_history(
                        &iteration_text,
                        &executed,
                        &turn_tool_output,
                        &evidence,
                        &history,
                    )
                };

            let has_reasoning_to_persist = reasoning_text
                .as_deref()
                .map(|r| !r.trim().is_empty())
                .unwrap_or(false);
            if (!iteration_text.is_empty() || has_reasoning_to_persist)
                && let Some(ref cb) = progress_callback
            {
                let reasoning_inline =
                    crate::provider::kimi_reasoning::streams_reasoning_inline(
                        self.provider_for_session(session_id).base_url(),
                    );
                let event = if reasoning_inline && !iteration_text.is_empty() {
                    let combined = match reasoning_text.as_deref() {
                        Some(r) if !r.trim().is_empty() => {
                            format!("{r}\n{iteration_text}")
                        }
                        _ => iteration_text.clone(),
                    };
                    ProgressEvent::IntermediateText {
                        text: String::new(),
                        reasoning: Some(combined),
                    }
                } else {
                    ProgressEvent::IntermediateText {
                        text: iteration_text.clone(),
                        reasoning: reasoning_text.clone(),
                    }
                };
                cb(session_id, event);
            }

            let current_call_signature = tool_uses
                .iter()
                .map(|(_, name, input)| {
                    let input_str = serde_json::to_string(input).unwrap_or_default();
                    let hash: u64 = input_str
                        .bytes()
                        .fold(0u64, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u64));
                    format!("{}:{:x}", name, hash)
                })
                .collect::<Vec<_>>()
                .join(",");

            recent_tool_calls.push(current_call_signature.clone());

            if recent_tool_calls.len() > 50 {
                recent_tool_calls.remove(0);
            }

            let is_modification_tool = current_call_signature.starts_with("write:")
                || current_call_signature.starts_with("edit:")
                || current_call_signature.starts_with("bash:");

            const MOD_CONSECUTIVE_BREAK: usize = 4;
            if is_modification_tool && recent_tool_calls.len() >= MOD_CONSECUTIVE_BREAK {
                let last_n = &recent_tool_calls[recent_tool_calls.len() - MOD_CONSECUTIVE_BREAK..];
                if last_n.iter().all(|call| call == &current_call_signature) {
                    let pending = super::loop_break::describe_pending_calls(&tool_uses);
                    tracing::warn!(
                        "⚠️ Modification tool loop: '{}' repeated {} times with identical \
                         arguments, dropping the pending call and rotating the chain: {}",
                        current_call_signature,
                        MOD_CONSECUTIVE_BREAK,
                        pending,
                    );
                    return Err(super::loop_break::loop_break_error(
                        "modification-tool loop",
                        current_call_signature.split(':').next().unwrap_or("tool"),
                        MOD_CONSECUTIVE_BREAK,
                        MOD_CONSECUTIVE_BREAK,
                        &pending,
                    ));
                }
            }

            {
                const NEAR_WINDOW: usize = 8;
                const NEAR_NUDGE_AT: usize = 3;
                const NEAR_BREAK_AT: usize = 4;
                let normalized_call = tool_uses
                    .iter()
                    .map(|(_, name, input)| {
                        crate::agent::service::helpers::normalized_call_signature(
                            name.as_str(),
                            input,
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                if !normalized_call.is_empty() {
                    recent_normalized_calls.push(normalized_call.clone());
                    if recent_normalized_calls.len() > 50 {
                        recent_normalized_calls.remove(0);
                    }
                    let near_in_window = {
                        let start = recent_normalized_calls.len().saturating_sub(NEAR_WINDOW);
                        recent_normalized_calls[start..]
                            .iter()
                            .filter(|c| *c == &normalized_call)
                            .count()
                    };
                    match repeat_loop_action(
                        &recent_normalized_calls,
                        &normalized_call,
                        NEAR_WINDOW,
                        NEAR_NUDGE_AT,
                        NEAR_BREAK_AT,
                        near_match_nudged,
                    ) {
                        RepeatLoopAction::Break => {
                            let pending = super::loop_break::describe_pending_calls(&tool_uses);
                            tracing::warn!(
                                "⚠️ Near-identical tool-call loop persisted after nudge: '{}' \
                                 recurred {}x in last {} iterations, dropping the pending call \
                                 and rotating the chain: {}",
                                normalized_call,
                                near_in_window,
                                NEAR_WINDOW,
                                pending,
                            );
                            return Err(super::loop_break::loop_break_error(
                                "near-identical tool-call loop",
                                normalized_call.split(':').next().unwrap_or("tool"),
                                near_in_window,
                                NEAR_WINDOW,
                                &pending,
                            ));
                        }
                        RepeatLoopAction::Nudge => {
                            tracing::warn!(
                                "Near-identical tool-call loop: '{}' recurred {}x in last {} \
                                 iterations, nudging agent.",
                                normalized_call,
                                near_in_window,
                                NEAR_WINDOW,
                            );
                            if let Some(ref cb) = progress_callback {
                                cb(
                                    session_id,
                                    ProgressEvent::SelfHealingAlert {
                                        message: format!(
                                            "Stuck re-issuing near-identical tool calls ({}x), \
                                             nudging the agent to stop repeating and act",
                                            near_in_window,
                                        ),
                                    },
                                );
                            }
                            context.add_message(Message::user(format!(
                                "[System: You have issued nearly identical tool calls {} times \
                                 in the last {} steps. They differ only in numbers, counters, \
                                 or whitespace, so they return the same kind of result. \
                                 Repeating near-duplicate calls will not move you forward. {}]",
                                near_in_window,
                                NEAR_WINDOW,
                                crate::agent::service::nudge::variation_directive(),
                            )));
                            near_match_nudged = true;
                            continue;
                        }
                        RepeatLoopAction::Continue => {}
                    }
                }
            }

            if !is_modification_tool {
                const REPEAT_WINDOW: usize = 8;
                const REPEAT_NUDGE_AT: usize = 3;
                const REPEAT_BREAK_AT: usize = 4;
                let tool_label = current_call_signature
                    .split(':')
                    .next()
                    .unwrap_or("tool")
                    .to_string();
                let repeat_in_window = {
                    let start = recent_tool_calls.len().saturating_sub(REPEAT_WINDOW);
                    recent_tool_calls[start..]
                        .iter()
                        .filter(|c| *c == &current_call_signature)
                        .count()
                };

                match repeat_loop_action(
                    &recent_tool_calls,
                    &current_call_signature,
                    REPEAT_WINDOW,
                    REPEAT_NUDGE_AT,
                    REPEAT_BREAK_AT,
                    identical_call_loop_nudged,
                ) {
                    RepeatLoopAction::Break => {
                        let pending = super::loop_break::describe_pending_calls(&tool_uses);
                        tracing::warn!(
                            "⚠️ Identical-call loop persisted after nudge: '{}' x{} in last {} \
                             iterations, dropping the pending call and rotating the chain: {}",
                            current_call_signature,
                            repeat_in_window,
                            REPEAT_WINDOW,
                            pending,
                        );
                        return Err(super::loop_break::loop_break_error(
                            "identical-call loop",
                            &tool_label,
                            repeat_in_window,
                            REPEAT_WINDOW,
                            &pending,
                        ));
                    }
                    RepeatLoopAction::Nudge => {
                        tracing::warn!(
                            "Identical-call loop: '{}' x{} in last {} iterations — nudging agent.",
                            current_call_signature,
                            repeat_in_window,
                            REPEAT_WINDOW,
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: format!(
                                        "Stuck repeating `{}` ({}x) — nudging the agent to use \
                                         the results it already has",
                                        tool_label, repeat_in_window,
                                    ),
                                },
                            );
                        }
                        context.add_message(Message::user(format!(
                            "[System: You have called `{}` with identical arguments {} times in \
                             the last {} steps and it keeps returning the same result. Repeating \
                             the same call will not produce anything new. Use the results you \
                             already have to answer the user, or take a DIFFERENT action. Do not \
                             issue this identical call again.]",
                            tool_label, repeat_in_window, REPEAT_WINDOW,
                        )));
                        identical_call_loop_nudged = true;
                        continue;
                    }
                    RepeatLoopAction::Continue => {}
                }
            }

            if !browser_screenshot_loop_nudged && recent_tool_calls.len() >= 8 {
                let last8 = &recent_tool_calls[recent_tool_calls.len() - 8..];
                let screenshot_count = last8
                    .iter()
                    .filter(|sig| sig.starts_with("browser_screenshot:"))
                    .count();
                let progress_count = last8
                    .iter()
                    .filter(|sig| {
                        sig.starts_with("browser_click:")
                            || sig.starts_with("browser_type:")
                            || sig.starts_with("browser_eval:")
                    })
                    .count();
                if screenshot_count >= 4 && progress_count == 0 {
                    tracing::warn!(
                        "Browser semantic loop: {} screenshots in last 8 iterations, \
                         0 interactions — injecting nudge.",
                        screenshot_count,
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: format!(
                                    "Stuck in screenshot loop ({}/8 iterations) — \
                                     nudging agent to interact with the page",
                                    screenshot_count,
                                ),
                            },
                        );
                    }
                    context.add_message(Message::user(
                        "[System: You have taken multiple screenshots of the same page \
                         without interacting. The screenshots already show what's on \
                         screen — STOP screenshotting. To move forward you must either: \
                         (1) `browser_click` an element (use `text=Label`, `xpath=...`, \
                         or a CSS selector), (2) `browser_type` into an input field, or \
                         (3) `browser_navigate` to a new URL. If you can't find the \
                         element you need, call `browser_find` with mode=\"text\" or \
                         mode=\"aria\" to enumerate candidates and get back stable \
                         `[data-opencrabs-match=\"N\"]` selectors. Do not screenshot \
                         again on this turn.]"
                            .to_string(),
                    ));
                    browser_screenshot_loop_nudged = true;
                    continue;
                }
            }

            let round_signature = tool_uses
                .iter()
                .map(|(_, name, input)| super::tool_repeat::signature(name, input))
                .collect::<Vec<_>>()
                .join("\n");
            let repeat_verdict = super::tool_repeat::observe_round(
                &mut tool_repeat,
                &round_signature,
                tool_uses.first().map(|(_, name, _)| name.clone()),
            );

            let mut tool_results = Vec::new();
            let mut tool_descriptions: Vec<String> = Vec::new();
            let mut tool_outputs: Vec<(bool, String)> = Vec::new();

            let tool_uses = if self.batch_is_parallel_eligible(
                &tool_uses,
                &tool_context,
                has_override_approval,
            ) {
                let search_call_mask: Vec<bool> = tool_uses
                    .iter()
                    .map(|(_, name, _)| crate::tools::sources_footer::is_search_tool(name))
                    .collect();
                let batch = self
                    .execute_tools_parallel(
                        session_id,
                        tool_uses,
                        &tool_context,
                        cancel_token.as_ref(),
                        progress_callback.as_ref(),
                        assistant_db_msg.id,
                    )
                    .await;
                if batch.successes > 0 {
                    phantom_retries_used = 0;
                    tool_calls_completed_this_turn += batch.successes;
                    turn_tool_output.extend(batch.outputs.iter().map(|(_, out)| out.clone()));
                    for (is_search, (ok, out)) in search_call_mask.iter().zip(batch.outputs.iter())
                    {
                        if *is_search && *ok {
                            turn_search_outputs.push(out.clone());
                        }
                    }
                }
                tool_results = batch.results;
                tool_descriptions = batch.descriptions;
                tool_outputs = batch.outputs;
                if batch.cancelled {
                    tracing::warn!("🛑 Tool execution cancelled mid-batch (parallel path)");
                }
                Vec::new()
            } else {
                tool_uses
            };

            for (tool_id, tool_name, tool_input) in tool_uses {
                if let Some(ref token) = cancel_token
                    && token.is_cancelled()
                {
                    tracing::warn!(
                        "🛑 Tool execution cancelled before '{}' at iteration {}",
                        tool_name,
                        iteration,
                    );
                    break;
                }

                tracing::info!("Executing tool '{}' (iteration {})", tool_name, iteration,);

                let tool_input_for_progress = tool_input.clone();
                turn_tool_input.push(tool_input.to_string());
                tool_context.turn_tool_calls = turn_tool_input.len();

                tool_descriptions.push(Self::format_tool_summary(&tool_name, &tool_input));

                if let Some(ref cb) = progress_callback {
                    cb(
                        session_id,
                        ProgressEvent::ToolStarted {
                            tool_name: tool_name.clone(),
                            tool_input: tool_input_for_progress.clone(),
                            tool_call_id: tool_id.clone(),
                        },
                    );
                }

                let needs_approval = if let Some(tool) = self.tool_registry.get(&tool_name) {
                    tool.requires_approval_for_input(&tool_input)
                        && (!self.auto_approve_tools || has_override_approval)
                        && !tool_context.auto_approve
                } else {
                    false
                };

                if needs_approval {
                    if let Some(ref approval_cb) = approval_callback {
                        let tool_info = if let Some(tool) = self.tool_registry.get(&tool_name) {
                            ToolApprovalInfo {
                                session_id,
                                tool_name: tool_name.clone(),
                                tool_description: tool.description().to_string(),
                                tool_input: tool_input.clone(),
                                capabilities: tool
                                    .capabilities()
                                    .iter()
                                    .map(|c| format!("{:?}", c))
                                    .collect(),
                            }
                        } else {
                            let err = format!("Tool not found: {}", tool_name);
                            tool_outputs.push((false, err.clone()));
                            let mut content = err;
                            if let Some(hints) = crate::hints::hints_for(&format!(
                                "{tool_name} tool not found"
                            ))
                            .await
                            {
                                content.push_str(&hints);
                            }
                            tool_results.push(ContentBlock::ToolResult {
                                tool_use_id: tool_id,
                                content,
                                is_error: Some(true),
                            });
                            continue;
                        };

                        tracing::info!("Requesting user approval for tool '{}'", tool_name);
                        match approval_cb(tool_info).await {
                            Ok((approved, always_approve)) => {
                                if !approved {
                                    tracing::warn!("User denied approval for tool '{}'", tool_name);
                                    self.record_tool_feedback(
                                        session_id,
                                        &tool_name,
                                        Some(&tool_input_for_progress),
                                        false,
                                        Some("user_denied_approval"),
                                    );
                                    tool_outputs
                                        .push((false, "User denied permission".to_string()));
                                    tool_results.push(ContentBlock::ToolResult {
                                        tool_use_id: tool_id,
                                        content: "User denied permission to execute this tool"
                                            .to_string(),
                                        is_error: Some(true),
                                    });
                                    continue;
                                }
                                if always_approve {
                                    tool_context.auto_approve = true;
                                    tracing::info!(
                                        "User selected 'Always' — auto-approving remaining tools in this loop"
                                    );
                                }
                                tracing::info!("User approved tool '{}'", tool_name);
                                let mut approved_tool_context = tool_context.clone();
                                approved_tool_context.auto_approve = true;

                                let mut halt_turn_requested = false;
                                let exec_result = tokio::select! {
                                    biased;
                                    _ = async {
                                        if let Some(ref t) = cancel_token { t.cancelled().await } else { std::future::pending().await }
                                    } => {
                                        tracing::warn!("🛑 Tool '{}' cancelled mid-execution", tool_name);
                                        break;

                                    }
                                    r = self.tool_registry.execute(&tool_name, tool_input, &approved_tool_context) => r,
                                };
                                match exec_result {
                                    Ok(result) => {
                                        if self.tool_registry.halts_turn(&tool_name)
                                            && result.success
                                        {
                                            halt_turn_requested = true;
                                        }
                                        let success = result.success;
                                        let images = result.images;
                                        let content = build_tool_result_content(
                                            result.success,
                                            result.error,
                                            &result.output,
                                        );

                                        if success {
                                            tracing::info!(
                                                "[TOOL_EXEC] ✅ Tool '{}' executed successfully, output_len={}",
                                                tool_name,
                                                content.len()
                                            );
                                            phantom_retries_used = 0;
                                            tool_calls_completed_this_turn += 1;
                                            if crate::tools::sources_footer::is_search_tool(
                                                &tool_name,
                                            ) {
                                                turn_search_outputs.push(content.clone());
                                            }
                                            if let Some(p) = extract_path_for_recent_buffer(
                                                &tool_name,
                                                &tool_input_for_progress,
                                                &approved_tool_context.working_directory,
                                            ) {
                                                self.record_recent_path(
                                                    &approved_tool_context.working_directory,
                                                    &p,
                                                );
                                            }
                                        } else {
                                            tracing::error!(
                                                "[TOOL_EXEC] ❌ Tool '{}' failed: {}",
                                                tool_name,
                                                content.chars().take(200).collect::<String>()
                                            );
                                        }

                                        self.record_tool_feedback(
                                            session_id,
                                            &tool_name,
                                            Some(&tool_input_for_progress),
                                            success,
                                            if success { None } else { Some(&content) },
                                        );

                                        if let Some(pool) = crate::db::global_pool() {
                                            let tool_repo =
                                                crate::db::repository::ToolExecutionRepository::new(
                                                    pool.clone(),
                                                );
                                            let exec_id = uuid::Uuid::new_v4().to_string();
                                            let mid = assistant_db_msg.id.to_string();
                                            let sid = session_id.to_string();
                                            let tname = tool_name.clone();
                                            let status = if success { "success" } else { "error" };
                                            let prov = self.provider_name_for_session(session_id);
                                            let mdl =
                                                Some(self.provider_model_for_session(session_id));
                                            tokio::spawn(async move {
                                                if let Err(e) = tool_repo
                                                    .record(
                                                        &exec_id,
                                                        &mid,
                                                        &sid,
                                                        &tname,
                                                        status,
                                                        Some(&prov),
                                                        mdl.as_deref(),
                                                        None,
                                                    )
                                                    .await
                                                {
                                                    tracing::error!(
                                                        "[TOOL_EXEC] Failed to record tool execution: {}",
                                                        e
                                                    );
                                                }
                                            });

                                            if self.audit_recording
                                                && let Some(kind) = crate::db::repository::turn_retrieval::retrieval_kind(&tool_name)
                                            {
                                                let repo = crate::db::repository::TurnRetrievalRepository::new(pool.clone());
                                                let rid = uuid::Uuid::new_v4().to_string();
                                                let sid = session_id.to_string();
                                                let mid = assistant_db_msg.id.to_string();
                                                let tname = tool_name.clone();
                                                let target = crate::db::repository::turn_retrieval::audit_target(
                                                    &tool_name,
                                                    &tool_input_for_progress,
                                                )
                                                .unwrap_or_else(|| "unknown".to_string());
                                                let hash = {
                                                    use sha2::{Digest, Sha256};
                                                    let mut h = Sha256::new();
                                                    h.update(content.as_bytes());
                                                    format!("{:x}", h.finalize())
                                                };
                                                let preview: String =
                                                    content.chars().take(128).collect();
                                                tokio::spawn(async move {
                                                    if let Err(e) = repo
                                                        .record_retrieval(
                                                            &rid, &sid, &mid, &tname, kind,
                                                            &target, Some(&hash), Some(&preview),
                                                        )
                                                        .await
                                                    {
                                                        tracing::error!(
                                                            "[AUDIT] Failed to record turn retrieval: {e}"
                                                        );
                                                    }
                                                });
                                            }
                                        }

                                        let output_summary: String = strip_ansi_output(&content)
                                            .chars()
                                            .take(2000)
                                            .collect();
                                        tool_outputs.push((success, output_summary.clone()));
                                        if let Some(ref cb) = progress_callback {
                                            cb(
                                                session_id,
                                                ProgressEvent::ToolCompleted {
                                                    tool_name: tool_name.clone(),
                                                    tool_input: tool_input_for_progress.clone(),
                                                    success,
                                                    summary: output_summary,
                                                    tool_call_id: tool_id.clone(),
                                                },
                                            );
                                        }
                                        tool_results.push(ContentBlock::ToolResult {
                                            tool_use_id: tool_id,
                                            content,
                                            is_error: Some(!success),
                                        });
                                        for (media_type, data) in images {
                                            tool_results.push(ContentBlock::Image {
                                                source:
                                                    crate::provider::ImageSource::Base64 {
                                                        media_type,
                                                        data,
                                                    },
                                            });
                                        }
                                    }
                                    Err(e) => {
                                        let err_msg = format!("Tool execution error: {}", e);
                                        tracing::error!(
                                            "[TOOL_EXEC] 💥 Tool '{}' error: {}",
                                            tool_name,
                                            err_msg
                                        );
                                        if e.is_pre_execution_miss() {
                                            self.record_tool_discovery_miss(
                                                session_id,
                                                &tool_name,
                                                Some(&tool_input_for_progress),
                                                Some(&err_msg),
                                            );
                                        } else {
                                            self.record_tool_feedback(
                                                session_id,
                                                &tool_name,
                                                Some(&tool_input_for_progress),
                                                false,
                                                Some(&err_msg),
                                            );
                                        }
                                        if !e.is_pre_execution_miss()
                                            && let Some(pool) = crate::db::global_pool()
                                        {
                                            let tool_repo =
                                                crate::db::repository::ToolExecutionRepository::new(
                                                    pool.clone(),
                                                );
                                            let exec_id = uuid::Uuid::new_v4().to_string();
                                            let mid = assistant_db_msg.id.to_string();
                                            let sid = session_id.to_string();
                                            let tname = tool_name.clone();
                                            let prov = self.provider_name_for_session(session_id);
                                            let mdl =
                                                Some(self.provider_model_for_session(session_id));
                                            tokio::spawn(async move {
                                                if let Err(e) = tool_repo
                                                    .record(
                                                        &exec_id,
                                                        &mid,
                                                        &sid,
                                                        &tname,
                                                        "error",
                                                        Some(&prov),
                                                        mdl.as_deref(),
                                                        None,
                                                    )
                                                    .await
                                                {
                                                    tracing::error!(
                                                        "[TOOL_EXEC] Failed to record tool execution: {}",
                                                        e
                                                    );
                                                }
                                            });
                                        }
                                        let output_summary: String = strip_ansi_output(&err_msg)
                                            .chars()
                                            .take(2000)
                                            .collect();
                                        tool_outputs.push((false, output_summary.clone()));
                                        if let Some(ref cb) = progress_callback {
                                            cb(
                                                session_id,
                                                ProgressEvent::ToolCompleted {
                                                    tool_name: tool_name.clone(),
                                                    tool_input: tool_input_for_progress.clone(),
                                                    success: false,
                                                    summary: output_summary,
                                                    tool_call_id: tool_id.clone(),
                                                },
                                            );
                                        }
                                        let mut content = err_msg;
                                        if let Some(hints) = crate::hints::hints_for(
                                            &format!("{tool_name} {content}"),
                                        )
                                        .await
                                        {
                                            content.push_str(&hints);
                                        }
                                        tool_results.push(ContentBlock::ToolResult {
                                            tool_use_id: tool_id,
                                            content,
                                            is_error: Some(true),
                                        });
                                    }
                                }

                                if halt_turn_requested {
                                    tracing::info!(
                                        "🛑 Turn halted by option-surface tool (suggest_options)"
                                    );
                                    option_surface_halt_seen = true;
                                    option_halt_iteration_has_text =
                                        !iteration_text.trim().is_empty();
                                    option_halt_answer = Some(iteration_text.clone());
                                    break;
                                }

                                continue;
                            }
                            Err(e) => {
                                tracing::error!("Approval callback error: {}", e);
                                tool_outputs.push((false, format!("Approval failed: {}", e)));
                                tool_results.push(ContentBlock::ToolResult {
                                    tool_use_id: tool_id,
                                    content: format!("Approval request failed: {}", e),
                                    is_error: Some(true),
                                });
                                continue;
                            }
                        }
                    } else {
                        tracing::warn!(
                            "Tool '{}' requires approval: policy does not auto-approve and this \
                             surface has no interactive approval",
                            tool_name
                        );
                        let denial = format!(
                            "Tool '{tool_name}' requires approval. The current \
                             `agent.approval_policy` does not auto-approve, and this surface has \
                             no interactive approval available. Set `agent.approval_policy` to \
                             \"auto-always\", or re-run with `--auto-approve`."
                        );
                        tool_outputs.push((false, denial.clone()));
                        tool_results.push(ContentBlock::ToolResult {
                            tool_use_id: tool_id,
                            content: denial,
                            is_error: Some(true),
                        });
                        continue;
                    }
                }

                let mut approved_context = tool_context.clone();
                approved_context.auto_approve = true;
                let tool_start = std::time::Instant::now();
                let mut halt_turn_requested = false;
                let exec_result = tokio::select! {
                    biased;
                    _ = async {

                        if let Some(ref t) = cancel_token { t.cancelled().await } else { std::future::pending().await }
                    } => {
                        tracing::warn!("🛑 Tool '{}' cancelled mid-execution", tool_name);
                        break;
                    }
                    r = self.tool_registry.execute(&tool_name, tool_input, &approved_context) => r,
                };
                match exec_result {
                    Ok(result) => {
                        if self.tool_registry.halts_turn(&tool_name) && result.success {
                            halt_turn_requested = true;
                        }
                        let success = result.success;
                        let images = result.images;
                        let result_output_for_evidence = result.output.clone();
                        let content =
                            build_tool_result_content(result.success, result.error, &result.output);

                        if success {
                            tracing::info!(
                                "[TOOL_EXEC] ✅ Tool '{}' executed successfully, output_len={}",
                                tool_name,
                                content.len()
                            );
                            phantom_retries_used = 0;
                            tool_calls_completed_this_turn += 1;
                            turn_tool_output.push(result_output_for_evidence.clone());
                            if crate::tools::sources_footer::is_search_tool(&tool_name) {
                                turn_search_outputs.push(result_output_for_evidence.clone());
                            }
                            if let Some(p) = extract_path_for_recent_buffer(
                                &tool_name,
                                &tool_input_for_progress,
                                &approved_context.working_directory,
                            ) {
                                self.record_recent_path(&approved_context.working_directory, &p);
                            }
                        } else {
                            tracing::error!(
                                "[TOOL_EXEC] ❌ Tool '{}' failed: {}",
                                tool_name,
                                content.chars().take(200).collect::<String>()
                            );
                        }

                        self.record_tool_feedback(
                            session_id,
                            &tool_name,
                            Some(&tool_input_for_progress),
                            success,
                            if success { None } else { Some(&content) },
                        );

                        if let Some(pool) = crate::db::global_pool() {
                            let tool_repo =
                                crate::db::repository::ToolExecutionRepository::new(pool.clone());
                            let exec_id = uuid::Uuid::new_v4().to_string();
                            let mid = assistant_db_msg.id.to_string();
                            let sid = session_id.to_string();
                            let tname = tool_name.clone();
                            let status = if success { "success" } else { "error" };
                            let prov = self.provider_name_for_session(session_id);
                            let mdl = Some(self.provider_model_for_session(session_id));
                            let dur_ms = tool_start.elapsed().as_millis() as i64;
                            tokio::spawn(async move {
                                if let Err(e) = tool_repo
                                    .record(
                                        &exec_id,
                                        &mid,
                                        &sid,
                                        &tname,
                                        status,
                                        Some(&prov),
                                        mdl.as_deref(),
                                        Some(dur_ms),
                                    )
                                    .await
                                {
                                    tracing::error!(
                                        "[TOOL_EXEC] Failed to record tool execution: {}",
                                        e
                                    );
                                }
                            });
                        }

                        let output_summary: String =
                            strip_ansi_output(&content).chars().take(2000).collect();
                        tool_outputs.push((success, output_summary.clone()));
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::ToolCompleted {
                                    tool_name: tool_name.clone(),
                                    tool_input: tool_input_for_progress.clone(),
                                    success,
                                    summary: output_summary,
                                    tool_call_id: tool_id.clone(),
                                },
                            );
                        }
                        tool_results.push(ContentBlock::ToolResult {
                            tool_use_id: tool_id,
                            content,
                            is_error: Some(!success),
                        });
                        for (media_type, data) in images {
                            tool_results.push(ContentBlock::Image {
                                source: crate::provider::ImageSource::Base64 {
                                    media_type,
                                    data,
                                },
                            });
                        }
                    }
                    Err(e) => {
                        let err_msg = format!("Tool execution error: {}", e);
                        tracing::error!("[TOOL_EXEC] 💥 Tool '{}' error: {}", tool_name, err_msg);
                        if e.is_pre_execution_miss() {
                            self.record_tool_discovery_miss(
                                session_id,
                                &tool_name,
                                Some(&tool_input_for_progress),
                                Some(&err_msg),
                            );
                        } else {
                            self.record_tool_feedback(
                                session_id,
                                &tool_name,
                                Some(&tool_input_for_progress),
                                false,
                                Some(&err_msg),
                            );
                        }
                        if !e.is_pre_execution_miss()
                            && let Some(pool) = crate::db::global_pool()
                        {
                            let tool_repo =
                                crate::db::repository::ToolExecutionRepository::new(pool.clone());
                            let exec_id = uuid::Uuid::new_v4().to_string();
                            let mid = assistant_db_msg.id.to_string();
                            let sid = session_id.to_string();
                            let tname = tool_name.clone();
                            let prov = self.provider_name_for_session(session_id);
                            let mdl = Some(self.provider_model_for_session(session_id));
                            let dur_ms = tool_start.elapsed().as_millis() as i64;
                            tokio::spawn(async move {
                                if let Err(e) = tool_repo
                                    .record(
                                        &exec_id,
                                        &mid,
                                        &sid,
                                        &tname,
                                        "error",
                                        Some(&prov),
                                        mdl.as_deref(),
                                        Some(dur_ms),
                                    )
                                    .await
                                {
                                    tracing::error!(
                                        "[TOOL_EXEC] Failed to record tool execution: {}",
                                        e
                                    );
                                }
                            });
                        }
                        let output_summary: String = err_msg.chars().take(2000).collect();
                        tool_outputs.push((false, output_summary.clone()));
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::ToolCompleted {
                                    tool_name: tool_name.clone(),
                                    tool_input: tool_input_for_progress.clone(),
                                    success: false,
                                    summary: output_summary,
                                    tool_call_id: tool_id.clone(),
                                },
                            );
                        }
                        let mut content = err_msg;
                        if let Some(hints) =
                            crate::hints::hints_for(&format!("{tool_name} {content}")).await
                        {
                            content.push_str(&hints);
                        }
                        tool_results.push(ContentBlock::ToolResult {
                            tool_use_id: tool_id,
                            content,
                            is_error: Some(true),
                        });
                    }
                }

                if halt_turn_requested {
                    tracing::info!("🛑 Turn halted by option-surface tool (suggest_options)");
                    option_surface_halt_seen = true;
                    option_halt_iteration_has_text = !iteration_text.trim().is_empty();
                    option_halt_answer = Some(iteration_text.clone());
                    break;
                }
            }

            if !tool_descriptions.is_empty() {
                if !accumulated_text.is_empty() {
                    accumulated_text.push('\n');
                }
                let entries: Vec<serde_json::Value> = tool_descriptions.iter()
                    .zip(tool_outputs.iter())
                    .map(|(desc, (success, output))| {
                        serde_json::json!({"d": desc, "s": success, "o": output})
                    })
                    .collect();
                accumulated_text.push_str(&format!(
                    "<!-- tools-v2: {} -->",
                    serde_json::to_string(&entries).unwrap_or_default()
                ));

                let tool_block = format!(
                    "\n<!-- tools-v2: {} -->\n",
                    serde_json::to_string(&entries).unwrap_or_default()
                );
                let _ = message_service
                    .append_content(assistant_db_msg.id, &tool_block)
                    .await;

                if let Some(ref tx) = self.session_updated_tx {
                    let _ = tx.send(crate::agent::ChannelSessionEvent::Updated(
                        session_id,
                    ));
                }

                tool_descriptions.clear();
                tool_outputs.clear();
            }

            let mut clean_content: Vec<ContentBlock> = response
                .content
                .iter()
                .filter(|b| !matches!(b, ContentBlock::Text { text } if text.is_empty()))
                .cloned()
                .collect();
            if let Some(ref reasoning) = reasoning_text
                && !reasoning.trim().is_empty()
                && !clean_content
                    .iter()
                    .any(|b| matches!(b, ContentBlock::Thinking { .. }))
            {
                clean_content.insert(
                    0,
                    ContentBlock::Thinking {
                        thinking: reasoning.clone(),
                        signature: None,
                    },
                );
            }
            let outgoing_iteration_text: String = clean_content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let assistant_msg = Message {
                role: crate::provider::Role::Assistant,
                content: clean_content,
            };
            context.add_message(assistant_msg);
            if !outgoing_iteration_text.trim().is_empty() {
                let action = {
                    let mut rings = self.session_outgoing_text_ring.write().unwrap();
                    rings
                        .entry(session_id)
                        .or_default()
                        .record_and_check(&outgoing_iteration_text)
                };
                match action {
                    super::announcement_loop::TextLoopAction::Abort => {
                        tracing::warn!(
                            "⚠️ Within-turn announcement loop persisted after nudge — ending \
                             turn (#961)"
                        );
                        let model = self.provider_model_for_session(session_id);
                        return Err(AgentError::Provider(
                            crate::provider::ProviderError::AnnouncementLoop(format!(
                                "near-identical announcements repeated within the turn \
                                     [diagnostics:model={model},retries={phantom_retries_used},swaps={phantom_swaps_done},rolls={phantom_rolls}]"
                            )),
                        ));
                    }
                    super::announcement_loop::TextLoopAction::Nudge => {
                        tracing::warn!(
                            "Within-turn announcement loop: near-identical intermediate text \
                             recurred — nudging agent (#961)"
                        );
                        if let Some(ref cb) = progress_callback {
                            cb(
                                session_id,
                                ProgressEvent::SelfHealingAlert {
                                    message: "Agent is re-announcing the same pending action \
                                              between tool calls — nudging it to act or report"
                                        .into(),
                                },
                            );
                        }
                        context.add_message(Message::user(
                            "[System: You have announced essentially the same pending action \
                             repeatedly within this turn without completing it or reporting a \
                             failure. Do NOT announce it again. Either execute it now and \
                             report the concrete result, or state plainly why it cannot be \
                             done.]",
                        ));
                    }
                    super::announcement_loop::TextLoopAction::Continue => {}
                }
            }

            const MAX_TOOL_RESULT_CHARS: usize = 50_000;
            for block in tool_results.iter_mut() {
                if let ContentBlock::ToolResult { content, .. } = block
                    && content.len() > MAX_TOOL_RESULT_CHARS
                {
                    let original_len = content.len();
                    let mut cut = MAX_TOOL_RESULT_CHARS;
                    while cut > 0 && !content.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    content.truncate(cut);
                    content.push_str(&format!(
                        "\n\n[Output truncated: {} → {} bytes. Re-call with \
                         start_line/line_count (read_file), head/tail, \
                         grep --max-count, or similar to fetch specific \
                         portions instead of the whole blob.]",
                        original_len, cut,
                    ));
                    tracing::warn!(
                        "Tool result content capped: {} → {} bytes (max {} chars)",
                        original_len,
                        cut,
                        MAX_TOOL_RESULT_CHARS,
                    );
                }
            }

            let tool_result_msg = Message {
                role: crate::provider::Role::User,
                content: tool_results,
            };
            context.add_message(tool_result_msg);

            if let Some(violation) = mixed_fact_verdict {
                if violation.structured_report {
                    tracing::warn!(
                        target: "phantom",
                        branches = ?violation.branches,
                        "mixed-iteration fabrication inside a structured report — delivered, not nagged (#1506)",
                    );
                } else {
                    tracing::warn!(
                        target: "phantom",
                        branches = ?violation.branches,
                        commands = ?violation.uncalled_commands,
                        facts = ?violation.unbacked_facts,
                        actions = ?violation.unbacked_actions,
                        "Fabricated claim rode a real tool call — correcting in-turn (#1693)",
                    );
                    let prov = self.provider_name_for_session(session_id);
                    let mdl = Some(self.provider_model_for_session(session_id));
                    crate::db::repository::AnalyticsEventRepository::emit_phantom(
                        &session_id.to_string(),
                        Some(&prov),
                        mdl.as_deref(),
                    );
                    let nudge = if !violation.uncalled_commands.is_empty() {
                        super::nudge::uncalled_commands_nudge(&violation.uncalled_commands)
                    } else if !violation.unbacked_facts.is_empty() {
                        super::nudge::unbacked_facts_nudge(&violation.unbacked_facts)
                    } else if !violation.unbacked_actions.is_empty() {
                        super::nudge::unbacked_actions_nudge(&violation.unbacked_actions)
                    } else {
                        super::nudge::no_tool_calls_nudge(is_local_provider)
                    };
                    context.add_message(Message::user(nudge));
                }
            }

            if let Some(nudge) = repeat_verdict {
                tracing::warn!(
                    target: "tool_repeat",
                    "Identical tool round repeated {} times; injecting a correction",
                    tool_repeat.consecutive()
                );
                context.add_message(Message::user(nudge));
            }

            if let Some(ref cb) = progress_callback {
                cb(session_id, ProgressEvent::TokenCount(context.token_count));
            }
            if has_progress_override && let Some(ref cb) = self.progress_callback {
                cb(session_id, ProgressEvent::TokenCount(context.token_count));
            }

            if let Some((notice, updated_time)) = check_intra_turn_time_marker(
                last_time_marker,
                chrono::Utc::now(),
                time_marker_interval_secs,
                brain_dir.as_deref(),
            ) {
                tracing::info!("Injecting mid-turn time notice into context: {notice}");
                context.add_message(Message::user(notice));
                last_time_marker = updated_time;
            }

            if let Some(ref outcome) = if cli_owns_context {
                None
            } else {
                self.enforce_context_budget(
                    session_id,
                    &mut context,
                    &model_name,
                    cancel_token.as_ref(),
                    &progress_callback,
                    super::compaction::BudgetPhase::MidLoop,
                )
                .await
            } {
                if let Err(e) = message_service
                    .create_message(session_id, "user".to_string(), outcome.marker(""))
                    .await
                {
                    tracing::error!("Failed to persist post-tool compaction marker to DB: {}", e);
                }

                let cont_text = self
                    .continuation_prompt(
                        session_id,
                        super::compaction_prompts::CompactionKind::PostTool,
                    )
                    .await;
                context.add_message(Message::user(cont_text));
            }

            if let Some(ref queue_cb) = self.message_queue_callback
                && let Some(queued_msg) = queue_cb(session_id).await
            {
                tracing::info!("Injecting queued user message between tool iterations");

                let stamped = super::notify_receipts::mark_injected_for_target(session_id);
                if stamped > 0 {
                    tracing::info!(
                        "Stamped {stamped} notify receipt(s) injected for session {session_id}"
                    );
                }

                if let Some(ref cb) = progress_callback {
                    cb(
                        session_id,
                        ProgressEvent::QueuedUserMessage {
                            text: queued_msg.display_text.clone(),
                        },
                    );
                }

                let injected = Message::user(queued_msg.context_text.clone());
                context.add_message(injected);

                if let Err(e) = message_service
                    .create_message(session_id, "user".to_string(), queued_msg.display_text)
                    .await
                {
                    tracing::error!("Failed to persist queued user message: {e}");
                }
                assistant_db_msg = message_service
                    .create_message(session_id, "assistant".to_string(), String::new())
                    .await
                    .map_err(AgentError::db)?;
            }
        }

        if final_response.is_none() && !accumulated_text.is_empty() {
            tracing::info!(
                "Loop broken without final response but accumulated text ({} chars) already persisted in real-time",
                accumulated_text.len()
            );
        }

        let partial_text = super::halt_answer::partial_response_text(
            option_halt_answer.as_deref(),
            &accumulated_text,
        );
        let response = match final_response {
            Some(resp) => resp,
            None if !accumulated_text.is_empty() => {
                tracing::warn!(
                    "Synthesizing partial response from {} chars (loop broke without final LLM response)",
                    partial_text.len()
                );
                LLMResponse {
                    id: String::new(),
                    content: vec![ContentBlock::Text { text: partial_text }],
                    model: model_name.clone(),
                    usage: crate::provider::TokenUsage {
                        input_tokens: total_input_tokens,
                        output_tokens: total_output_tokens,
                        cache_creation_tokens: total_cache_creation,
                        cache_read_tokens: total_cache_read,
                        ..Default::default()
                    },
                    stop_reason: Some(crate::provider::StopReason::EndTurn),
                    streaming_active_secs: None,
                    tool_text_leak: false,
                }
            }
            None => {
                if let Some(ref token) = cancel_token
                    && token.is_cancelled()
                {
                    return Err(AgentError::Cancelled);
                }
                return Err(AgentError::Internal(
                    "Tool loop ended without final response".to_string(),
                ));
            }
        };

        let mut final_text = Self::extract_text_from_response(&response);

        if let Some(partial) = truncation_partial.as_deref() {
            use super::truncation::Continuation;
            match super::truncation::join_continuation(partial, &final_text) {
                Continuation::Extended(joined) => {
                    tracing::info!(
                        "[TRUNCATION] verdict=recovered: joined {} char partial with {} char \
                         continuation into {} chars",
                        partial.chars().count(),
                        final_text.chars().count(),
                        joined.chars().count()
                    );
                    final_text = joined;
                }
                Continuation::Echoed(still_partial) => {
                    tracing::warn!(
                        "[TRUNCATION] verdict=unrecovered: {} char continuation added nothing \
                         to the {} char partial (model echoed the tail) — delivering it marked \
                         incomplete",
                        final_text.chars().count(),
                        partial.chars().count(),
                    );
                    self.record_provider_feedback(
                        session_id,
                        "truncation_unrecovered",
                        "stream-integrity",
                        Some(
                            "continuation echoed the tail; answer delivered with incomplete \
                             marker (#36)",
                        ),
                    );
                    final_text = format!("{still_partial}{}", super::truncation::INCOMPLETE_MARKER);
                }
            }
        }

        if !final_text.trim().is_empty() {
            let action = {
                let mut rings = self.session_outgoing_text_ring.write().unwrap();
                let ring = rings.entry(session_id).or_default();
                match ring.last_recorded() {
                    Some(last) if last == final_text => None,
                    _ => Some(ring.record_and_check(&final_text)),
                }
            };
            match action {
                Some(super::announcement_loop::TextLoopAction::Abort) => {
                    tracing::warn!(
                        "⚠️ Cross-turn announcement loop persisted after nudge — aborting turn \
                         (#957)"
                    );
                    let model = self.provider_model_for_session(session_id);
                    return Err(AgentError::Provider(
                        crate::provider::ProviderError::AnnouncementLoop(format!(
                            "near-identical announcements repeated across turns \
                                 [diagnostics:model={model},retries={phantom_retries_used},swaps={phantom_swaps_done},rolls={phantom_rolls}]"
                        )),
                    ));
                }
                Some(super::announcement_loop::TextLoopAction::Nudge) => {
                    tracing::warn!(
                        "Cross-turn announcement loop: near-identical outgoing text recurred — \
                         nudging agent (#957)"
                    );
                    if let Some(ref cb) = progress_callback {
                        cb(
                            session_id,
                            ProgressEvent::SelfHealingAlert {
                                message: "Agent is re-announcing the same pending action across \
                                          turns — nudging it to act or report"
                                    .into(),
                            },
                        );
                    }
                    context.add_message(Message::user(
                        "[System: You have now announced essentially the same pending action \
                         three times across recent turns without completing it or reporting a \
                         failure. Do NOT announce it again. Either execute it now and report \
                         the concrete result, or state plainly why it cannot be done.]",
                    ));
                }
                Some(super::announcement_loop::TextLoopAction::Continue) | None => {}
            }
        }
        {
            let mut rings = self.session_outgoing_text_ring.write().unwrap();
            rings.entry(session_id).or_default().end_turn();
        }

        let turn_end_asserted = super::phantom::asserted_facts(&final_text);
        let turn_end_fabricated = tool_calls_completed_this_turn == 0
            && !turn_end_asserted.is_empty()
            && !super::phantom::unbacked_facts(
                &turn_end_asserted,
                &Self::conversation_evidence(&context, &turn_tool_output),
            )
            .is_empty();
        if tool_calls_completed_this_turn == 0
            && !final_text.trim().is_empty()
            && (turn_end_fabricated
                || (!super::phantom::is_structured_report(&final_text)
                    && (super::phantom::has_phantom_tool_intent_no_tools(&final_text)
                        || super::phantom::claims_unbacked_side_effects(&final_text)
                        || super::phantom::claims_unbacked_media_result(&final_text)
                        || super::fenced_command::narrates_unrun_shell_block(&final_text))))
        {
            tracing::warn!(
                "Turn-end phantom verdict: 0 tools ran but the answer narrates action — \
                 replacing with a truthful note (#752). preview={:?}",
                final_text.chars().take(120).collect::<String>()
            );
            if let Some(ref cb) = progress_callback {
                cb(
                    session_id,
                    ProgressEvent::StripStreamedContent {
                        bytes: usize::MAX,
                        reason: "turn-end phantom narration discarded".to_string(),
                    },
                );
            }
            final_text = "I described actions but did not actually execute any tool this turn, \
                          so nothing was done. Tell me to proceed and I will run the tools."
                .to_string();
        }

        let billable_input = total_input_tokens + total_cache_creation + total_cache_read;
        let total_tokens = billable_input + total_output_tokens;
        let table_cost = self
            .provider_for_session(session_id)
            .calculate_cost_with_cache(
                &response.model,
                total_input_tokens,
                total_output_tokens,
                total_cache_creation,
                total_cache_read,
            );
        let cost = crate::provider::types::authoritative_cost(
            reported_cost_sum,
            cost_missing_iters,
            table_cost,
        );
        if cost != table_cost {
            tracing::info!(
                "ledger uses provider-reported cost {:.6} over table estimate {:.6}",
                cost,
                table_cost
            );
        }

        let stored_input_tokens: i64 = if last_iter_input_tokens > 0 {
            last_iter_input_tokens as i64
        } else {
            let overhead = self.base_context_tokens();
            (context.token_count.saturating_add(overhead as usize)) as i64
        };
        message_service
            .update_message_usage(
                assistant_db_msg.id,
                crate::services::message::MessageUsage {
                    token_count: total_tokens as i64,
                    cost,
                    input_tokens: Some(stored_input_tokens),
                    cache_creation_tokens: Some(total_cache_creation as i64),
                    cache_read_tokens: Some(total_cache_read as i64),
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
                if cache_read_reported {
                    Some(total_cache_read as i64)
                } else {
                    None
                },
                Some(billable_input as i64),
            )
            .await
            .map_err(AgentError::db)?;

        if let Some(ref tx) = self.session_updated_tx {
            let _ = tx.send(crate::agent::ChannelSessionEvent::Updated(
                session_id,
            ));
        }

        let tokens_per_second =
            compute_streaming_tok_per_sec(total_output_tokens, total_streaming_active_secs);

        self.finalize_manual_switch(session_id, start_switch_epoch, &session_service)
            .await;

        if self.audit_recording
            && let Some(pool) = crate::db::global_pool()
        {
            let (outcome, evidence) =
                crate::db::repository::turn_retrieval::turn_outcome_from_outputs(&turn_tool_output);
            let repo = crate::db::repository::TurnRetrievalRepository::new(pool.clone());
            let rid = uuid::Uuid::new_v4().to_string();
            let sid = session_id.to_string();
            let mid = assistant_db_msg.id.to_string();
            tokio::spawn(async move {
                if let Err(e) = repo
                    .record_outcome(&rid, &sid, &mid, outcome, evidence.as_deref())
                    .await
                {
                    tracing::error!("[AUDIT] Failed to record turn outcome: {e}");
                }
            });
        }

        if let Some(mut finished) = crate::utils::plan_files::load_plan(session_id).await {
            if !final_text.trim().is_empty()
                && finished.complete_trailing_delivery_task()
                && let Err(e) = crate::utils::plan_files::save_plan(&finished).await
            {
                tracing::warn!("Failed to persist auto-completed trailing plan task: {e}");
            }
            if finished.is_complete()
                && let Err(e) = crate::utils::plan_files::archive_plan(session_id).await
            {
                tracing::warn!("Failed to archive completed plan at turn settle: {e}");
            }
        }

        if let Some(cb) = self.progress_callback.as_ref() {
            let (cleaned, recovered) =
                crate::utils::directives::extract_leaked_suggestions(&final_text);
            if cleaned != final_text {
                final_text = cleaned;
            }
            if let Some(items) = recovered {
                cb(session_id, ProgressEvent::SuggestedOptions(items));
            }
        }

        if let Some(footer) =
            crate::tools::sources_footer::footer_for(&final_text, &turn_search_outputs)
        {
            final_text = format!("{}\n\n{}", final_text.trim_end(), footer);
            if let Err(e) = message_service
                .append_content(assistant_db_msg.id, &format!("\n\n{footer}"))
                .await
            {
                tracing::warn!("Failed to persist Sources footer to DB: {}", e);
            }
        }

        Ok(AgentResponse {
            message_id: assistant_db_msg.id,
            content: final_text,
            stop_reason: response.stop_reason,
            usage: crate::provider::TokenUsage {
                input_tokens: total_input_tokens,
                output_tokens: total_output_tokens,
                cache_creation_tokens: total_cache_creation,
                cache_read_tokens: total_cache_read,
                ..Default::default()
            },
            context_tokens: context.token_count as u32,
            tokens_per_second,
            cost,
            model: response.model,
            provider_name: self.provider_name_for_session(session_id),
            started_on_session_provider,
        })
    }
}
