//! DB-backed tests for the unification repository.
//!
//! Runs against an isolated database on the external SurrealDB test service
//! (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an embedded
//! datastore.

use phoenix_storage_surrealdb::{SurrealEngine, SurrealUnificationRepository};

#[tokio::test]
async fn skill_docs_round_trip_and_are_owner_scoped() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealUnificationRepository::new(engine);

    let first = repository
        .upsert_skill_doc(
            "owner-a",
            "rust-audit",
            "Rust Audit",
            "Audit Rust crates",
            "# Rust Audit\nRun clippy.",
            "curated",
            None,
        )
        .await
        .expect("first skill doc");
    assert_eq!(first.active_version, 1);

    let second = repository
        .upsert_skill_doc(
            "owner-a",
            "rust-audit",
            "Rust Audit",
            "Audit Rust crates",
            "# Rust Audit\nRun clippy and miri.",
            "curated",
            None,
        )
        .await
        .expect("updated skill doc");
    assert_eq!(second.active_version, 2);

    let unchanged = repository
        .upsert_skill_doc(
            "owner-a",
            "rust-audit",
            "Rust Audit",
            "Audit Rust crates",
            "# Rust Audit\nRun clippy and miri.",
            "curated",
            None,
        )
        .await
        .expect("identical skill doc");
    assert_eq!(
        unchanged.active_version, 2,
        "identical content does not bump the version"
    );

    let stored = repository
        .get_skill_doc("owner-a", "rust-audit")
        .await
        .expect("skill doc read")
        .expect("skill doc exists");
    assert_eq!(stored.active_version, 2);
    assert_eq!(stored.body_md, "# Rust Audit\nRun clippy and miri.");
    assert_eq!(
        repository
            .list_skill_docs("owner-a", None, 10)
            .await
            .expect("skill docs listed")
            .len(),
        1,
        "the unique (owner, slug) key keeps one row across upserts"
    );
    assert_eq!(
        repository
            .search_skills_bm25("owner-a", "clippy", 5)
            .await
            .expect("owner search")
            .len(),
        1
    );

    // Cross-owner reads and missing records: empty/None, not another owner's row.
    assert!(repository
        .get_skill_doc("owner-b", "rust-audit")
        .await
        .expect("foreign skill doc read")
        .is_none());
    assert!(repository
        .list_skill_docs("owner-b", None, 10)
        .await
        .expect("foreign skill docs listed")
        .is_empty());
    assert!(repository
        .search_skills_bm25("owner-b", "clippy", 5)
        .await
        .expect("foreign search")
        .is_empty());
    assert!(repository
        .get_skill_doc("owner-a", "missing-skill")
        .await
        .expect("missing skill doc read")
        .is_none());
}

#[tokio::test]
async fn preferences_and_audit_events_are_owner_scoped() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealUnificationRepository::new(engine.clone());

    let pref = repository
        .upsert_operator_pref(
            "owner-a",
            "tui.keybindings",
            serde_json::json!({ "submit": "Enter" }),
        )
        .await
        .expect("preference stored");
    assert_eq!(pref.owner_id, "owner-a");
    assert_eq!(pref.payload["submit"], "Enter");

    let updated = repository
        .upsert_operator_pref(
            "owner-a",
            "tui.keybindings",
            serde_json::json!({ "submit": "Ctrl+Enter" }),
        )
        .await
        .expect("preference updated");
    assert_eq!(updated.payload["submit"], "Ctrl+Enter");
    assert_eq!(
        repository
            .list_operator_prefs("owner-a")
            .await
            .expect("preferences listed")
            .len(),
        1,
        "upsert keeps one row per (owner, namespace)"
    );

    assert!(repository
        .get_operator_pref("owner-b", "tui.keybindings")
        .await
        .expect("foreign preference read")
        .is_none());
    assert!(repository
        .list_operator_prefs("owner-b")
        .await
        .expect("foreign preferences listed")
        .is_empty());
    assert!(repository
        .get_operator_pref("owner-a", "missing-pref")
        .await
        .expect("missing preference read")
        .is_none());

    repository
        .delete_operator_pref("owner-a", "tui.keybindings")
        .await
        .expect("preference deleted");
    assert!(repository
        .get_operator_pref("owner-a", "tui.keybindings")
        .await
        .expect("deleted preference read")
        .is_none());

    // Audit rows are written by the schema events; the fixture writes one row
    // per owner the way those events do, then proves each owner reads only its
    // own.
    for (owner, target) in [("owner-a", "alpha"), ("owner-b", "beta")] {
        engine
            .execute_with(
                "CREATE unification_audit SET owner_id = $owner, kind = 'skill_doc', \
                 target_id = $target, event_name = 'CREATE', at = time::now();",
                vec![
                    ("owner", phoenix_storage_surrealdb::value(owner)),
                    ("target", phoenix_storage_surrealdb::value(target)),
                ],
            )
            .await
            .expect("audit fixture written");
    }

    let rows_a = repository
        .list_audit_events("owner-a")
        .await
        .expect("owner-a audit listed");
    assert_eq!(rows_a.len(), 1);
    assert_eq!(rows_a[0]["target_id"], serde_json::json!("alpha"));
    assert_eq!(rows_a[0]["owner_id"], serde_json::json!("owner-a"));

    let rows_b = repository
        .list_audit_events("owner-b")
        .await
        .expect("owner-b audit listed");
    assert_eq!(rows_b.len(), 1);
    assert_eq!(rows_b[0]["target_id"], serde_json::json!("beta"));

    assert!(repository
        .list_audit_events("unknown-owner")
        .await
        .expect("unknown owner audit listed")
        .is_empty());
}
