//! Conformance battery for process-local memory and Phoenix's external SurrealDB.

use std::str::FromStr;
use std::sync::Arc;

use phoenix_durable_core::{Ctx, MemoryStorage, StorageBackend};
use phoenix_durable_storage::{conformance, SurrealEndpoint, SurrealStorage};

fn ctx() -> Ctx {
    Ctx::background()
}

async fn open_external(database: &str) -> SurrealStorage {
    let config = phoenix_config::Config::load().expect("load Phoenix database configuration");
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&config.database.surreal)
        .expect("resolve configured Phoenix database settings");
    let endpoint = match &surreal.endpoint {
        phoenix_storage_surrealdb::SurrealEndpoint::Remote { url } => {
            SurrealEndpoint::from_str(url).expect("valid external endpoint")
        }
        _ => panic!("durable conformance requires the configured external SurrealDB service"),
    };
    SurrealStorage::open_with_credentials(
        endpoint,
        &surreal.namespace,
        database,
        surreal.username.as_deref(),
        surreal.password.as_deref(),
    )
    .await
    .expect("open isolated database on external SurrealDB")
}

#[tokio::test]
async fn memory_backend_conformance() {
    let backend: Arc<dyn StorageBackend> = Arc::new(MemoryStorage::new());
    conformance::run(backend, &ctx())
        .await
        .expect("memory backend passes the conformance battery");
}

#[tokio::test]
async fn external_surrealdb_conformance() {
    let database = format!("phoenix_test_{}", uuid::Uuid::new_v4().simple());
    let backend: Arc<dyn StorageBackend> = Arc::new(open_external(&database).await);
    conformance::run(backend, &ctx())
        .await
        .expect("external SurrealDB passes the conformance battery");
}

#[tokio::test]
async fn external_surrealdb_survives_reopen() {
    use phoenix_durable_core::commit::Tx;
    use phoenix_durable_core::entry::{Entry, EntryData};
    use phoenix_durable_core::task::Ownership;

    let database = format!("phoenix_test_{}", uuid::Uuid::new_v4().simple());
    let backend = open_external(&database).await;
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
        .commit(tx.into_batch().expect("batch"), &ctx())
        .await
        .expect("commit");
    drop(backend);

    let backend = open_external(&database).await;
    let snapshot = backend.load(&ctx()).await.expect("load");
    assert!(snapshot.entries.iter().any(|row| row.entry.kind == Entry::USER));
}
