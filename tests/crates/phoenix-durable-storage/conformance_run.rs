//! The conformance battery against the two shipped backends: memory and
//! SurrealDB (embedded `mem://` plus the `surrealkv://` file engine).

use std::sync::Arc;

use phoenix_durable_core::{Ctx, MemoryStorage, StorageBackend};
use phoenix_durable_storage::conformance;
use phoenix_durable_storage::{SurrealEndpoint, SurrealStorage};

fn ctx() -> Ctx {
    Ctx::background()
}

#[tokio::test]
async fn memory_backend_conformance() {
    let backend: Arc<dyn StorageBackend> = Arc::new(MemoryStorage::new());
    conformance::run(backend, &ctx())
        .await
        .expect("memory backend passes the conformance battery");
}

#[tokio::test]
async fn surreal_memory_engine_conformance() {
    let backend: Arc<dyn StorageBackend> = SurrealStorage::open(SurrealEndpoint::Memory, "test", "durable")
        .await
        .map(|s| Arc::new(s) as Arc<dyn StorageBackend>)
        .expect("open surreal mem");
    conformance::run(backend, &ctx())
        .await
        .expect("surreal mem engine passes the conformance battery");
}

#[tokio::test]
async fn surreal_file_engine_conformance() {
    let dir = tempfile::tempdir().expect("tempdir");
    let backend: Arc<dyn StorageBackend> = SurrealStorage::open(
        SurrealEndpoint::Local {
            path: dir.path().to_path_buf(),
        },
        "test",
        "durable",
    )
    .await
    .map(|s| Arc::new(s) as Arc<dyn StorageBackend>)
    .expect("open surreal file engine");
    conformance::run(backend, &ctx())
        .await
        .expect("surrealkv file engine passes the conformance battery");
}

/// A reopen over the file engine preserves state across a full harness restart.
#[tokio::test]
async fn surreal_file_engine_survives_reopen() {
    use phoenix_durable_core::commit::Tx;
    use phoenix_durable_core::entry::{Entry, EntryData};
    use phoenix_durable_core::task::Ownership;

    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = SurrealEndpoint::Local {
        path: dir.path().to_path_buf(),
    };
    let ctx = ctx();

    let backend: Arc<dyn StorageBackend> = Arc::new(
        SurrealStorage::open(endpoint.clone(), "test", "durable")
            .await
            .expect("open"),
    );
    let mut tx = Tx::new(1);
    tx.create_conversation("c1", Ownership::conversation("c1"));
    tx.entry(
        "c1",
        Entry::USER,
        EntryData::User {
            content: "durable hello".into(),
            attachments: Vec::new(),
            request_id: None,
        },
    );
    backend
        .commit(tx.into_batch().expect("batch"), &ctx)
        .await
        .expect("commit");
    drop(backend);

    let backend: Arc<dyn StorageBackend> = Arc::new(
        SurrealStorage::open(endpoint, "test", "durable")
            .await
            .expect("reopen"),
    );
    let snapshot = backend.load(&ctx).await.expect("load");
    assert!(
        snapshot
            .entries
            .iter()
            .any(|row| row.entry.kind == Entry::USER),
        "the committed entry survives a reopen"
    );
}
