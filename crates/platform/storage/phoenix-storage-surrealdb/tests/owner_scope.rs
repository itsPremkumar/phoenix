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

/// The owner label the local store used to be bound with.
///
/// The local operator has one label, [`LOCAL_OWNER_SCOPE`]. This is the one it had
/// before, and the repair moves the rows written under it into the canonical one.
const LEGACY_LOCAL_OWNER_LABEL: &str = "local";

#[tokio::test]
async fn a_row_written_under_the_legacy_label_moves_to_the_canonical_scope() {
    let repositories = SurrealRepositories::open_in_memory(LEGACY_LOCAL_OWNER_LABEL).await.unwrap();
    let store = repositories.store_for_owner(LEGACY_LOCAL_OWNER_LABEL);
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
    repositories.engine.repair_owner_scope().await.unwrap();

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

    repositories.engine.repair_owner_scope().await.unwrap();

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
    let repositories = SurrealRepositories::open_in_memory(LEGACY_LOCAL_OWNER_LABEL).await.unwrap();
    let store = repositories.store_for_owner(LEGACY_LOCAL_OWNER_LABEL);
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("written under the legacy label"), None)
        .await
        .unwrap();

    repositories.engine.repair_owner_scope().await.unwrap();
    repositories.engine.repair_owner_scope().await.unwrap();

    let canonical = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
    assert_eq!(
        canonical.list_threads(20).await.unwrap().len(),
        1,
        "applying the schema twice must not duplicate or lose the row"
    );
}

#[tokio::test]
async fn a_duplicate_under_two_labels_keeps_the_newer_row() {
    let repositories = SurrealRepositories::open_in_memory(LEGACY_LOCAL_OWNER_LABEL).await.unwrap();
    let engine = &repositories.engine;

    // `memory_profile` has a unique index over (owner_id, scope, kind, subject),
    // so the same profile under two owner labels is a duplicate: the second row
    // cannot be moved without merging the pair.
    let profile = |owner: &str, stamp: &str, name: &str| {
        // The timestamps are datetimes in the schema, so they are written as the
        // datetime literal rather than as a string.
        format!(
            "{{ record_id: 'profile-{owner}', owner_id: '{owner}', scope: 'workspace', \
             kind: 'agent', subject: 'default', display_name: '{name}', summary: '', \
             facts: [], version: 1, source_refs: [], created_at: d'{stamp}', updated_at: d'{stamp}' }}"
        )
    };
    for (owner, stamp, name) in [
        ("local", "2026-11-09T20:41:22.589399600Z", "the newer copy"),
        (
            "local-user",
            "2026-10-29T05:54:30.731536500Z",
            "the older copy",
        ),
    ] {
        engine
            .execute_with(
                &format!("CREATE $id CONTENT {};", profile(owner, stamp, name)),
                vec![(
                    "id",
                    surrealdb::types::Value::from_t(surrealdb::types::RecordId::new(
                        "memory_profile",
                        format!("profile-{owner}"),
                    )),
                )],
            )
            .await
            .unwrap();
    }

    repositories.engine.repair_owner_scope().await.unwrap();

    let rows: Vec<serde_json::Value> = engine
        .query_with(
            "SELECT owner_id, display_name FROM memory_profile WHERE subject = 'default';",
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "the duplicate must be merged away: {rows:?}");
    assert_eq!(
        rows[0].get("owner_id").and_then(|value| value.as_str()),
        Some(LOCAL_OWNER_SCOPE),
        "the surviving row must be under the canonical scope"
    );
    assert_eq!(
        rows[0].get("display_name").and_then(|value| value.as_str()),
        Some("the newer copy"),
        "the newer row wins the merge"
    );
}

#[test]
fn the_local_scope_is_the_one_the_api_resolves() {
    // The API's local, authentication-disabled operator resolves to this scope,
    // so the two sides of the installation only agree if this is the one label.
    assert_eq!(LOCAL_OWNER_SCOPE, "local-user");
}
