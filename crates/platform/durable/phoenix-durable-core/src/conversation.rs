use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::commit::{Seq, Tx};
use crate::doc::{AgentConfig, InboxDoc, InboxItem, DOC_AGENT, DOC_INBOX};
use crate::entry::{Entry, EntryData};
use crate::error::{CommitError, HarnessError};
use crate::harness::Harness;
use crate::task::{
    Ownership, Submission, SubmissionPayload, SubmissionStatus, TaskOptions, TaskRecord,
    TaskStatus, UnansweredReason,
};
use crate::{new_id, Ctx};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenBusy {
    Steer,
    FollowUp,
    Reject,
}

#[derive(Debug, Clone)]
pub struct SubmitInput {
    pub content: String,
    pub attachments: Vec<Value>,
    pub request_id: Option<String>,
    pub when_busy: Option<WhenBusy>,
}

#[derive(Debug, Clone)]
pub struct ConversationHandle {
    pub(crate) harness: Arc<Harness>,
    pub(crate) id: String,
}

impl ConversationHandle {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn harness(&self) -> &Arc<Harness> {
        &self.harness
    }

    /// Admits a user submission, queueing it when a run is already active.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::ReadOnly`] or [`HarnessError::Closed`] on a
    /// read-only or closed harness, [`HarnessError::ConversationBusy`] when the
    /// conversation rejects while busy, or the commit error when the
    /// submission cannot be persisted.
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

    /// Appends a custom entry to this conversation and returns its id.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Commit`] for a reserved entry kind, or when the
    /// entry cannot be committed.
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
                let inbox_doc = serde_json::to_value(inbox)
                    .map_err(|error| HarnessError::Commit(format!("inbox doc: {error}")))?;
                tx.doc_set(&self.id, DOC_INBOX, inbox_doc);
                let batch = self.harness.resolve_batch(tx)?;
                self.harness.write_batch(batch, ctx).await?;
                Ok(SubmissionHandle {
                    harness: self.harness.clone(),
                    id: submission_id,
                })
            }
        }
    }

    /// Replaces the agent configuration document of this conversation.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the configuration cannot be serialized
    /// or committed.
    pub async fn configure(&self, config: AgentConfig, ctx: &Ctx) -> Result<Seq, HarnessError> {
        let id = self.id.clone();
        self.harness
            .commit(
                Box::new(move |tx: &mut Tx| {
                    let agent_doc = serde_json::to_value(&config)
                        .map_err(|error| CommitError::Rejected(format!("agent doc: {error}")))?;
                    tx.doc_set(&id, DOC_AGENT, agent_doc);
                    Ok(())
                }),
                ctx,
            )
            .await
    }

    /// Aborts the active run, writes a reset entry and settles queued inbox
    /// submissions.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the active run cannot be aborted or the
    /// reset entry cannot be committed.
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
        let inbox: InboxDoc = self
            .harness
            .doc(&self.id, DOC_INBOX)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let mut unsettled = Vec::new();
        for item in inbox.items {
            match self
                .harness
                .settle_submission(
                    &item.submission_id,
                    SubmissionStatus::Unanswered {
                        reason: UnansweredReason::Reset,
                        detail: None,
                    },
                    ctx,
                )
                .await
            {
                // A submission that no longer exists cannot be stranded Pending.
                Ok(()) | Err(HarnessError::SubmissionNotFound(_)) => {}
                Err(_) => unsettled.push(item),
            }
        }
        // Clear only the inbox entries whose submissions actually settled.
        // Dropping an unsettled one would leave it Pending forever with no
        // retry, so it stays queued for a later drain or reset instead.
        self.harness
            .commit(
                Box::new({
                    let id = self.id.clone();
                    move |tx: &mut Tx| {
                        let inbox_doc = serde_json::to_value(InboxDoc { items: unsettled })
                            .map_err(|error| {
                                CommitError::Rejected(format!("inbox doc: {error}"))
                            })?;
                        tx.doc_set(&id, DOC_INBOX, inbox_doc);
                        Ok(())
                    }
                }),
                ctx,
            )
            .await?;
        Ok(seq)
    }

    /// Aborts the active generation run of this conversation, if any.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the run cannot be aborted.
    pub async fn abort(&self, ctx: &Ctx) -> Result<(), HarnessError> {
        let _ = ctx;
        if let Some(run) = self.harness.active_generation_task(&self.id) {
            self.harness.abort_task(&run.id).await?;
        }
        Ok(())
    }

    /// Spawns a compaction task for this conversation and returns its id.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the compaction task cannot be persisted.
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

    /// Forks this conversation at `entry_id` into a new conversation.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Commit`] when `entry_id` is unknown, or the
    /// error when the fork conversation or its copied entries cannot be
    /// committed.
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
        let copy: Vec<Entry> = entries.iter().take(cut + 1).cloned().collect();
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

    #[must_use]
    pub fn view(&self) -> (Vec<Entry>, HashMap<String, Value>) {
        let (entries, docs, _rx) = self.harness.watch(&self.id);
        (entries, docs)
    }

    /// Live events for this conversation, filtered from the process-global
    /// harness feed.
    ///
    /// The stream ends when the harness closes. Events dropped because this
    /// subscriber fell behind are skipped silently; a caller that must notice
    /// the gap should use the SSE surface, which emits a `resync` frame.
    pub fn watch(
        &self,
    ) -> impl futures_util::Stream<Item = crate::watch::WatchEvent> + Send + 'static {
        let conversation_id = self.id.clone();
        let (_, _, rx) = self.harness.watch(&self.id);
        futures_util::stream::unfold(
            (rx, conversation_id),
            |(mut rx, conversation_id)| async move {
                loop {
                    match rx.recv().await {
                        Ok(event) if event.conversation_id() == conversation_id => {
                            return Some((event, (rx, conversation_id)));
                        }
                        // Another conversation's event is never this subscriber's;
                        // a lagged receiver missed events, but the next delivered
                        // event still belongs to this conversation, so keep draining.
                        Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                    }
                }
            },
        )
    }

    #[must_use]
    pub fn usage(&self) -> crate::doc::UsageDoc {
        self.harness.usage(&self.id)
    }

    #[must_use]
    pub fn active_run(&self) -> Option<TaskRecord> {
        self.harness.active_generation_task(&self.id)
    }

    #[must_use]
    pub fn run_status(&self) -> Option<TaskStatus> {
        self.active_run().map(|t| t.status)
    }
}

#[derive(Debug, Clone)]
pub struct SubmissionHandle {
    harness: Arc<Harness>,
    id: String,
}

impl SubmissionHandle {
    pub fn restore(harness: Arc<Harness>, id: String) -> Self {
        Self { harness, id }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Waits until the submission is no longer pending.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Commit`] when the wait is cancelled; the work
    /// itself keeps running.
    pub async fn wait(&self, ctx: &Ctx) -> Result<Submission, HarnessError> {
        loop {
            if let Some(submission) = self.harness.submission(&self.id) {
                if submission.status != SubmissionStatus::Pending {
                    return Ok(submission);
                }
            }
            let notify = self.harness.register_submission_waiter(&self.id);
            tokio::select! {
                () = ctx.cancel.cancelled() => {
                    return Err(HarnessError::Commit("wait cancelled (the work continues)".into()));
                }
                () = notify.notified() => {},
            }
        }
    }

    /// Withdraws the submission while it is still pending.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::SubmissionNotFound`] when the submission is
    /// unknown, or the commit error when the withdrawal cannot be persisted.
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

    #[must_use]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commit::CommitBatch;
    use crate::error::StorageError;
    use crate::harness::HarnessOptions;
    use crate::memory::MemoryStorage;
    use crate::storage::{
        CommittedRecord, OwnershipLease, SessionSnapshot, StorageBackend, StorageCaps,
    };
    use std::sync::atomic::Ordering;

    /// A memory backend that can fail the next submission settlement, so a
    /// reset that cannot settle an inbox submission is reproducible without a
    /// live store.
    #[derive(Default)]
    struct FlakyStorage {
        inner: MemoryStorage,
        fail_settlement: std::sync::atomic::AtomicBool,
    }

    impl FlakyStorage {
        fn fail_next_settlement(&self) {
            self.fail_settlement.store(true, Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl StorageBackend for FlakyStorage {
        async fn commit(&self, batch: CommitBatch, ctx: &Ctx) -> Result<Seq, StorageError> {
            let settles_a_submission = batch
                .submissions
                .iter()
                .any(|submission| matches!(submission.status, SubmissionStatus::Unanswered { .. }));
            if settles_a_submission && self.fail_settlement.swap(false, Ordering::SeqCst) {
                return Err(StorageError::Backend("injected settle failure".into()));
            }
            self.inner.commit(batch, ctx).await
        }

        async fn load(&self, ctx: &Ctx) -> Result<SessionSnapshot, StorageError> {
            self.inner.load(ctx).await
        }

        async fn tail(
            &self,
            since: Seq,
            limit: usize,
            ctx: &Ctx,
        ) -> Result<Vec<CommittedRecord>, StorageError> {
            self.inner.tail(since, limit, ctx).await
        }

        async fn try_acquire_ownership(
            &self,
            owner: &str,
            ttl_ms: u64,
            ctx: &Ctx,
        ) -> Result<OwnershipLease, StorageError> {
            self.inner.try_acquire_ownership(owner, ttl_ms, ctx).await
        }

        async fn refresh_ownership(
            &self,
            owner: &str,
            ttl_ms: u64,
            ctx: &Ctx,
        ) -> Result<OwnershipLease, StorageError> {
            self.inner.refresh_ownership(owner, ttl_ms, ctx).await
        }

        async fn release_ownership(&self, owner: &str, ctx: &Ctx) -> Result<(), StorageError> {
            self.inner.release_ownership(owner, ctx).await
        }

        fn capabilities(&self) -> StorageCaps {
            self.inner.capabilities()
        }
    }

    async fn seeded_harness() -> (Arc<FlakyStorage>, Arc<Harness>, ConversationHandle, String) {
        let ctx = Ctx::new();
        let storage = Arc::new(FlakyStorage::default());
        let harness = Harness::open(storage.clone(), HarnessOptions::default(), &ctx)
            .await
            .expect("the harness opens on memory storage");
        let conversation = harness
            .create_conversation(Ownership::conversation("reset-test"), None, &ctx)
            .await
            .expect("the conversation is created");
        let conversation_id = conversation.id().to_owned();
        let submission_id = "submission-reset-test".to_owned();
        let inbox_submission_id = submission_id.clone();
        let submission = Submission {
            id: submission_id.clone(),
            conversation_id: conversation_id.clone(),
            request_id: None,
            payload: SubmissionPayload::Input {
                content: "queued before the reset".into(),
                attachments: Vec::new(),
            },
            status: SubmissionStatus::Pending,
            trace: None,
            created_at: harness.clock().now(),
        };
        harness
            .commit(
                Box::new(move |tx: &mut Tx| {
                    tx.upsert_submission(submission);
                    tx.doc_set(
                        &conversation_id,
                        DOC_INBOX,
                        serde_json::json!({"items":[{"submission_id":inbox_submission_id,"mode":"steer"}]}),
                    );
                    Ok(())
                }),
                &ctx,
            )
            .await
            .expect("the pending inbox submission is seeded");
        (storage, harness, conversation, submission_id)
    }

    #[tokio::test]
    async fn reset_keeps_inbox_items_whose_submission_could_not_settle() {
        let ctx = Ctx::new();
        let (storage, harness, conversation, submission_id) = seeded_harness().await;

        // The reset entry commits, then the submission settle fails.
        storage.fail_next_settlement();
        conversation
            .reset(None, &ctx)
            .await
            .expect("the reset itself completes");

        let inbox: InboxDoc = harness
            .doc(conversation.id(), DOC_INBOX)
            .and_then(|value| serde_json::from_value(value).ok())
            .expect("the inbox doc exists");
        assert_eq!(
            inbox.items.len(),
            1,
            "an unsettled inbox item is not discarded"
        );
        assert_eq!(inbox.items[0].submission_id, submission_id);
        assert_eq!(
            harness
                .submission(&submission_id)
                .expect("the submission still exists")
                .status,
            SubmissionStatus::Pending,
            "the submission is still retryable instead of stranded"
        );

        // A later reset settles it and clears the inbox.
        conversation
            .reset(None, &ctx)
            .await
            .expect("the retry completes");
        let inbox: InboxDoc = harness
            .doc(conversation.id(), DOC_INBOX)
            .and_then(|value| serde_json::from_value(value).ok())
            .expect("the inbox doc exists");
        assert!(inbox.items.is_empty());
        assert_eq!(
            harness
                .submission(&submission_id)
                .expect("the submission still exists")
                .status,
            SubmissionStatus::Unanswered {
                reason: UnansweredReason::Reset,
                detail: None,
            }
        );
    }
}
