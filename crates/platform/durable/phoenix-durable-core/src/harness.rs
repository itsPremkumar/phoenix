use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::clock::{Clock, TokioClock};
use crate::commit::{CommitBatch, Seq, Tx};
use crate::doc::{
    builtin_doc_specs, AgentConfig, DocSpec, InboxDoc, InboxItem, UsageDoc, DOC_AGENT, DOC_INBOX,
    DOC_LIVE, DOC_PROVIDER, DOC_USAGE,
};
use crate::env::EnvFactory;
use crate::error::{CommitError, HarnessError, StorageError};
use crate::registry::{CommitBuild, DurableRuntime, Registry, ServiceMap};
use crate::storage::{
    DocumentHistoryRow, DocumentRow, EntryRow, SessionSnapshot, StorageBackend,
    CONVERSATION_ROW_ID_ROOT,
};
use crate::task::{
    AbortReason, ConversationRow, Ownership, Submission, SubmissionPayload, SubmissionStatus,
    TaskOptions, TaskOutcome, TaskRecord, TaskStatus, UnansweredReason,
};
use crate::taskdef::{PhaseResult, TaskCtx, TaskFailure};
use crate::watch::{StreamEvent, StreamEventKind, WatchEvent};
use crate::{entry, new_id, Ctx};

const LEASE_TTL_MS: u64 = 30_000;
const TASK_KIND_GENERATION: &str = "px.generation";

pub type ConversationCreatedHook =
    Arc<dyn Fn(&mut Tx, &str) -> Result<(), CommitError> + Send + Sync>;

#[derive(Clone)]
pub struct HarnessOptions {
    pub registry: Arc<Registry>,
    pub services: ServiceMap,
    pub clock: Option<Arc<dyn Clock>>,
    pub env: Option<Arc<dyn EnvFactory>>,
    pub on_report: Option<Arc<dyn ReportListener>>,
    pub on_wake: Option<Arc<dyn WakeSink>>,
    pub settings: DurableSettings,
    pub doc_specs: Vec<DocSpec>,
    pub read_only: bool,
    pub takeover: bool,
    pub owner_id: String,
    pub conversation_created: Option<ConversationCreatedHook>,
}

impl Default for HarnessOptions {
    fn default() -> Self {
        Self {
            registry: Arc::new(Registry::new()),
            services: ServiceMap::new(),
            clock: None,
            env: None,
            on_report: None,
            on_wake: None,
            settings: DurableSettings::default(),
            doc_specs: builtin_doc_specs(),
            read_only: false,
            takeover: false,
            owner_id: format!("harness-{}", new_id()),
            conversation_created: None,
        }
    }
}

impl std::fmt::Debug for HarnessOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarnessOptions")
            .field("settings", &self.settings)
            .field("read_only", &self.read_only)
            .field("takeover", &self.takeover)
            .field("owner_id", &self.owner_id)
            .finish_non_exhaustive()
    }
}

impl HarnessOptions {
    fn doc_spec(&self, kind: &str) -> Option<DocSpec> {
        self.doc_specs.iter().find(|s| s.kind == kind).cloned()
    }
}

#[derive(Default, Clone, Debug)]
pub struct RootOptions {
    pub agent: Option<AgentConfig>,
}

#[derive(Clone, Debug)]
pub struct DurableSettings {
    inner: Arc<RwLock<Settings>>,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub restart_limit: u32,
    pub default_when_busy: crate::conversation::WhenBusy,
    pub after_failed_run: AfterFailedRun,
    pub follow_up_mode: FollowUpMode,
    pub tool_execution_parallel: bool,
    pub stream_timeout_ms: u64,
    pub retry_max: u32,
    pub progress_partial_interval_ms: u64,
    pub persist_within_ms: u64,
    pub compaction: CompactionSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterFailedRun {
    Continue,
    Withdraw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpMode {
    One,
    All,
}

#[derive(Debug, Clone)]
pub struct CompactionSettings {
    pub enabled: bool,
    pub reserve_tokens: u32,
    pub keep_recent_tokens: u32,
    pub background_tokens: u32,
    pub model: Option<crate::doc::ModelRef>,
}

impl Default for CompactionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            reserve_tokens: 16_384,
            keep_recent_tokens: 20_000,
            background_tokens: 32_768,
            model: None,
        }
    }
}

impl Default for DurableSettings {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(Settings {
                restart_limit: 5,
                default_when_busy: crate::conversation::WhenBusy::FollowUp,
                after_failed_run: AfterFailedRun::Continue,
                follow_up_mode: FollowUpMode::One,
                tool_execution_parallel: true,
                stream_timeout_ms: 120_000,
                retry_max: 3,
                progress_partial_interval_ms: 100,
                persist_within_ms: 1_000,
                compaction: CompactionSettings::default(),
            })),
        }
    }
}

impl DurableSettings {
    #[must_use]
    pub fn get(&self) -> Settings {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn update(&self, f: impl FnOnce(&mut Settings)) {
        f(&mut self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    SessionFailed,
    TaskFaulted,
    TaskParked,
    MigrationFailed,
    TaskOutdated,
    TaskError,
    ExtensionError,
    HostError,
    ListenerError,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub kind: ReportKind,
    pub message: String,
    pub task_id: Option<String>,
    pub task_kind: Option<String>,
    pub conversation_id: Option<String>,
    pub extension: Option<String>,
}

#[async_trait::async_trait]
pub trait ReportListener: Send + Sync {
    async fn on_report(&self, report: Report);
}

#[derive(Debug, Clone, Serialize)]
pub struct Wake {
    pub active: bool,
    pub at: Option<i64>,
}

#[async_trait::async_trait]
pub trait WakeSink: Send + Sync {
    async fn on_wake(&self, wake: Wake);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Settled,
    Failed,
}

impl From<CommitError> for HarnessError {
    fn from(error: CommitError) -> Self {
        HarnessError::Commit(error.to_string())
    }
}

struct TaskRuntime {
    cancel: CancellationToken,
    abort_kind: Mutex<Option<AbortReason>>,
}

#[derive(Default)]
struct State {
    conversations: HashMap<String, ConversationRow>,
    entries: HashMap<String, Vec<EntryRow>>,
    doc_history: Vec<DocumentHistoryRow>,
    docs: HashMap<(String, String), DocumentRow>,
    tasks: HashMap<String, TaskRecord>,
    submissions: HashMap<String, Submission>,
    memos: HashMap<(String, String), Value>,
    last_seq: Seq,
}

pub struct Harness {
    storage: Arc<dyn StorageBackend>,
    clock: Arc<dyn Clock>,
    options: HarnessOptions,
    state: RwLock<State>,
    running: Mutex<HashMap<String, Arc<TaskRuntime>>>,
    task_waiters: Mutex<HashMap<String, Vec<Arc<Notify>>>>,
    submission_waiters: Mutex<HashMap<String, Vec<Arc<Notify>>>>,
    wake: Arc<Notify>,
    closed: CancellationToken,
    close_reason: Mutex<Option<CloseReason>>,
    doc_tx: broadcast::Sender<WatchEvent>,
    stream_tx: broadcast::Sender<StreamEvent>,
    stream_seq: AtomicU64,
    scheduler_running: AtomicBool,
    progress_dirty: Mutex<HashMap<String, Value>>,
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("options", &self.options)
            .field("last_seq", &self.last_seq())
            .finish_non_exhaustive()
    }
}

impl Harness {
    /// Opens a harness over `storage`, loading its snapshot and recovering
    /// interrupted tasks.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the snapshot cannot be loaded, the storage
    /// lease cannot be acquired, or recovery cannot be persisted.
    pub async fn open(
        storage: Arc<dyn StorageBackend>,
        options: HarnessOptions,
        ctx: &Ctx,
    ) -> Result<Arc<Self>, HarnessError> {
        let snapshot: SessionSnapshot = storage.load(ctx).await?;

        let mut state = State {
            last_seq: snapshot.last_seq,
            ..State::default()
        };
        for conv in snapshot.conversations {
            state.conversations.insert(conv.id.clone(), conv);
        }
        for row in snapshot.entries {
            state
                .entries
                .entry(row.conversation_id.clone())
                .or_default()
                .push(row);
        }
        for row in snapshot.document_history {
            state.doc_history.push(row);
        }
        for row in snapshot.documents {
            state
                .docs
                .insert((row.conversation_id.clone(), row.kind.clone()), row);
        }
        for task in snapshot.tasks {
            state.tasks.insert(task.id.clone(), task);
        }
        for submission in snapshot.submissions {
            state.submissions.insert(submission.id.clone(), submission);
        }
        for memo in snapshot.memos {
            state.memos.insert((memo.task_id, memo.key), memo.value);
        }

        let (doc_tx, _) = broadcast::channel(1024);
        let (stream_tx, _) = broadcast::channel(4096);

        let harness = Arc::new(Self {
            clock: options
                .clock
                .clone()
                .unwrap_or_else(|| Arc::new(TokioClock)),
            storage,
            options,
            state: RwLock::new(state),
            running: Mutex::new(HashMap::new()),
            task_waiters: Mutex::new(HashMap::new()),
            submission_waiters: Mutex::new(HashMap::new()),
            wake: Arc::new(Notify::new()),
            closed: CancellationToken::new(),
            close_reason: Mutex::new(None),
            doc_tx,
            stream_tx,
            stream_seq: AtomicU64::new(0),
            scheduler_running: AtomicBool::new(false),
            progress_dirty: Mutex::new(HashMap::new()),
        });

        if !harness.options.read_only {
            match harness
                .storage
                .try_acquire_ownership(&harness.options.owner_id, LEASE_TTL_MS, ctx)
                .await
            {
                Ok(_) => {}
                Err(StorageError::AlreadyOwned(owner)) if harness.options.takeover => {
                    warn!(owner = %owner, "durable: taking over storage lease");
                }
                Err(e) => return Err(e.into()),
            }
            harness.recover(ctx).await?;
        }

        info!(last_seq = %harness.last_seq(), "durable: harness open");
        Ok(harness)
    }

    async fn recover(&self, ctx: &Ctx) -> Result<(), HarnessError> {
        let settings = self.options.settings.get();
        let cut_off: Vec<TaskRecord> = {
            let state = self
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state
                .tasks
                .values()
                .filter(|t| t.status == TaskStatus::Running)
                .cloned()
                .collect()
        };
        if cut_off.is_empty() {
            return Ok(());
        }
        let mut tx = Tx::new(self.clock.now());
        for mut task in cut_off {
            task.restarts += 1;
            task.updated_at = self.clock.now();
            if task.abandon_on_restart {
                task.status = TaskStatus::Terminal;
                task.outcome = Some(TaskOutcome::Aborted {
                    reason: AbortReason::Restart,
                });
            } else if task.restarts > settings.restart_limit {
                task.status = TaskStatus::Parked {
                    reason: "restart_limit".into(),
                };
            } else {
                task.status = TaskStatus::Pending;
            }
            let parked = matches!(task.status, TaskStatus::Parked { .. });
            let (task_id, task_kind, conversation_id, restarts) = (
                task.id.clone(),
                task.kind.clone(),
                task.conversation_id.clone(),
                task.restarts,
            );
            tx.upsert_task(task);
            if parked {
                self.report(Report {
                    kind: ReportKind::TaskParked,
                    message: format!("task `{task_id}` parked after {restarts} restarts"),
                    task_id: Some(task_id),
                    task_kind: Some(task_kind),
                    conversation_id,
                    extension: None,
                });
            }
        }
        let batch = self.resolve_batch(tx)?;
        self.write_batch(batch, ctx).await?;
        Ok(())
    }

    pub fn read_only(&self) -> bool {
        self.options.read_only
    }

    pub fn registry(&self) -> &Arc<Registry> {
        &self.options.registry
    }

    pub fn settings(&self) -> &DurableSettings {
        &self.options.settings
    }

    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub fn closed_token(&self) -> CancellationToken {
        self.closed.clone()
    }

    pub fn last_seq(&self) -> Seq {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_seq
    }

    fn report(&self, report: Report) {
        tracing::info!(kind = ?report.kind, task = report.task_id.as_deref().unwrap_or("-"), "{}", report.message);
        if let Some(listener) = &self.options.on_report {
            let listener = listener.clone();
            tokio::spawn(async move { listener.on_report(report).await });
        }
    }

    pub(crate) fn resolve_batch(&self, mut tx: Tx) -> Result<CommitBatch, CommitError> {
        let pending: Vec<(String, String)> = tx
            .pending_doc_versions()
            .iter()
            .map(|(cid, kind, _)| (cid.clone(), kind.clone()))
            .collect();
        {
            let state = self
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let batch = tx.batch_mut();
            for (row, (cid, kind)) in batch.doc_sets.iter_mut().zip(&pending) {
                let history_mode = match self.options.doc_spec(kind).map(|s| s.history) {
                    Some(crate::doc::History::Rewindable) | None if is_rewindable_kind(kind) => {
                        crate::storage::HistoryMode::Rewindable
                    }
                    _ => crate::storage::HistoryMode::Latest,
                };
                row.history_mode = history_mode;
                let next = state
                    .docs
                    .get(&(cid.clone(), kind.clone()))
                    .map_or(1, |d| d.version + 1);
                row.version = next;
                if history_mode == crate::storage::HistoryMode::Rewindable {
                    batch.doc_history.push(DocumentHistoryRow {
                        conversation_id: cid.clone(),
                        kind: kind.clone(),
                        version: next,
                        seq: 0,
                        data: row.data.clone(),
                    });
                }
            }
            for row in &mut batch.doc_inits {
                row.history_mode = if is_rewindable_kind(&row.kind) {
                    crate::storage::HistoryMode::Rewindable
                } else {
                    crate::storage::HistoryMode::Latest
                };
            }
        }
        tx.into_batch()
    }

    /// Builds a transaction with `build`, resolves it and commits it.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::Closed`] when the harness is closed,
    /// [`HarnessError::ReadOnly`] on a read-only harness, or the commit or
    /// storage error when the batch cannot be built or written.
    pub async fn commit(&self, build: CommitBuild, ctx: &Ctx) -> Result<Seq, HarnessError> {
        if self.closed.is_cancelled() {
            return Err(HarnessError::Closed);
        }
        if self.options.read_only {
            return Err(HarnessError::ReadOnly);
        }
        let mut tx = Tx::new(self.clock.now());
        build(&mut tx)?;
        let batch = self.resolve_batch(tx)?;
        self.write_batch(batch, ctx).await
    }

    pub(crate) async fn write_batch(
        &self,
        batch: CommitBatch,
        ctx: &Ctx,
    ) -> Result<Seq, HarnessError> {
        if batch.is_empty() {
            return Ok(self.last_seq());
        }
        let seq = self.storage.commit(batch.clone(), ctx).await?;
        self.apply(seq, &batch);
        self.publish(&batch);
        self.wake.notify_one();
        Ok(seq)
    }

    fn apply(&self, seq: Seq, batch: &CommitBatch) {
        let mut settled_tasks: Vec<String> = Vec::new();
        let mut settled_submissions: Vec<String> = Vec::new();
        {
            let mut state = self
                .state
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for conv in &batch.conversations {
                state.conversations.insert(conv.id.clone(), conv.clone());
            }
            for mut row in batch.entries.clone() {
                row.seq = seq;
                state
                    .entries
                    .entry(row.conversation_id.clone())
                    .or_default()
                    .push(row);
            }
            for init in &batch.doc_inits {
                state
                    .docs
                    .entry((init.conversation_id.clone(), init.kind.clone()))
                    .or_insert_with(|| init.clone());
            }
            for set in &batch.doc_sets {
                if set.history_mode == crate::storage::HistoryMode::Rewindable {
                    state.doc_history.push(DocumentHistoryRow {
                        conversation_id: set.conversation_id.clone(),
                        kind: set.kind.clone(),
                        version: set.version,
                        seq,
                        data: set.data.clone(),
                    });
                }
                state
                    .docs
                    .insert((set.conversation_id.clone(), set.kind.clone()), set.clone());
            }
            for task in &batch.tasks {
                if task.status == TaskStatus::Terminal {
                    settled_tasks.push(task.id.clone());
                }
                state.tasks.insert(task.id.clone(), task.clone());
            }
            for submission in &batch.submissions {
                if submission.status != SubmissionStatus::Pending {
                    settled_submissions.push(submission.id.clone());
                }
                state
                    .submissions
                    .insert(submission.id.clone(), submission.clone());
            }
            for memo in &batch.memos {
                state
                    .memos
                    .entry((memo.task_id.clone(), memo.key.clone()))
                    .or_insert_with(|| memo.value.clone());
            }
            state.last_seq = seq;
        }
        for id in settled_tasks {
            let waiters = self
                .task_waiters
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_mut(&id)
                .map(std::mem::take);
            if let Some(waiters) = waiters {
                for waiter in waiters {
                    waiter.notify_waiters();
                }
            }
        }
        for id in settled_submissions {
            let waiters = self
                .submission_waiters
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get_mut(&id)
                .map(std::mem::take);
            if let Some(waiters) = waiters {
                for waiter in waiters {
                    waiter.notify_waiters();
                }
            }
        }
    }

    fn publish(&self, batch: &CommitBatch) {
        for row in &batch.entries {
            if self
                .doc_tx
                .send(WatchEvent::Entry {
                    conversation_id: row.conversation_id.clone(),
                    entry: row.entry.clone(),
                })
                .is_err()
            {
                // A broadcast send fails only when no subscriber is listening.
            }
        }
        for doc in &batch.doc_sets {
            if self
                .doc_tx
                .send(WatchEvent::Doc {
                    conversation_id: doc.conversation_id.clone(),
                    kind: doc.kind.clone(),
                    version: doc.version,
                    data: doc.data.clone(),
                })
                .is_err()
            {
                // A broadcast send fails only when no subscriber is listening.
            }
        }
    }

    pub fn emit_stream_event(&self, conversation_id: &str, kind: StreamEventKind, payload: Value) {
        let seq = self.stream_seq.fetch_add(1, Ordering::Relaxed);
        if self
            .stream_tx
            .send(StreamEvent {
                seq,
                conversation_id: conversation_id.to_string(),
                kind,
                payload,
            })
            .is_err()
        {
            // A broadcast send fails only when no subscriber is listening.
        }
    }

    /// Ensures the root conversation exists and returns a handle to it.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the root conversation cannot be created.
    pub async fn root(
        self: &Arc<Self>,
        ctx: &Ctx,
        options: RootOptions,
    ) -> Result<crate::conversation::ConversationHandle, HarnessError> {
        self.ensure_conversation(CONVERSATION_ROW_ID_ROOT, options, ctx)
            .await?;
        Ok(self.conversation(CONVERSATION_ROW_ID_ROOT))
    }

    pub fn conversation(
        self: &Arc<Self>,
        id: impl Into<String>,
    ) -> crate::conversation::ConversationHandle {
        crate::conversation::ConversationHandle {
            harness: self.clone(),
            id: id.into(),
        }
    }

    /// Creates a new conversation and returns a handle to it.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the conversation document cannot be
    /// initialized or committed.
    pub async fn create_conversation(
        self: &Arc<Self>,
        ownership: Ownership,
        agent: Option<AgentConfig>,
        ctx: &Ctx,
    ) -> Result<crate::conversation::ConversationHandle, HarnessError> {
        let id = new_id();
        self.ensure_conversation_inner(&id, Some(ownership), agent, ctx)
            .await?;
        Ok(self.conversation(id))
    }

    /// Creates conversation `id` if it does not exist yet.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the conversation document cannot be
    /// initialized or committed.
    pub async fn ensure_conversation(
        self: &Arc<Self>,
        id: &str,
        options: RootOptions,
        ctx: &Ctx,
    ) -> Result<(), HarnessError> {
        self.ensure_conversation_inner(
            id,
            Some(Ownership::Conversation { id: id.to_string() }),
            options.agent,
            ctx,
        )
        .await
    }

    async fn ensure_conversation_inner(
        self: &Arc<Self>,
        id: &str,
        ownership: Option<Ownership>,
        agent: Option<AgentConfig>,
        ctx: &Ctx,
    ) -> Result<(), HarnessError> {
        let exists = self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .conversations
            .contains_key(id);
        if exists {
            return Ok(());
        }
        let mut tx = Tx::new(self.clock.now());
        tx.create_conversation(
            id.to_string(),
            ownership.unwrap_or_else(|| Ownership::Conversation { id: id.to_string() }),
        );
        let agent_doc = serde_json::to_value(agent.unwrap_or_default())
            .map_err(|error| HarnessError::Commit(format!("agent doc: {error}")))?;
        tx.doc_init(id, DOC_AGENT, agent_doc);
        tx.doc_init(
            id,
            DOC_PROVIDER,
            serde_json::json!({ "session_id": new_id() }),
        );
        tx.doc_init(id, DOC_LIVE, serde_json::json!({}));
        let inbox_doc = serde_json::to_value(InboxDoc::default())
            .map_err(|error| HarnessError::Commit(format!("inbox doc: {error}")))?;
        tx.doc_init(id, DOC_INBOX, inbox_doc);
        let usage_doc = serde_json::to_value(UsageDoc::default())
            .map_err(|error| HarnessError::Commit(format!("usage doc: {error}")))?;
        tx.doc_init(id, DOC_USAGE, usage_doc);
        if let Some(hook) = &self.options.conversation_created {
            hook(&mut tx, id)?;
        }
        let batch = self.resolve_batch(tx)?;
        self.write_batch(batch, ctx).await?;
        Ok(())
    }

    pub fn doc(&self, conversation_id: &str, kind: &str) -> Option<Value> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .docs
            .get(&(conversation_id.to_string(), kind.to_string()))
            .map(|d| d.data.clone())
    }

    pub fn doc_row(&self, conversation_id: &str, kind: &str) -> Option<DocumentRow> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .docs
            .get(&(conversation_id.to_string(), kind.to_string()))
            .cloned()
    }

    pub fn snapshot_doc_as_of(
        &self,
        conversation_id: &str,
        kind: &str,
        at_seq: Seq,
    ) -> Option<Value> {
        let state = self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state
            .doc_history
            .iter()
            .filter(|h| h.conversation_id == conversation_id && h.kind == kind && h.seq <= at_seq)
            .max_by_key(|h| (h.seq, h.version))
            .map(|h| h.data.clone())
    }

    pub fn entries_since_reset(&self, conversation_id: &str) -> Vec<entry::Entry> {
        let state = self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let rows = state
            .entries
            .get(conversation_id)
            .cloned()
            .unwrap_or_default();
        let start = rows
            .iter()
            .rposition(|r| r.entry.kind == entry::Entry::RESET)
            .map_or(0, |i| i + 1);
        rows.iter().skip(start).map(|r| r.entry.clone()).collect()
    }

    pub fn all_entries(&self, conversation_id: &str) -> Vec<entry::Entry> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries
            .get(conversation_id)
            .map(|rows| rows.iter().map(|r| r.entry.clone()).collect())
            .unwrap_or_default()
    }

    pub fn task(&self, task_id: &str) -> Option<TaskRecord> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tasks
            .get(task_id)
            .cloned()
    }

    pub fn tasks(&self) -> Vec<TaskRecord> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tasks
            .values()
            .cloned()
            .collect()
    }

    pub fn submission(&self, submission_id: &str) -> Option<Submission> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .submissions
            .get(submission_id)
            .cloned()
    }

    pub fn find_submission_by_request(
        &self,
        conversation_id: &str,
        request_id: &str,
    ) -> Option<Submission> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .submissions
            .values()
            .find(|s| {
                s.conversation_id == conversation_id && s.request_id.as_deref() == Some(request_id)
            })
            .cloned()
    }

    pub fn memo(&self, task_id: &str, key: &str) -> Option<Value> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .memos
            .get(&(task_id.to_string(), key.to_string()))
            .cloned()
    }

    pub fn usage(&self, conversation_id: &str) -> UsageDoc {
        self.doc(conversation_id, DOC_USAGE)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn task_graph(&self) -> Vec<TaskRecord> {
        self.tasks()
    }

    pub fn active_generation_task(&self, conversation_id: &str) -> Option<TaskRecord> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tasks
            .values()
            .find(|t| {
                t.kind == TASK_KIND_GENERATION
                    && t.conversation_id.as_deref() == Some(conversation_id)
                    && t.status != TaskStatus::Terminal
            })
            .cloned()
    }

    pub fn conversation_ids(&self) -> Vec<String> {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .conversations
            .keys()
            .cloned()
            .collect()
    }

    /// Queues a generation task for `submission_id` and returns its task id.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::UnknownTaskKind`] when no generation task spec
    /// is registered, or the commit error when the task cannot be persisted.
    pub async fn start_run(
        self: &Arc<Self>,
        conversation_id: &str,
        submission_id: &str,
        ctx: &Ctx,
    ) -> Result<String, HarnessError> {
        if self
            .options
            .registry
            .task_spec(TASK_KIND_GENERATION)
            .is_none()
        {
            return Err(HarnessError::UnknownTaskKind(
                TASK_KIND_GENERATION.to_string(),
            ));
        }
        let mut tx = Tx::new(self.clock.now());
        let task = generation_task_record(conversation_id, submission_id, self.clock.now());
        let task_id = task.id.clone();
        tx.upsert_task(task);
        let batch = self.resolve_batch(tx)?;
        self.write_batch(batch, ctx).await?;
        Ok(task_id)
    }

    /// Persists a pending task record and returns its id.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the task record cannot be committed.
    pub async fn spawn_task_record(
        &self,
        kind: &str,
        owner: Ownership,
        conversation_id: Option<String>,
        checkpoint: Value,
        options: TaskOptions,
        ctx: &Ctx,
    ) -> Result<String, HarnessError> {
        let spec_version = self
            .options
            .registry
            .task_spec(kind)
            .map_or(1, |s| s.version);
        let now = self.clock.now();
        let record = TaskRecord {
            id: new_id(),
            kind: kind.to_string(),
            kind_version: spec_version,
            owner,
            conversation_id,
            status: TaskStatus::Pending,
            checkpoint,
            current_phase: None,
            background: options.background,
            abandon_on_restart: options.abandon_on_restart,
            restarts: 0,
            outcome: None,
            trace: options.trace,
            created_at: now,
            updated_at: now,
        };
        let id = record.id.clone();
        let batch = {
            let mut tx = Tx::new(now);
            tx.upsert_task(record);
            self.resolve_batch(tx)?
        };
        self.write_batch(batch, ctx).await?;
        Ok(id)
    }

    pub fn register_submission_waiter(&self, submission_id: &str) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        self.submission_waiters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(submission_id.to_string())
            .or_default()
            .push(notify.clone());
        notify
    }

    pub fn register_task_waiter(&self, task_id: &str) -> Arc<Notify> {
        let notify = Arc::new(Notify::new());
        self.task_waiters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(task_id.to_string())
            .or_default()
            .push(notify.clone());
        notify
    }

    pub async fn wait_task(&self, task_id: &str, cancel: &CancellationToken) -> Option<TaskRecord> {
        loop {
            if let Some(task) = self.task(task_id) {
                if task.status == TaskStatus::Terminal {
                    return Some(task);
                }
            }
            let notify = self.register_task_waiter(task_id);
            tokio::select! {
                () = cancel.cancelled() => return None,
                () = notify.notified() => {},
            }
        }
    }

    /// Persists a new status for a submission.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::SubmissionNotFound`] when the submission is
    /// unknown, or the commit error when the update cannot be persisted.
    pub async fn settle_submission(
        &self,
        submission_id: &str,
        status: SubmissionStatus,
        ctx: &Ctx,
    ) -> Result<(), HarnessError> {
        let mut submission = self
            .submission(submission_id)
            .ok_or_else(|| HarnessError::SubmissionNotFound(submission_id.to_string()))?;
        submission.status = status;
        let batch = {
            let mut tx = Tx::new(self.clock.now());
            tx.upsert_submission(submission);
            self.resolve_batch(tx)?
        };
        self.write_batch(batch, ctx).await?;
        Ok(())
    }

    /// Moves inbox submissions matching `mode` into conversation entries.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError`] when the inbox document cannot be serialized
    /// or the resulting batch cannot be committed.
    pub async fn drain_inbox(
        &self,
        conversation_id: &str,
        mode: &str,
        ctx: &Ctx,
    ) -> Result<Vec<Submission>, HarnessError> {
        let inbox: InboxDoc = self
            .doc(conversation_id, DOC_INBOX)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let mut drained: Vec<Submission> = Vec::new();
        let mut kept: Vec<InboxItem> = Vec::new();
        let mut tx = Tx::new(self.clock.now());
        for item in inbox.items {
            if item.mode == mode {
                if let Some(submission) = self.submission(&item.submission_id) {
                    if let SubmissionPayload::Input {
                        content,
                        attachments,
                    } = &submission.payload
                    {
                        tx.entry(
                            conversation_id,
                            entry::Entry::USER,
                            entry::EntryData::User {
                                content: content.clone(),
                                attachments: attachments.clone(),
                                request_id: submission.request_id.clone(),
                            },
                        );
                        drained.push(submission);
                    }
                }
            } else {
                kept.push(item);
            }
        }
        if drained.is_empty() {
            return Ok(drained);
        }
        let inbox_doc = serde_json::to_value(InboxDoc { items: kept })
            .map_err(|error| HarnessError::Commit(format!("inbox doc: {error}")))?;
        tx.doc_set(conversation_id, DOC_INBOX, inbox_doc);
        let batch = self.resolve_batch(tx)?;
        self.write_batch(batch, ctx).await?;
        Ok(drained)
    }

    pub(crate) async fn settle_run(
        &self,
        conversation_id: &str,
        generation_task: &TaskRecord,
        outcome: &TaskOutcome,
    ) {
        let settings = self.options.settings.get();
        let submission_id = generation_task
            .checkpoint
            .get("submission_id")
            .and_then(Value::as_str);

        let mut tx = Tx::new(self.clock.now());

        if let Some(sid) = submission_id {
            if let Some(mut submission) = self.submission(sid) {
                submission.status = submission_status_for_outcome(outcome);
                tx.upsert_submission(submission);
            }
        }

        let inbox: InboxDoc = self
            .doc(conversation_id, DOC_INBOX)
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();

        let failed = !matches!(outcome, TaskOutcome::Completed { .. });
        let disposition = inbox_disposition(&settings, failed, &inbox);

        self.queue_next_runs(&mut tx, conversation_id, &disposition.next_runs);
        if (!disposition.next_runs.is_empty() || failed)
            && !queue_inbox_rewrite(&mut tx, conversation_id, disposition.remaining)
        {
            return;
        }
        self.queue_withdrawn(&mut tx, &disposition.withdrawn);

        let Ok(batch) = self.resolve_batch(tx) else {
            warn!("durable: settle run batch resolution failed");
            return;
        };
        if let Err(error) = self.write_batch(batch, &Ctx::background()).await {
            warn!(%error, "durable: settle run write failed");
        }
    }

    /// Queues an entry and a follow-up generation task for each submission
    /// that starts its own run next.
    fn queue_next_runs(&self, tx: &mut Tx, conversation_id: &str, next_runs: &[String]) {
        for sid in next_runs {
            if let Some(submission) = self.submission(sid) {
                if let SubmissionPayload::Input {
                    content,
                    attachments,
                } = &submission.payload
                {
                    tx.entry(
                        conversation_id,
                        entry::Entry::USER,
                        entry::EntryData::User {
                            content: content.clone(),
                            attachments: attachments.clone(),
                            request_id: submission.request_id.clone(),
                        },
                    );
                    tx.upsert_task(generation_task_record(
                        conversation_id,
                        sid,
                        self.clock.now(),
                    ));
                }
            }
        }
    }

    /// Marks withdrawn submissions as unanswered after a failed run.
    fn queue_withdrawn(&self, tx: &mut Tx, withdrawn: &[String]) {
        for sid in withdrawn {
            if let Some(mut submission) = self.submission(sid) {
                submission.status = SubmissionStatus::Unanswered {
                    reason: UnansweredReason::RunFailed,
                    detail: Some("withdrawn after failed run".into()),
                };
                tx.upsert_submission(submission);
            }
        }
    }

    pub fn resume(self: &Arc<Self>) {
        if self.options.read_only {
            return;
        }
        if self.scheduler_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let flusher = self.clone();
        tokio::spawn(async move { flusher.progress_flusher().await });
        let harness = self.clone();
        tokio::spawn(async move { harness.scheduler_loop().await });
    }

    pub async fn run_until_closed(self: Arc<Self>) -> CloseReason {
        self.resume();
        self.closed.cancelled().await;
        for _ in 0..100 {
            if self
                .running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        self.close_reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unwrap_or(CloseReason::Settled)
    }

    /// Cancels the harness, flushes pending progress and releases the storage
    /// lease.
    ///
    /// # Errors
    ///
    /// Returns the storage error when the ownership lease cannot be released.
    pub async fn close(&self, ctx: &Ctx) -> Result<(), HarnessError> {
        if self
            .close_reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
        {
            return Ok(());
        }
        *self
            .close_reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(CloseReason::Settled);
        self.closed.cancel();
        self.flush_progress(ctx).await;
        if !self.options.read_only {
            self.storage
                .release_ownership(&self.options.owner_id, ctx)
                .await?;
        }
        info!("durable: harness closed");
        Ok(())
    }

    fn fail(&self, message: String) {
        *self
            .close_reason
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(CloseReason::Failed);
        self.report(Report {
            kind: ReportKind::SessionFailed,
            message,
            task_id: None,
            task_kind: None,
            conversation_id: None,
            extension: None,
        });
        self.closed.cancel();
    }

    async fn scheduler_loop(self: Arc<Self>) {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(100));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_refresh = std::time::Instant::now();
        loop {
            tokio::select! {
                () = self.closed.cancelled() => break,
                () = self.wake.notified() => {},
                _ = ticker.tick() => {},
            }
            if last_refresh.elapsed() > std::time::Duration::from_millis(LEASE_TTL_MS) / 3 {
                if let Err(error) = self
                    .storage
                    .refresh_ownership(&self.options.owner_id, LEASE_TTL_MS, &Ctx::background())
                    .await
                {
                    warn!(%error, "durable: ownership refresh failed");
                }
                last_refresh = std::time::Instant::now();
            }
            self.drive_due();
        }
    }

    fn drive_due(self: &Arc<Self>) {
        let now = self.clock.now();
        let ready: Vec<TaskRecord> = {
            let state = self
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state
                .tasks
                .values()
                .filter(|t| match &t.status {
                    TaskStatus::Pending => true,
                    TaskStatus::Sleeping { until } => *until <= now,
                    TaskStatus::Waiting { on } => on.iter().all(|id| {
                        state
                            .tasks
                            .get(id)
                            .is_some_and(|c| c.status == TaskStatus::Terminal)
                    }),
                    _ => false,
                })
                .cloned()
                .collect()
        };
        for task in ready {
            if self
                .running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&task.id)
            {
                continue;
            }
            if self.closed.is_cancelled() {
                break;
            }
            let runtime = Arc::new(TaskRuntime {
                cancel: CancellationToken::new(),
                abort_kind: Mutex::new(None),
            });
            self.running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(task.id.clone(), runtime.clone());
            let harness = self.clone();
            tokio::spawn(async move {
                harness.drive_task(task, runtime).await;
            });
        }
    }

    fn build_task_ctx(self: &Arc<Self>, task: &TaskRecord, runtime: &Arc<TaskRuntime>) -> TaskCtx {
        let durable: Arc<dyn DurableRuntime> = Arc::new(BoundRuntime {
            harness: Arc::downgrade(self),
            task_id: task.id.clone(),
            conversation_id: task.conversation_id.clone(),
        });
        TaskCtx {
            runtime: durable,
            task: task.clone(),
            cancel: runtime.cancel.clone(),
            checkpoint: task.checkpoint.clone(),
            clock: self.clock.clone(),
            services: self.options.services.clone(),
            resumed_after_restart: task.restarts > 0,
        }
    }

    async fn commit_task_update(&self, task: TaskRecord) -> Result<Seq, HarnessError> {
        let batch = {
            let mut tx = Tx::new(self.clock.now());
            tx.upsert_task(task);
            self.resolve_batch(tx)?
        };
        self.write_batch(batch, &Ctx::background()).await
    }

    /// Commits a task update, logging a warning instead of failing the caller.
    async fn commit_task_update_logged(&self, task: TaskRecord) {
        if let Err(error) = self.commit_task_update(task).await {
            warn!(%error, "durable: task update commit failed");
        }
    }

    async fn drive_task(self: Arc<Self>, task: TaskRecord, runtime: Arc<TaskRuntime>) {
        let Some(spec) = self.options.registry.task_spec(&task.kind) else {
            let mut failed = task.clone();
            failed.status = TaskStatus::Terminal;
            failed.outcome = Some(TaskOutcome::Failed {
                error: format!("unknown task kind `{}`", task.kind),
            });
            self.commit_task_update_logged(failed.clone()).await;
            self.report(Report {
                kind: ReportKind::TaskError,
                message: format!("unknown task kind `{}`", task.kind),
                task_id: Some(task.id.clone()),
                task_kind: Some(task.kind.clone()),
                conversation_id: task.conversation_id.clone(),
                extension: None,
            });
            self.finish_drive(&task.id);
            return;
        };

        if spec.version != task.kind_version {
            let mut failed = task.clone();
            failed.status = TaskStatus::Terminal;
            failed.outcome = Some(TaskOutcome::Failed {
                error: format!(
                    "checkpoint version {} incompatible with definition version {}",
                    task.kind_version, spec.version
                ),
            });
            self.commit_task_update_logged(failed).await;
            self.report(Report {
                kind: ReportKind::MigrationFailed,
                message: format!("task `{}` checkpoint/version mismatch", task.id),
                task_id: Some(task.id.clone()),
                task_kind: Some(task.kind.clone()),
                conversation_id: task.conversation_id.clone(),
                extension: None,
            });
            self.finish_drive(&task.id);
            return;
        }

        let mut idx = task
            .current_phase
            .as_deref()
            .and_then(|name| spec.phases.iter().position(|p| p.name == name))
            .unwrap_or(0);

        while let Some(latest) = self.task(&task.id) {
            let ctx = self.build_task_ctx(&latest, &runtime);
            let Some(phase) = spec.phases.get(idx) else {
                break;
            };

            let result: Result<PhaseResult, TaskFailure> = tokio::select! {
                () = runtime.cancel.cancelled() => Err(TaskFailure::cancelled()),
                result = (phase.run)(ctx.clone()) => result,
            };

            let cancelled = matches!(&result, Err(f) if f.is_cancelled());

            match result {
                Ok(PhaseResult::Continue { checkpoint }) => {
                    idx = (idx + 1) % spec.phases.len();
                    let Some(next_phase) = spec.phases.get(idx) else {
                        break;
                    };
                    let mut updated = self.task(&task.id).unwrap_or_else(|| task.clone());
                    updated.status = TaskStatus::Running;
                    updated.current_phase = Some(next_phase.name.to_string());
                    updated.checkpoint = checkpoint;
                    updated.restarts = 0;
                    updated.updated_at = self.clock.now();
                    if self.commit_task_update(updated).await.is_err() {
                        self.fail(format!("task `{}` progress commit failed", task.id));
                        break;
                    }
                }
                Ok(PhaseResult::Terminal(outcome)) => {
                    self.finish_task(&task, outcome).await;
                    break;
                }
                Ok(PhaseResult::Sleep { until, checkpoint }) => {
                    let mut updated = self.task(&task.id).unwrap_or_else(|| task.clone());
                    updated.status = TaskStatus::Sleeping { until };
                    updated.current_phase = spec.phases.get(idx).map(|p| p.name.to_string());
                    updated.checkpoint = checkpoint;
                    updated.updated_at = self.clock.now();
                    self.commit_task_update_logged(updated).await;
                    if let Some(wake) = &self.options.on_wake {
                        wake.on_wake(Wake {
                            active: false,
                            at: Some(until),
                        })
                        .await;
                    }
                    break;
                }
                Ok(PhaseResult::Wait { on, checkpoint }) => {
                    let next = (idx + 1) % spec.phases.len();
                    let mut updated = self.task(&task.id).unwrap_or_else(|| task.clone());
                    updated.status = TaskStatus::Waiting { on };
                    updated.current_phase = spec.phases.get(next).map(|p| p.name.to_string());
                    updated.checkpoint = checkpoint;
                    updated.updated_at = self.clock.now();
                    self.commit_task_update_logged(updated).await;
                    break;
                }
                Err(_) if cancelled => {
                    let reason = runtime
                        .abort_kind
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .unwrap_or(AbortReason::Requested);
                    if let Some(abort) = &spec.abort {
                        let latest = self.task(&task.id).unwrap_or_else(|| task.clone());
                        let ctx = self.build_task_ctx(&latest, &runtime);
                        abort(ctx).await;
                    }
                    let updated = self.task(&task.id).unwrap_or_else(|| task.clone());
                    let outcome = TaskOutcome::Aborted { reason };
                    let updated = self.persist_terminal(updated, &outcome).await;
                    self.settle_generation(&updated, &outcome).await;
                    break;
                }
                Err(failure) => {
                    let updated = self.task(&task.id).unwrap_or_else(|| task.clone());
                    let outcome = TaskOutcome::Failed {
                        error: failure.message.clone(),
                    };
                    let updated = self.persist_terminal(updated, &outcome).await;
                    self.report(Report {
                        kind: ReportKind::TaskFaulted,
                        message: format!(
                            "task `{}` ({}) failed: {}",
                            task.id, task.kind, failure.message
                        ),
                        task_id: Some(task.id.clone()),
                        task_kind: Some(task.kind.clone()),
                        conversation_id: task.conversation_id.clone(),
                        extension: None,
                    });
                    self.settle_generation(&updated, &outcome).await;
                    break;
                }
            }
        }
        self.finish_drive(&task.id);
    }

    /// Marks a task terminal, persists it and returns the persisted record.
    async fn persist_terminal(&self, mut task: TaskRecord, outcome: &TaskOutcome) -> TaskRecord {
        task.status = TaskStatus::Terminal;
        task.outcome = Some(outcome.clone());
        task.updated_at = self.clock.now();
        self.commit_task_update_logged(task.clone()).await;
        task
    }

    /// Settles the run bound to a generation task once it reached a terminal state.
    async fn settle_generation(&self, task: &TaskRecord, outcome: &TaskOutcome) {
        if task.kind == TASK_KIND_GENERATION {
            if let Some(conversation_id) = &task.conversation_id {
                self.settle_run(conversation_id, task, outcome).await;
            }
        }
    }

    async fn finish_task(&self, task: &TaskRecord, outcome: TaskOutcome) {
        let updated = self.task(&task.id).unwrap_or_else(|| task.clone());
        let updated = self.persist_terminal(updated, &outcome).await;
        self.settle_generation(&updated, &outcome).await;
    }

    fn finish_drive(&self, task_id: &str) {
        if let Some(waiters) = self
            .task_waiters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(task_id)
        {
            for waiter in waiters.drain(..) {
                waiter.notify_waiters();
            }
        }
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(task_id);
        self.wake.notify_one();
    }

    /// Aborts a task and cascades the abort to its children.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::TaskNotFound`] when the task is unknown, or the
    /// commit error when the abort state cannot be persisted.
    pub async fn abort_task(&self, task_id: &str) -> Result<(), HarnessError> {
        let task = self
            .task(task_id)
            .ok_or_else(|| HarnessError::TaskNotFound(task_id.to_string()))?;
        if task.status == TaskStatus::Terminal {
            return Ok(());
        }
        self.cascade_abort_children(task_id).await;
        let runtime = {
            self.running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(task_id)
                .cloned()
        };
        if let Some(runtime) = runtime {
            *runtime
                .abort_kind
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(AbortReason::Requested);
            runtime.cancel.cancel();
        } else {
            let mut updated = task.clone();
            updated.status = TaskStatus::Terminal;
            updated.outcome = Some(TaskOutcome::Aborted {
                reason: AbortReason::Requested,
            });
            updated.updated_at = self.clock.now();
            let was_generation = updated.kind == TASK_KIND_GENERATION;
            let cid = updated.conversation_id.clone();
            self.commit_task_update(updated.clone()).await?;
            if was_generation {
                if let Some(cid) = &cid {
                    self.settle_run(
                        cid,
                        &updated,
                        &TaskOutcome::Aborted {
                            reason: AbortReason::Requested,
                        },
                    )
                    .await;
                }
            }
        }
        Ok(())
    }

    async fn cascade_abort_children(&self, parent_task_id: &str) {
        let children: Vec<TaskRecord> = {
            let state = self
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state
                .tasks
                .values()
                .filter(|t| {
                    !t.background
                        && t.status != TaskStatus::Terminal
                        && matches!(&t.owner, Ownership::Task { id } if id == parent_task_id)
                })
                .cloned()
                .collect()
        };
        for child in children {
            let live = self
                .running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&child.id)
                .cloned();
            if let Some(runtime) = live {
                *runtime
                    .abort_kind
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(AbortReason::ParentAborted);
                runtime.cancel.cancel();
            } else {
                let mut updated = child.clone();
                updated.status = TaskStatus::Terminal;
                updated.outcome = Some(TaskOutcome::Aborted {
                    reason: AbortReason::ParentAborted,
                });
                updated.updated_at = self.clock.now();
                self.commit_task_update_logged(updated).await;
            }
        }
    }

    /// Re-queues a parked task.
    ///
    /// # Errors
    ///
    /// Returns [`HarnessError::TaskNotFound`] when the task is unknown, or the
    /// commit error when the new state cannot be persisted.
    pub async fn retry_task(&self, task_id: &str) -> Result<(), HarnessError> {
        let mut task = self
            .task(task_id)
            .ok_or_else(|| HarnessError::TaskNotFound(task_id.to_string()))?;
        if !matches!(task.status, TaskStatus::Parked { .. }) {
            return Ok(());
        }
        task.status = TaskStatus::Pending;
        task.restarts = 0;
        task.updated_at = self.clock.now();
        self.commit_task_update(task).await?;
        Ok(())
    }

    /// Snapshot plus the process-global live feed for one conversation.
    ///
    /// The returned receiver carries events for every conversation in the
    /// process; a subscriber must keep only events whose
    /// [`crate::watch::WatchEvent::conversation_id`] matches `conversation_id`.
    pub fn watch(
        &self,
        conversation_id: &str,
    ) -> (
        Vec<entry::Entry>,
        HashMap<String, Value>,
        broadcast::Receiver<WatchEvent>,
    ) {
        let snapshot_entries = self.entries_since_reset(conversation_id);
        let docs: HashMap<String, Value> = self
            .state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .docs
            .iter()
            .filter(|((cid, _), _)| cid == conversation_id)
            .map(|((_, kind), row)| (kind.clone(), row.data.clone()))
            .collect();
        (snapshot_entries, docs, self.doc_tx.subscribe())
    }

    pub fn watch_events(&self) -> broadcast::Receiver<StreamEvent> {
        self.stream_tx.subscribe()
    }

    pub fn emit_progress(&self, conversation_id: &str, chunk: Value) {
        let mut dirty = self
            .progress_dirty
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = dirty
            .entry(conversation_id.to_string())
            .or_insert_with(|| serde_json::json!({ "chunks": [] }));
        if let Some(arr) = entry.get_mut("chunks").and_then(|c| c.as_array_mut()) {
            arr.push(chunk);
        }
    }

    async fn flush_progress(&self, ctx: &Ctx) {
        let pending: Vec<(String, Value)> = {
            let mut dirty = self
                .progress_dirty
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            dirty.drain().collect()
        };
        for (cid, data) in pending {
            let batch = {
                let mut tx = Tx::new(self.clock.now());
                tx.doc_set(&cid, DOC_LIVE, data);
                match self.resolve_batch(tx) {
                    Ok(batch) => batch,
                    Err(_) => continue,
                }
            };
            if let Err(error) = self.write_batch(batch, ctx).await {
                warn!(%error, "durable: progress flush failed");
            }
        }
    }

    async fn progress_flusher(&self) {
        let interval = self
            .options
            .settings
            .get()
            .progress_partial_interval_ms
            .max(10);
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(interval));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                () = self.closed.cancelled() => break,
                _ = ticker.tick() => {},
            }
            let dirty = !self
                .progress_dirty
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty();
            if dirty {
                self.flush_progress(&Ctx::background()).await;
            }
        }
    }

    /// Reads committed records after `since`, up to `limit`.
    ///
    /// # Errors
    ///
    /// Returns the storage error when the journal cannot be read.
    pub async fn journal_tail(
        &self,
        since: Seq,
        limit: usize,
        ctx: &Ctx,
    ) -> Result<Vec<crate::storage::CommittedRecord>, StorageError> {
        self.storage.tail(since, limit, ctx).await
    }
}

fn is_rewindable_kind(kind: &str) -> bool {
    kind == DOC_AGENT
}

fn generation_task_record(conversation_id: &str, submission_id: &str, now: i64) -> TaskRecord {
    TaskRecord {
        id: new_id(),
        kind: TASK_KIND_GENERATION.to_string(),
        kind_version: 1,
        owner: Ownership::Conversation {
            id: conversation_id.to_string(),
        },
        conversation_id: Some(conversation_id.to_string()),
        status: TaskStatus::Pending,
        checkpoint: serde_json::json!({ "submission_id": submission_id, "round": 0 }),
        current_phase: None,
        background: false,
        abandon_on_restart: false,
        restarts: 0,
        outcome: None,
        trace: None,
        created_at: now,
        updated_at: now,
    }
}

/// How a settled run redistributes the inbox items.
struct InboxDisposition {
    /// Items left in the inbox (kept when a failed run continues).
    remaining: Vec<InboxItem>,
    /// Submission ids withdrawn after a failed run.
    withdrawn: Vec<String>,
    /// Submission ids that start their own run next.
    next_runs: Vec<String>,
}

fn inbox_disposition(settings: &Settings, failed: bool, inbox: &InboxDoc) -> InboxDisposition {
    let mut disposition = InboxDisposition {
        remaining: Vec::new(),
        withdrawn: Vec::new(),
        next_runs: Vec::new(),
    };
    if failed && settings.after_failed_run == AfterFailedRun::Withdraw {
        disposition.withdrawn = inbox
            .items
            .iter()
            .map(|item| item.submission_id.clone())
            .collect();
    } else if !failed {
        disposition.next_runs = inbox
            .items
            .iter()
            .filter(|item| !item.submission_id.is_empty())
            .map(|item| item.submission_id.clone())
            .collect();
    } else {
        disposition.remaining.clone_from(&inbox.items);
    }
    disposition
}

fn submission_status_for_outcome(outcome: &TaskOutcome) -> SubmissionStatus {
    match outcome {
        TaskOutcome::Completed { value } => SubmissionStatus::Done {
            answer: value.clone(),
        },
        TaskOutcome::Failed { error } => SubmissionStatus::Unanswered {
            reason: UnansweredReason::RunFailed,
            detail: Some(error.clone()),
        },
        TaskOutcome::Aborted { .. } => SubmissionStatus::Unanswered {
            reason: UnansweredReason::RunFailed,
            detail: Some("run aborted".into()),
        },
    }
}

/// Queues the inbox rewrite. Returns `false`, after logging, when the inbox
/// document cannot be serialized.
fn queue_inbox_rewrite(tx: &mut Tx, conversation_id: &str, remaining: Vec<InboxItem>) -> bool {
    match serde_json::to_value(InboxDoc { items: remaining }) {
        Ok(inbox_doc) => {
            tx.doc_set(conversation_id, DOC_INBOX, inbox_doc);
            true
        }
        Err(error) => {
            warn!(%error, "durable: inbox doc serialization failed");
            false
        }
    }
}

#[derive(Debug)]
pub struct BoundRuntime {
    harness: Weak<Harness>,
    task_id: String,
    conversation_id: Option<String>,
}

impl BoundRuntime {
    fn harness(&self) -> Option<Arc<Harness>> {
        self.harness.upgrade()
    }
}

#[async_trait::async_trait]
impl DurableRuntime for BoundRuntime {
    async fn commit_fn(&self, build: CommitBuild, ctx: &Ctx) -> Result<Seq, HarnessError> {
        self.harness()
            .ok_or(HarnessError::Closed)?
            .commit(build, ctx)
            .await
    }

    async fn execute_nested_tool(
        &self,
        name: &str,
        arguments: Value,
        key: Option<String>,
        ctx: &Ctx,
    ) -> Result<Value, HarnessError> {
        let harness = self.harness().ok_or(HarnessError::Closed)?;
        let parent_task_id = self.task_id.clone();
        let conversation_id = self.conversation_id.clone().ok_or_else(|| {
            HarnessError::Commit("nested tool call without a conversation".into())
        })?;

        let existing = {
            let state = harness
                .state
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(key) = &key {
                state.tasks.values().find(|t| {
                    t.kind == "px.tool"
                        && matches!(&t.owner, Ownership::Task { id } if id == &parent_task_id)
                        && t.status != TaskStatus::Terminal
                        && t.checkpoint.get("key").and_then(|k| k.as_str()) == Some(key.as_str())
                })
            } else {
                None
            }
            .cloned()
        };

        let task_id = if let Some(existing) = existing {
            existing.id
        } else {
            let spec_version = harness
                .options
                .registry
                .task_spec("px.tool")
                .map_or(1, |s| s.version);
            let now = harness.clock.now();
            let record = TaskRecord {
                id: new_id(),
                kind: "px.tool".to_string(),
                kind_version: spec_version,
                owner: Ownership::Task {
                    id: parent_task_id.clone(),
                },
                conversation_id: Some(conversation_id.clone()),
                status: TaskStatus::Pending,
                checkpoint: serde_json::json!({
                    "name": name,
                    "arguments": arguments,
                    "key": key,
                    "by_model": false,
                }),
                current_phase: None,
                background: false,
                abandon_on_restart: false,
                restarts: 0,
                outcome: None,
                trace: None,
                created_at: now,
                updated_at: now,
            };
            let id = record.id.clone();
            let batch = {
                let mut tx = Tx::new(now);
                tx.upsert_task(record);
                harness.resolve_batch(tx)?
            };
            harness.write_batch(batch, ctx).await?;
            id
        };

        let outcome = harness.wait_task(&task_id, &ctx.cancel).await;
        match outcome {
            Some(record) => match record.outcome {
                Some(TaskOutcome::Completed { value }) => Ok(value),
                Some(TaskOutcome::Failed { error }) => Err(HarnessError::Commit(error)),
                Some(TaskOutcome::Aborted { reason }) => Err(HarnessError::Commit(format!(
                    "nested tool call aborted: {reason:?}"
                ))),
                None => Err(HarnessError::Commit(
                    "nested tool call has no outcome".into(),
                )),
            },
            None => Err(HarnessError::Closed),
        }
    }

    async fn emit_progress(&self, chunk: Value, _ctx: &Ctx) {
        if let (Some(cid), Some(harness)) = (&self.conversation_id, self.harness()) {
            harness.emit_progress(cid, chunk);
        }
    }

    fn emit_stream_event(&self, kind: StreamEventKind, payload: Value) {
        if let (Some(cid), Some(harness)) = (&self.conversation_id, self.harness()) {
            harness.emit_stream_event(cid, kind, payload);
        }
    }

    async fn emit_details(&self, details: Value, _ctx: &Ctx) {
        if let (Some(cid), Some(harness)) = (&self.conversation_id, self.harness()) {
            harness.emit_stream_event(cid, StreamEventKind::ToolExecutionStart, details);
        }
    }

    fn task_id(&self) -> String {
        self.task_id.clone()
    }

    fn conversation_id(&self) -> String {
        self.conversation_id.clone().unwrap_or_default()
    }

    fn registry(&self) -> Option<Arc<Registry>> {
        self.harness()
            .map(|harness| harness.options.registry.clone())
    }

    fn retained_output(&self) -> Option<Value> {
        self.harness()?
            .task(&self.task_id)
            .and_then(|t| t.checkpoint.get("retained").cloned())
    }

    fn doc(&self, kind: &str) -> Option<Value> {
        let cid = self.conversation_id.as_deref()?;
        self.harness()?.doc(cid, kind)
    }

    fn entries_since_reset(&self) -> Vec<entry::Entry> {
        let (Some(cid), Some(harness)) = (self.conversation_id.as_deref(), self.harness()) else {
            return Vec::new();
        };
        harness.entries_since_reset(cid)
    }

    fn current_task(&self) -> Option<TaskRecord> {
        self.harness()?.task(&self.task_id)
    }

    fn lookup_task(&self, task_id: &str) -> Option<TaskRecord> {
        self.harness()?.task(task_id)
    }

    fn lookup_submission(&self, submission_id: &str) -> Option<Submission> {
        self.harness()?.submission(submission_id)
    }

    fn lookup_memo(&self, task_id: &str, key: &str) -> Option<Value> {
        self.harness()?.memo(task_id, key)
    }

    async fn spawn_task(
        &self,
        kind: &str,
        checkpoint: Value,
        owner: Ownership,
        conversation_id: Option<String>,
        options: TaskOptions,
        ctx: &Ctx,
    ) -> Result<String, HarnessError> {
        let harness = self.harness().ok_or(HarnessError::Closed)?;
        let spec_version = harness
            .options
            .registry
            .task_spec(kind)
            .map_or(1, |s| s.version);
        let now = harness.clock.now();
        let record = TaskRecord {
            id: new_id(),
            kind: kind.to_string(),
            kind_version: spec_version,
            owner,
            conversation_id,
            status: TaskStatus::Pending,
            checkpoint,
            current_phase: None,
            background: options.background,
            abandon_on_restart: options.abandon_on_restart,
            restarts: 0,
            outcome: None,
            trace: options.trace,
            created_at: now,
            updated_at: now,
        };
        let id = record.id.clone();
        let batch = {
            let mut tx = Tx::new(now);
            tx.upsert_task(record);
            harness.resolve_batch(tx)?
        };
        harness.write_batch(batch, ctx).await?;
        Ok(id)
    }

    async fn drain_inbox(&self, mode: &str, ctx: &Ctx) -> Result<Vec<Submission>, HarnessError> {
        let Some(cid) = self.conversation_id.as_deref() else {
            return Ok(Vec::new());
        };
        self.harness()
            .ok_or(HarnessError::Closed)?
            .drain_inbox(cid, mode, ctx)
            .await
    }

    async fn set_submission_status(
        &self,
        submission_id: &str,
        status: SubmissionStatus,
        ctx: &Ctx,
    ) -> Result<(), HarnessError> {
        self.harness()
            .ok_or(HarnessError::Closed)?
            .settle_submission(submission_id, status, ctx)
            .await
    }
}
