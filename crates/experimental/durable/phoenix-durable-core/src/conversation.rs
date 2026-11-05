//! Conversation and submission handles — the caller-facing API.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use tokio::sync::Notify;

use crate::commit::{Seq, Tx};
use crate::doc::{AgentConfig, InboxDoc, InboxItem, DOC_AGENT, DOC_INBOX};
use crate::entry::{Entry, EntryData};
use crate::error::HarnessError;
use crate::harness::Harness;
use crate::task::{
    Ownership, Submission, SubmissionPayload, SubmissionStatus, TaskOptions, TaskRecord,
    TaskStatus, UnansweredReason,
};
use crate::{new_id, Ctx};

/// What to do when the conversation is busy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenBusy {
    /// Join the current run at the next tool-round boundary.
    Steer,
    /// Queue for the next run.
    FollowUp,
    /// Reject with [`HarnessError::ConversationBusy`].
    Reject,
}

/// Input for [`ConversationHandle::submit`].
#[derive(Debug, Clone)]
pub struct SubmitInput {
    pub content: String,
    pub attachments: Vec<Value>,
    /// Idempotency key: resubmitting returns the existing submission.
    pub request_id: Option<String>,
    pub when_busy: Option<WhenBusy>,
}

/// A handle to one conversation.
#[derive(Clone)]
pub struct ConversationHandle {
    pub(crate) harness: Arc<Harness>,
    pub(crate) id: String,
}

impl ConversationHandle {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn harness(&self) -> &Arc<Harness> {
        &self.harness
    }

    /// Submit model input. Idempotent per `request_id`; busy conversations
    /// queue (steer/follow-up) or reject per the mode.
    pub async fn submit(
        &self,
        input: SubmitInput,
        ctx: &Ctx,
    ) -> Result<SubmissionHandle, HarnessError> {
        if self.harness.read_only() {
            return Err(HarnessError::ReadOnly);
        }
        if self.harness.closed_token().is_cancelled() {
            return Err(HarnessError::Closed);
        }

        // Idempotent resubmission.
        if let Some(request_id) = &input.request_id {
            if let Some(existing) = self
                .harness
                .find_submission_by_request(&self.id, request_id)
            {
                return Ok(SubmissionHandle {
                    harness: self.harness.clone(),
                    id: existing.id,
                });
            }
        }

        let submission = Submission {
            id: new_id(),
            conversation_id: self.id.clone(),
            request_id: input.request_id.clone(),
            payload: SubmissionPayload::Input {
                content: input.content,
                attachments: input.attachments,
            },
            status: SubmissionStatus::Pending,
            trace: None,
            created_at: self.harness.clock().now(),
        };
        self.admit(submission, input.when_busy, ctx).await
    }

    /// Append an entry without any model invocation. Pure writes land
    /// immediately, even mid-run. Custom kinds must not use the `px.` prefix.
    pub async fn write_entry(
        &self,
        kind: &str,
        data: EntryData,
        ctx: &Ctx,
    ) -> Result<String, HarnessError> {
        if !is_builtin_entry_kind(kind) && kind.starts_with(crate::PX_PREFIX) {
            return Err(HarnessError::Commit(format!(
                "custom entry kind `{kind}` must not start with `{}`",
                crate::PX_PREFIX
            )));
        }
        let mut tx = Tx::new(self.harness.clock().now());
        let entry_id = tx.entry(&self.id, kind, data);
        let batch = self.harness.resolve_batch(tx)?;
        self.harness.write_batch(batch, ctx).await?;
        Ok(entry_id)
    }

    /// (internal) Admit a prepared submission: start a run or queue it.
    pub(crate) async fn admit(
        &self,
        submission: Submission,
        when_busy: Option<WhenBusy>,
        ctx: &Ctx,
    ) -> Result<SubmissionHandle, HarnessError> {
        let busy = self.harness.active_generation_task(&self.id).is_some();
        let mode = when_busy.unwrap_or_else(|| self.harness.settings().get().default_when_busy);
        let submission_id = submission.id.clone();

        if !busy {
            let mut tx = Tx::new(self.harness.clock().now());
            tx.upsert_submission(submission.clone());
            if let SubmissionPayload::Input {
                content,
                attachments,
            } = &submission.payload
            {
                tx.entry(
                    &self.id,
                    Entry::USER,
                    EntryData::User {
                        content: content.clone(),
                        attachments: attachments.clone(),
                        request_id: submission.request_id.clone(),
                    },
                );
            }
            let batch = self.harness.resolve_batch(tx)?;
            self.harness.write_batch(batch, ctx).await?;
            self.harness
                .start_run(&self.id, &submission_id, ctx)
                .await?;
            return Ok(SubmissionHandle {
                harness: self.harness.clone(),
                id: submission_id,
            });
        }

        match mode {
            WhenBusy::Reject => Err(HarnessError::ConversationBusy(self.id.clone())),
            WhenBusy::Steer | WhenBusy::FollowUp => {
                let mut tx = Tx::new(self.harness.clock().now());
                tx.upsert_submission(submission);
                let mut inbox: InboxDoc = self
                    .harness
                    .doc(&self.id, DOC_INBOX)
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                inbox.items.push(InboxItem {
                    submission_id: submission_id.clone(),
                    mode: match mode {
                        WhenBusy::Steer => "steer".to_string(),
                        _ => "follow_up".to_string(),
                    },
                });
                tx.doc_set(
                    &self.id,
                    DOC_INBOX,
                    serde_json::to_value(inbox).expect("inbox"),
                );
                let batch = self.harness.resolve_batch(tx)?;
                self.harness.write_batch(batch, ctx).await?;
                Ok(SubmissionHandle {
                    harness: self.harness.clone(),
                    id: submission_id,
                })
            }
        }
    }

    /// Update the agent configuration (`px.agent`). Request parameters are
    /// fixed when a request is prepared; changes apply at the next request.
    pub async fn configure(&self, config: AgentConfig, ctx: &Ctx) -> Result<Seq, HarnessError> {
        let id = self.id.clone();
        self.harness
            .commit(
                Box::new(move |tx: &mut Tx| {
                    tx.doc_set(
                        &id,
                        DOC_AGENT,
                        serde_json::to_value(&config).expect("agent"),
                    );
                    Ok(())
                }),
                ctx,
            )
            .await
    }

    /// Start a new context: a `px.reset` entry is written; the current run
    /// (if any) is aborted and queued inputs settle `unanswered/reset`.
    pub async fn reset(&self, note: Option<String>, ctx: &Ctx) -> Result<Seq, HarnessError> {
        if let Some(run) = self.harness.active_generation_task(&self.id) {
            self.harness.abort_task(&run.id).await?;
        }
        let seq = self
            .harness
            .commit(
                Box::new({
                    let id = self.id.clone();
                    move |tx: &mut Tx| {
                        tx.entry(&id, Entry::RESET, EntryData::Reset { note });
                        Ok(())
                    }
                }),
                ctx,
            )
            .await?;
        // Queued inputs settle unanswered/reset; the inbox empties.
        let inbox: InboxDoc = self
            .harness
            .doc(&self.id, DOC_INBOX)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        for item in inbox.items {
            let _ = self
                .harness
                .settle_submission(
                    &item.submission_id,
                    SubmissionStatus::Unanswered {
                        reason: UnansweredReason::Reset,
                        detail: None,
                    },
                    ctx,
                )
                .await;
        }
        self.harness
            .commit(
                Box::new({
                    let id = self.id.clone();
                    move |tx: &mut Tx| {
                        tx.doc_set(
                            &id,
                            DOC_INBOX,
                            serde_json::to_value(InboxDoc::default()).expect("inbox"),
                        );
                        Ok(())
                    }
                }),
                ctx,
            )
            .await?;
        Ok(seq)
    }

    /// Abort the conversation's current run. Queued writes are preserved;
    /// queued inputs settle unanswered with the run.
    pub async fn abort(&self, ctx: &Ctx) -> Result<(), HarnessError> {
        let _ = ctx;
        if let Some(run) = self.harness.active_generation_task(&self.id) {
            self.harness.abort_task(&run.id).await?;
        }
        Ok(())
    }

    /// Spawn a manual compaction task (`px.compaction`).
    pub async fn compact(
        &self,
        instructions: Option<String>,
        ctx: &Ctx,
    ) -> Result<String, HarnessError> {
        self.harness
            .spawn_task_record(
                "px.compaction",
                Ownership::conversation(self.id.clone()),
                Some(self.id.clone()),
                serde_json::json!({ "instructions": instructions }),
                TaskOptions::default(),
                ctx,
            )
            .await
    }

    /// Fork a new conversation from a transcript point. Forking does NOT roll
    /// back files — filesystem state is env-level, not transcript-level. The
    /// fork gets a fresh provider identity (fresh prompt-cache session).
    pub async fn fork(
        &self,
        entry_id: &str,
        ctx: &Ctx,
    ) -> Result<ConversationHandle, HarnessError> {
        let entries = self.harness.all_entries(&self.id);
        let cut = entries
            .iter()
            .position(|e| e.id == entry_id)
            .ok_or_else(|| HarnessError::Commit(format!("entry `{entry_id}` not found")))?;
        let forked = self
            .harness
            .create_conversation(Ownership::conversation(self.id.clone()), None, ctx)
            .await?;
        let target = forked.id.clone();
        let copy: Vec<Entry> = entries[..=cut].to_vec();
        self.harness
            .commit(
                Box::new(move |tx: &mut Tx| {
                    for mut entry in copy {
                        entry.id = new_id();
                        tx.entry(&target, &entry.kind.clone(), entry.data.clone());
                    }
                    Ok(())
                }),
                ctx,
            )
            .await?;
        Ok(forked)
    }

    /// Committed view: entries since the last reset plus all documents.
    pub fn view(&self) -> (Vec<Entry>, HashMap<String, Value>) {
        let (entries, docs, _rx) = self.harness.watch(&self.id);
        (entries, docs)
    }

    /// Subscribe to committed structural events for this conversation.
    pub fn watch(&self) -> tokio::sync::broadcast::Receiver<crate::watch::WatchEvent> {
        let (_, _, rx) = self.harness.watch(&self.id);
        rx
    }

    /// Live usage totals for this conversation.
    pub fn usage(&self) -> crate::doc::UsageDoc {
        self.harness.usage(&self.id)
    }

    /// The conversation's active run, if any.
    pub fn active_run(&self) -> Option<TaskRecord> {
        self.harness.active_generation_task(&self.id)
    }

    /// The conversation's active run status summary (for APIs).
    pub fn run_status(&self) -> Option<TaskStatus> {
        self.active_run().map(|t| t.status)
    }
}

/// A waitable handle to an admitted input or write.
#[derive(Clone)]
pub struct SubmissionHandle {
    harness: Arc<Harness>,
    id: String,
}

impl SubmissionHandle {
    /// Re-acquire a submission handle after a restart (the id is stable).
    pub fn restore(harness: Arc<Harness>, id: String) -> Self {
        Self { harness, id }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// Wait for the submission to settle: `Done(answer)` or
    /// `Unanswered(reason)`. Cancelling the wait never cancels the work.
    pub async fn wait(&self, ctx: &Ctx) -> Result<Submission, HarnessError> {
        loop {
            if let Some(submission) = self.harness.submission(&self.id) {
                if submission.status != SubmissionStatus::Pending {
                    return Ok(submission);
                }
            }
            let notify = self.harness.register_submission_waiter(&self.id);
            tokio::select! {
                _ = ctx.cancel.cancelled() => {
                    return Err(HarnessError::Commit("wait cancelled (the work continues)".into()));
                }
                _ = notify.notified() => {},
            }
        }
    }

    /// Withdraw a queued submission (settles `Unanswered::Withdrawn`).
    pub async fn abort(&self, ctx: &Ctx) -> Result<(), HarnessError> {
        let submission = self
            .harness
            .submission(&self.id)
            .ok_or_else(|| HarnessError::SubmissionNotFound(self.id.clone()))?;
        if submission.status != SubmissionStatus::Pending {
            return Ok(());
        }
        self.harness
            .settle_submission(
                &self.id,
                SubmissionStatus::Unanswered {
                    reason: UnansweredReason::Withdrawn,
                    detail: None,
                },
                ctx,
            )
            .await
    }

    /// The current committed state.
    pub fn state(&self) -> Option<Submission> {
        self.harness.submission(&self.id)
    }
}

fn is_builtin_entry_kind(kind: &str) -> bool {
    matches!(
        kind,
        Entry::USER
            | Entry::ASSISTANT
            | Entry::TOOL_RESULT
            | Entry::SYSTEM
            | Entry::RESET
            | Entry::COMPACTION
    )
}
