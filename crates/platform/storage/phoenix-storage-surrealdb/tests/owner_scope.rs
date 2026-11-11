//! The local operator must have one owner label, not two.
//!
//! The server composition and the operator's own commands used to bind the store
//! with the literal `local`, while the API resolved the local, authentication-
//! disabled operator to [`LOCAL_OWNER_SCOPE`]. Two labels for one operator means
//! two disjoint sets of rows: a thread an automation created was invisible to
//! `/api/threads`, and the API's threads were invisible to `phoenix threads list`.
//!
//! These tests pin the repair: the rows written under the old label move to the
//! canonical scope when the schema is applied, and a row owned by a real principal
//! keeps its owner.

use phoenix_core::ThreadId;
use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};

#[tokio::test]
async fn a_row_written_under_the_legacy_label_moves_to_the_canonical_scope() {
    let repositories = SurrealRepositories::open_in_memory("local").await.unwrap();
    let store = repositories.store_for_owner("local");
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("written under the legacy label"), None)
        .await
        .unwrap();
    assert!(
        store
            .list_threads(20)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == thread.to_string()),
        "the thread is visible to the owner that wrote it"
    );

    // Every open applies the schema, and the schema carries the repair.
    repositories.engine.apply_schema().await.unwrap();

    let canonical = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    assert!(
        canonical
            .list_threads(20)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == thread.to_string()),
        "the thread must be visible to the canonical local scope after the repair"
    );
    assert!(
        !store
            .list_threads(20)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == thread.to_string()),
        "the legacy label must no longer hold the row"
    );
}

#[tokio::test]
async fn a_row_owned_by_a_real_principal_keeps_its_owner() {
    let repositories = SurrealRepositories::open_in_memory("alice").await.unwrap();
    let store = repositories.store_for_owner("alice");
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("owned by alice"), None)
        .await
        .unwrap();

    repositories.engine.apply_schema().await.unwrap();

    let canonical = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    assert!(
        !canonical
            .list_threads(20)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == thread.to_string()),
        "another owner's rows must not move into the local scope"
    );
    assert!(
        store
            .list_threads(20)
            .await
            .unwrap()
            .iter()
            .any(|row| row.id == thread.to_string()),
        "the principal that owns the row must still see it"
    );
}

#[tokio::test]
async fn the_repair_is_idempotent() {
    let repositories = SurrealRepositories::open_in_memory("local").await.unwrap();
    let store = repositories.store_for_owner("local");
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("written under the legacy label"), None)
        .await
        .unwrap();

    repositories.engine.apply_schema().await.unwrap();
    repositories.engine.apply_schema().await.unwrap();

    let canonical = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    assert_eq!(
        canonical.list_threads(20).await.unwrap().len(),
        1,
        "applying the schema twice must not duplicate or lose the row"
    );
}

#[test]
fn the_local_scope_is_the_one_the_api_resolves() {
    // The API's local, authentication-disabled operator resolves to this scope,
    // so the two sides of the installation only agree if this is the one label.
    assert_eq!(LOCAL_OWNER_SCOPE, "local-user");
}
