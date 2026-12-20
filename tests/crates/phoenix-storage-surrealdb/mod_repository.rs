use phoenix_storage_surrealdb::mods::{ACTION_HOLD, HOLD_APPROVED, HOLD_HELD};
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn surreal_mod_policy_rules_holds_and_audit_share_the_primary_engine() {
    let repositories = SurrealRepositories::open_isolated("operator")
        .await
        .expect("the SurrealDB schema opens");

    repositories
        .mods
        .upsert_rule(phoenix_storage_surrealdb::ModRuleSpec {
            id: "rule-write",
            name: "review writes",
            origin: "local",
            position: 1,
            command_pattern: "fs_write",
            argument_contains: None,
            action: ACTION_HOLD,
            reason: "writes require review",
        })
        .await
        .expect("the rule is persisted");
    let first_rule = repositories
        .mods
        .list_rules(true)
        .await
        .expect("the rule can be read")
        .remove(0);
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    let updated_rule = repositories
        .mods
        .upsert_rule(phoenix_storage_surrealdb::ModRuleSpec {
            id: "rule-write",
            name: "review writes again",
            origin: "local",
            position: 1,
            command_pattern: "fs_write",
            argument_contains: None,
            action: ACTION_HOLD,
            reason: "writes still require review",
        })
        .await
        .expect("the existing rule can be updated");
    assert_eq!(updated_rule.created_at, first_rule.created_at);
    let rules = repositories
        .mods
        .list_rules(true)
        .await
        .expect("rules are readable");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "rule-write");

    let hold = repositories
        .mods
        .enqueue_hold(
            "fs_write",
            "{\"path\":\"notes.txt\"}",
            "rule-write",
            "writes require review",
        )
        .await
        .expect("the hold is queued");
    assert_eq!(hold.state, HOLD_HELD);
    let resolved = repositories
        .mods
        .resolve_hold(&hold.id, "operator", HOLD_APPROVED, Some("reviewed"))
        .await
        .expect("resolution is written")
        .expect("the held record exists");
    assert_eq!(resolved.state, HOLD_APPROVED);
    assert!(repositories
        .mods
        .list_holds(Some(HOLD_HELD), 10)
        .await
        .expect("the queue is readable")
        .is_empty());

    repositories
        .mods
        .record_audit(
            "fs_write",
            "approved",
            Some("rule-write"),
            "reviewed",
            "operator",
        )
        .await
        .expect("the decision is recorded");
    let audit = repositories
        .mods
        .list_audit(10)
        .await
        .expect("audit history is readable");
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0].decision, "approved");
    assert!(repositories
        .mods
        .remove_rule("rule-write")
        .await
        .expect("rule removal is supported"));
}
