//! Pins for `storage_repo_new!` (N-03).
//!
//! The shared macro must keep the exact field order and initializers of the
//! boilerplate it replaced, and every migrated repository must keep using it.
//! Constructing a real repository needs a live `SurrealEngine`, so the
//! per-type guarantee is the source pin below plus the macro-semantics test;
//! a datastore-backed construction test would have to run against a real
//! SurrealDB service.

#[derive(Debug)]
struct FakeRepository {
    engine: String,
    owner_id: String,
}

impl FakeRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, String);
}

#[test]
fn shared_constructor_keeps_field_order_and_converts_owner_id() {
    let repository = FakeRepository::new(String::from("engine-handle"), "owner-1");
    assert_eq!(repository.engine, "engine-handle");
    assert_eq!(repository.owner_id, "owner-1");
    assert_eq!(
        format!("{repository:?}"),
        r#"FakeRepository { engine: "engine-handle", owner_id: "owner-1" }"#
    );
}

#[test]
fn shared_constructor_accepts_owned_and_borrowed_owner_ids() {
    let borrowed = FakeRepository::new(String::from("engine"), "owner");
    let owned = FakeRepository::new(String::from("engine"), String::from("owner"));
    assert_eq!(borrowed.owner_id, owned.owner_id);
}

macro_rules! migrated_sources {
    ($(($crate_dir:literal, $file:literal)),+ $(,)?) => {
        &[$(($file, include_str!(concat!("../../", $crate_dir, "/", $file)))),+]
    };
}

/// The 21 `engine: SurrealEngine` and 15 `core: SurrealCoreStore` constructors
/// that were byte-identical to the two N-03 clusters.
const MIGRATED: &[(&str, &str)] = migrated_sources!(
    (
        "phoenix-storage-company-repos",
        "src/repositories/mcp_task_repository.rs"
    ),
    (
        "phoenix-storage-evolution-repos",
        "src/repositories/assessment.rs"
    ),
    (
        "phoenix-storage-evolution-repos",
        "src/repositories/overnight.rs"
    ),
    (
        "phoenix-storage-evolution-repos",
        "src/repositories/plan_evolution.rs"
    ),
    (
        "phoenix-storage-evolution-repos",
        "src/repositories/scorecard_repository.rs"
    ),
    (
        "phoenix-storage-governance-repos",
        "src/repositories/capability_ledger.rs"
    ),
    (
        "phoenix-storage-governance-repos",
        "src/repositories/scope.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/artifacts.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/autopilot_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/effects_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/file_intents.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/job_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/provider_diagnostics.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/run_recovery.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/session_snapshot.rs"
    ),
    (
        "phoenix-storage-swarm-repos",
        "src/delegation_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/automation.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/batch_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/cron_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/project_repository.rs"
    ),
    ("phoenix-storage-work-repos", "src/repositories/worktree.rs"),
    (
        "phoenix-storage-company-repos",
        "src/repositories/agent_message_repository.rs"
    ),
    (
        "phoenix-storage-company-repos",
        "src/repositories/conversation.rs"
    ),
    (
        "phoenix-storage-governance-repos",
        "src/repositories/approval_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/bot_config_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/goal_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/managed_subagent_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/notification_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/routing_repository.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/tool_ledger.rs"
    ),
    (
        "phoenix-storage-misc-repos",
        "src/repositories/usage_repository.rs"
    ),
    (
        "phoenix-storage-swarm-repos",
        "src/repositories/bot_repository.rs"
    ),
    (
        "phoenix-storage-swarm-repos",
        "src/repositories/peer_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/goal_contract_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/run_repository.rs"
    ),
    (
        "phoenix-storage-work-repos",
        "src/repositories/task_repository.rs"
    ),
);

#[test]
fn migrated_constructors_use_the_shared_macro() {
    for (path, source) in MIGRATED {
        assert!(
            source.contains("storage_repo_new!"),
            "{path} must keep using storage_repo_new!"
        );
        assert!(
            !source.contains("owner_id: owner_id.into(),"),
            "{path} must not spell out the shared constructor body"
        );
    }
}
