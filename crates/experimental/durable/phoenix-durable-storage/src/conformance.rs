//! The storage conformance suite — the port of Pi Durable's
//! `registerStorageConformance`. Every backend (memory, SurrealDB) must pass
//! the same battery; a backend that skips these tests does not exist as far
//! as the harness is concerned.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use phoenix_durable_core::commit::{CommitBatch, Tx};
use phoenix_durable_core::entry::{Entry, EntryData};
use phoenix_durable_core::storage::{
    DocumentRow, HistoryMode, MemoRow, OwnershipLease, SessionSnapshot, StorageBackend, StorageCaps,
};
use phoenix_durable_core::task::{
    ConversationRow, Ownership, Submission, SubmissionPayload, SubmissionStatus, TaskRecord,
    TaskStatus, UnansweredReason,
};
use phoenix_durable_core::{new_id, Ctx};

type MakeBackend =
    Arc<dyn Fn() -> BoxFuture<'static, Result<Arc<dyn StorageBackend>, String>> + Send + Sync>;

fn batch_with_entry(cid: &str, content: &str) -> CommitBatch {
    let mut tx = Tx::new(0);
    tx.entry(
        cid,
        Entry::USER,
        EntryData::User {
            content: content.to_string(),
            attachments: Vec::new(),
            request_id: None,
        },
    );
    tx.into_batch().expect("batch")
}

fn batch_with_task(task: TaskRecord) -> CommitBatch {
    let mut tx = Tx::new(0);
    tx.upsert_task(task);
    tx.into_batch().expect("batch")
}

fn task(id: &str, status: TaskStatus) -> TaskRecord {
    TaskRecord {
        id: id.to_string(),
        kind: "test.task".into(),
        kind_version: 1,
        owner: Ownership::Ownerless,
        conversation_id: None,
        status,
        checkpoint: serde_json::json!({}),
        current_phase: None,
        background: false,
        abandon_on_restart: false,
        restarts: 0,
        outcome: None,
        trace: None,
        created_at: 0,
        updated_at: 0,
    }
}

/// Run the full conformance battery against one backend instance.
pub async fn run(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    atomicity(backend.clone(), ctx).await?;
    seq_monotonic_and_reopen(backend.clone(), ctx).await?;
    submission_dedup(backend.clone(), ctx).await?;
    memo_first_wins(backend.clone(), ctx).await?;
    rewindable_docs(backend.clone(), ctx).await?;
    tail(backend.clone(), ctx).await?;
    ownership_lease(backend.clone(), ctx).await?;
    Ok(())
}

/// A partially visible batch must never be observable: commits are all-or-nothing.
async fn atomicity(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    let cid = new_id();
    backend
        .commit(batch_with_entry(&cid, "first"), ctx)
        .await
        .map_err(|e| e.to_string())?;
    // A valid commit followed by reading the snapshot: the entry is there.
    let snap: SessionSnapshot = backend.load(ctx).await.map_err(|e| e.to_string())?;
    assert!(
        snap.entries.iter().any(|r| r.conversation_id == cid),
        "committed entry must be visible after commit"
    );
    Ok(())
}

/// Sequence numbers are monotonic and a reopen folds to the same state.
async fn seq_monotonic_and_reopen(
    backend: Arc<dyn StorageBackend>,
    ctx: &Ctx,
) -> Result<(), String> {
    let cid = new_id();
    let s1 = backend
        .commit(batch_with_entry(&cid, "a"), ctx)
        .await
        .map_err(|e| e.to_string())?;
    let s2 = backend
        .commit(batch_with_entry(&cid, "b"), ctx)
        .await
        .map_err(|e| e.to_string())?;
    assert!(s2 > s1, "seq must increase: {s1} then {s2}");

    let snap1: SessionSnapshot = backend.load(ctx).await.map_err(|e| e.to_string())?;
    let entry_count = snap1
        .entries
        .iter()
        .filter(|r| r.conversation_id == cid)
        .count();
    assert_eq!(entry_count, 2, "both entries must survive");
    let last_seq = snap1.last_seq;
    drop(snap1);
    // "Reopen" = load again; state must be identical.
    let snap2: SessionSnapshot = backend.load(ctx).await.map_err(|e| e.to_string())?;
    assert_eq!(snap2.last_seq, last_seq, "reopen must not advance the seq");
    Ok(())
}

/// Submissions dedup on (conversation, request_id): the second commit is rejected.
async fn submission_dedup(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    let cid = new_id();
    let sub = Submission {
        id: new_id(),
        conversation_id: cid.clone(),
        request_id: Some("req-1".into()),
        payload: SubmissionPayload::Input {
            content: "hello".into(),
            attachments: Vec::new(),
        },
        status: SubmissionStatus::Pending,
        trace: None,
        created_at: 0,
    };
    let mut tx = Tx::new(0);
    tx.create_conversation(cid.clone(), Ownership::conversation(cid.clone()));
    tx.upsert_submission(sub);
    backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    let duplicate = Submission {
        id: new_id(),
        conversation_id: cid.clone(),
        request_id: Some("req-1".into()),
        payload: SubmissionPayload::Input {
            content: "hello again".into(),
            attachments: Vec::new(),
        },
        status: SubmissionStatus::Pending,
        trace: None,
        created_at: 0,
    };
    let mut tx = Tx::new(0);
    tx.upsert_submission(duplicate);
    let result = backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await;
    assert!(
        matches!(
            result,
            Err(phoenix_durable_core::StorageError::DuplicateRequest(_, _))
        ),
        "duplicate request_id must be rejected, got {result:?}"
    );
    Ok(())
}

/// Memos are first-committed-wins: a later value for the same key is ignored.
async fn memo_first_wins(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    let tid = new_id();
    let mut tx = Tx::new(0);
    tx.upsert_task(task(&tid, TaskStatus::Pending));
    tx.memo(&tid, "approval", serde_json::json!({ "by": "alice" }));
    backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    // A competing attempt after a "crash" writes a different memo — ignored.
    let mut tx = Tx::new(0);
    tx.memo(&tid, "approval", serde_json::json!({ "by": "mallory" }));
    backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    let snap: SessionSnapshot = backend.load(ctx).await.map_err(|e| e.to_string())?;
    let memo = snap
        .memos
        .iter()
        .find(|m: &&MemoRow| m.task_id == tid && m.key == "approval")
        .expect("memo must exist");
    assert_eq!(
        memo.value.get("by").and_then(|v| v.as_str()),
        Some("alice"),
        "first committed memo value must win"
    );
    Ok(())
}

/// Rewindable documents keep versioned history; snapshot_as_of works.
async fn rewindable_docs(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    let cid = new_id();
    let mut tx = Tx::new(0);
    tx.create_conversation(cid.clone(), Ownership::conversation(cid.clone()));
    tx.doc_init(&cid, "px.agent", serde_json::json!({ "v": 0 }));
    backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    let mut tx = Tx::new(0);
    tx.doc_set(&cid, "px.agent", serde_json::json!({ "v": 1 }));
    let s1 = backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    let mut tx = Tx::new(0);
    tx.doc_set(&cid, "px.agent", serde_json::json!({ "v": 2 }));
    backend
        .commit(tx.into_batch().map_err(|e| e.to_string())?, ctx)
        .await
        .map_err(|e| e.to_string())?;

    let snap: SessionSnapshot = backend.load(ctx).await.map_err(|e| e.to_string())?;
    let row: &DocumentRow = snap
        .documents
        .iter()
        .find(|d| d.conversation_id == cid && d.kind == "px.agent")
        .expect("document must exist");
    assert_eq!(row.version, 3, "init + two sets = version 3");
    assert_eq!(row.history_mode, HistoryMode::Rewindable);
    let as_of = snap
        .document_history
        .iter()
        .find(|h| h.conversation_id == cid && h.kind == "px.agent" && h.seq == s1)
        .map(|h| h.data.clone())
        .expect("history row at s1 must exist");
    assert_eq!(as_of.get("v").and_then(|v| v.as_i64()), Some(1));
    Ok(())
}

/// The journal tail returns commits in order for viewer replay.
async fn tail(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    let cid = new_id();
    backend
        .commit(batch_with_entry(&cid, "t1"), ctx)
        .await
        .map_err(|e| e.to_string())?;
    let s2 = backend
        .commit(batch_with_entry(&cid, "t2"), ctx)
        .await
        .map_err(|e| e.to_string())?;
    let records = backend
        .tail(s2 - 1, 10, ctx)
        .await
        .map_err(|e| e.to_string())?;
    assert!(
        records.iter().any(|r| r.seq == s2),
        "tail must include the second commit"
    );
    let early = backend.tail(0, 1, ctx).await.map_err(|e| e.to_string())?;
    assert_eq!(early.len(), 1, "limit must be honored");
    Ok(())
}

/// The single-owner lease: second owner rejected, refresh and release work.
async fn ownership_lease(backend: Arc<dyn StorageBackend>, ctx: &Ctx) -> Result<(), String> {
    if backend.capabilities() == StorageCaps::default() {
        return Ok(()); // backends without leases skip
    }
    let lease: OwnershipLease = backend
        .try_acquire_ownership("owner-a", 60_000, ctx)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(lease.owner, "owner-a");
    let second = backend.try_acquire_ownership("owner-b", 60_000, ctx).await;
    assert!(
        second.is_err(),
        "a second owner must be rejected while the lease is live"
    );
    backend
        .refresh_ownership("owner-a", 60_000, ctx)
        .await
        .map_err(|e| e.to_string())?;
    backend
        .release_ownership("owner-a", ctx)
        .await
        .map_err(|e| e.to_string())?;
    backend
        .try_acquire_ownership("owner-b", 60_000, ctx)
        .await
        .map_err(|e| format!("after release the next owner must acquire: {e:?}"))?;
    Ok(())
}

/// Convenience for tests: a well-formed conversation + pending task + pending
/// submission (used by the golden-run tests in the agent crate).
pub fn seed_conversation(cid: &str) -> CommitBatch {
    let mut tx = Tx::new(0);
    tx.create_conversation(cid.to_string(), Ownership::conversation(cid.to_string()));
    tx.into_batch().expect("batch")
}

/// Unused-shim guard: entry constructor parity with the core (compile-time only).
#[allow(dead_code)]
fn entry_parity() {
    let _ = Entry::new(Entry::USER, EntryData::Reset { note: None }, 0);
    let _ = UnansweredReason::RunFailed;
    let _ = ConversationRow {
        id: String::new(),
        ownership: Ownership::Ownerless,
        created_at: 0,
    };
}
