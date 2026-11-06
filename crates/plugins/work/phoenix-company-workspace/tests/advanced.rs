//! Phases 2-4: WIP, dependencies, handoff, policy, automation, analytics,
//! bundles and the dashboard.

use std::sync::Arc;

use phoenix_company_workspace::{
    AutomationRule, Capability, CompanyPolicy, CompanyWorkspace, InMemoryCompanyRepository, Member,
    NewCard, ProvisionRequest, Role, Trigger, Action, WorkspaceError,
};
use phoenix_kanban::CardStatus;

fn workspace() -> CompanyWorkspace {
    CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()))
}

fn request(name: &str, key: &str) -> ProvisionRequest {
    ProvisionRequest {
        name: name.to_string(),
        blueprint: key.to_string(),
        tagline: None,
        autonomy_tier: None,
    }
}

async fn company(workspace: &CompanyWorkspace) -> phoenix_company::CompanySpec {
    workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap()
}

fn card(title: &str, status: &str) -> NewCard {
    NewCard {
        title: title.to_string(),
        description: None,
        project_id: None,
        assignee: None,
        status: status.to_string(),
        priority: String::new(),
    }
}

#[tokio::test]
async fn wip_limits_stop_a_column_from_growing() {
    let workspace = workspace();
    let company = company(&workspace).await;
    workspace
        .set_wip_limit(&company.company_id, "owner", "backlog", 1)
        .unwrap();
    let error = workspace
        .create_card(&company.company_id, card("one too many", "backlog"))
        .unwrap_err();
    assert!(matches!(error, WorkspaceError::WipLimit { .. }));
    let limits = workspace.wip_limits(&company.company_id).unwrap();
    assert_eq!(limits.get("backlog"), Some(&1));
}

#[tokio::test]
async fn a_blocked_card_cannot_start() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let blocker = workspace
        .create_card(&company.company_id, card("blocker", "todo"))
        .unwrap();
    let blocked = workspace
        .create_card(&company.company_id, card("blocked", "todo"))
        .unwrap();
    workspace
        .link_cards(&company.company_id, "owner", &blocked.id, &blocker.id)
        .unwrap();
    let error = workspace
        .move_card(&company.company_id, &blocked.id, CardStatus::InProgress)
        .unwrap_err();
    assert!(matches!(error, WorkspaceError::Blocked { .. }));
    workspace
        .move_card(&company.company_id, &blocker.id, CardStatus::Done)
        .unwrap();
    let moved = workspace
        .move_card(&company.company_id, &blocked.id, CardStatus::InProgress)
        .unwrap();
    assert_eq!(moved.status, CardStatus::InProgress);
}

#[tokio::test]
async fn handoff_and_my_cards_track_the_owner() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let bots = workspace.bots(&company.company_id).unwrap();
    let first = bots[0].id.clone();
    let second = bots[1].id.clone();
    let work = workspace
        .create_card(&company.company_id, card("handoff me", "in_progress"))
        .unwrap();
    workspace
        .assign_card(&company.company_id, &work.id, &first)
        .unwrap();
    assert!(workspace
        .cards_for_bot(&company.company_id, &first)
        .unwrap()
        .iter()
        .any(|card| card.id == work.id));
    workspace
        .handoff(&company.company_id, "owner", &work.id, &second)
        .unwrap();
    assert!(!workspace
        .cards_for_bot(&company.company_id, &first)
        .unwrap()
        .iter()
        .any(|card| card.id == work.id));
    assert!(workspace
        .cards_for_bot(&company.company_id, &second)
        .unwrap()
        .iter()
        .any(|card| card.id == work.id));
}

#[tokio::test]
async fn best_match_prefers_capability_then_load() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let required = vec!["rust".to_string()];
    let bot = workspace
        .best_match(&company.company_id, &required)
        .unwrap();
    assert!(bot.capabilities.iter().any(|capability| capability == "rust"));
}

#[tokio::test]
async fn roles_gate_capabilities() {
    let workspace = workspace();
    let company = company(&workspace).await;
    workspace
        .authorize(&company.company_id, "owner", Capability::ManageCompany)
        .unwrap();
    workspace
        .add_member(
            &company.company_id,
            "owner",
            Member {
                id: "viewer-1".into(),
                name: "Auditor".into(),
                role: Role::Viewer,
            },
        )
        .unwrap();
    workspace
        .authorize(&company.company_id, "viewer-1", Capability::View)
        .unwrap();
    let error = workspace
        .authorize(&company.company_id, "viewer-1", Capability::ManageBoard)
        .unwrap_err();
    assert!(matches!(error, WorkspaceError::Denied { .. }));
    assert!(matches!(
        workspace.authorize(&company.company_id, "ghost", Capability::View),
        Err(WorkspaceError::UnknownMember(_))
    ));
}

#[tokio::test]
async fn review_moves_post_through_automation() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let before = workspace
        .room(&company.company_id, "delivery")
        .unwrap()
        .messages
        .len();
    let card = workspace
        .create_card(&company.company_id, card("ship the thing", "in_progress"))
        .unwrap();
    workspace
        .move_card(&company.company_id, &card.id, CardStatus::Review)
        .unwrap();
    let after = workspace
        .room(&company.company_id, "delivery")
        .unwrap()
        .messages
        .len();
    assert_eq!(after, before + 1);
    assert!(workspace.analytics(&company.company_id).unwrap().automation_runs >= 1);
}

#[tokio::test]
async fn a_decided_session_creates_a_follow_up_card() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let bots = workspace.bots(&company.company_id).unwrap();
    let before = workspace.board(&company.company_id, None).unwrap().cards.len();
    let session = workspace
        .start_group_session(
            &company.company_id,
            "delivery",
            "Pick a risk",
            vec![bots[0].id.clone()],
        )
        .unwrap();
    workspace.record_turn(&session.id, "Retire the review queue.").unwrap();
    workspace
        .conclude_session(&session.id, "Retire the review queue")
        .unwrap();
    let after = workspace.board(&company.company_id, None).unwrap().cards.len();
    assert_eq!(after, before + 1);
}

#[tokio::test]
async fn disabled_rules_do_not_fire() {
    let workspace = workspace();
    let company = company(&workspace).await;
    workspace
        .set_rule_enabled(&company.company_id, "owner", "review-handoff", false)
        .unwrap();
    let before = workspace
        .room(&company.company_id, "delivery")
        .unwrap()
        .messages
        .len();
    let card = workspace
        .create_card(&company.company_id, card("quiet", "in_progress"))
        .unwrap();
    workspace
        .move_card(&company.company_id, &card.id, CardStatus::Review)
        .unwrap();
    let after = workspace
        .room(&company.company_id, "delivery")
        .unwrap()
        .messages
        .len();
    assert_eq!(after, before);
}

#[tokio::test]
async fn custom_rules_can_be_added() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let rule = AutomationRule {
        id: "announce-general".into(),
        name: "Announce in general".into(),
        enabled: true,
        trigger: Trigger::MessageInRoom {
            room: "general".into(),
        },
        actions: vec![Action::PostMessage {
            room: "general".into(),
            text: "ack: {{actor}}".into(),
        }],
    };
    let set = workspace
        .add_rule(&company.company_id, "owner", rule)
        .unwrap();
    assert!(set.rules.iter().any(|rule| rule.id == "announce-general"));
    let before = workspace
        .room(&company.company_id, "general")
        .unwrap()
        .messages
        .len();
    workspace
        .post_message(
            &company.company_id,
            "general",
            phoenix_company_workspace::HUMAN,
            "hello",
        )
        .unwrap();
    let after = workspace
        .room(&company.company_id, "general")
        .unwrap()
        .messages
        .len();
    assert!(after >= before + 2);
}

#[tokio::test]
async fn analytics_report_load_and_cycle_time() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let analytics = workspace.analytics(&company.company_id).unwrap();
    assert_eq!(analytics.board.total_cards, 6);
    assert_eq!(analytics.workload.len(), 6);
    assert!(analytics.balance > 0.0);
    assert!(analytics.average_cycle_hours >= 0.0);
}

#[tokio::test]
async fn policy_is_validated_and_stored() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let mut policy = CompanyPolicy::default();
    policy.autonomy_tier = "T3_autonomous".into();
    policy.daily_budget_usd = 250.0;
    policy.approval_threshold_usd = 50.0;
    let stored = workspace
        .set_policy(&company.company_id, "owner", policy.clone())
        .unwrap();
    assert_eq!(stored.autonomy_tier, "T3_autonomous");
    let mut broken = CompanyPolicy::default();
    broken.autonomy_tier = "T9".into();
    assert!(matches!(
        workspace.set_policy(&company.company_id, "owner", broken),
        Err(WorkspaceError::Invalid(_))
    ));
}

#[tokio::test]
async fn export_and_import_round_trip_stays_isolated() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let bundle = workspace.export(&company.company_id).await.unwrap();
    assert_eq!(bundle.board.cards.len(), 6);
    let imported = workspace.import(bundle).await.unwrap();
    assert_ne!(imported.company_id, company.company_id);
    assert_eq!(imported.slug, "alpha-works-copy1");
    let board = workspace.board(&imported.company_id, None).unwrap();
    assert_eq!(board.cards.len(), 6);
    assert!(board
        .cards
        .iter()
        .all(|card| card.company_id.as_deref() == Some(imported.company_id.as_str())));
    let original = workspace.board(&company.company_id, None).unwrap();
    let imported_ids: Vec<&str> = board.cards.iter().map(|card| card.id.as_str()).collect();
    assert!(original
        .cards
        .iter()
        .all(|card| !imported_ids.contains(&card.id.as_str())));
}

#[tokio::test]
async fn cloning_copies_structure_and_policy() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let mut policy = CompanyPolicy::default();
    policy.daily_budget_usd = 400.0;
    workspace
        .set_policy(&company.company_id, "owner", policy)
        .unwrap();
    let clone = workspace
        .clone_company(&company.company_id, "Alpha Two")
        .await
        .unwrap();
    assert_eq!(clone.archetype, company.archetype);
    assert_eq!(workspace.policy(&clone.company_id).unwrap().daily_budget_usd, 400.0);
    assert_eq!(workspace.bots(&clone.company_id).unwrap().len(), 6);
}

#[tokio::test]
async fn dashboard_totals_every_company() {
    let workspace = workspace();
    let first = company(&workspace).await;
    workspace
        .provision(request("Beta Labs", "research_lab"))
        .await
        .unwrap();
    let dashboard = workspace.dashboard().await.unwrap();
    assert_eq!(dashboard.totals.companies, 2);
    assert!(dashboard.totals.bots >= 12);
    assert!(dashboard.totals.open_cards >= 12);
    assert_eq!(
        dashboard
            .companies
            .iter()
            .find(|row| row.id == first.company_id)
            .map(|row| row.bots),
        Some(6)
    );
}

#[tokio::test]
async fn the_audit_log_records_changes() {
    let workspace = workspace();
    let company = company(&workspace).await;
    let card = workspace
        .create_card(&company.company_id, card("audited", "todo"))
        .unwrap();
    workspace
        .move_card(&company.company_id, &card.id, CardStatus::Done)
        .unwrap();
    let entries = workspace.audit_log(&company.company_id, 20).unwrap();
    assert!(entries.iter().any(|entry| entry.action == "card.moved"));
    assert!(entries.iter().any(|entry| entry.action == "company.provisioned"));
}

#[tokio::test]
async fn snapshots_survive_a_restart() {
    let store = std::sync::Arc::new(phoenix_company_workspace::MemorySnapshotStore::new());
    let first = workspace();
    first.attach_store(store.clone());
    let company = company(&first).await;
    first.save_now(&company.company_id).await.unwrap();
    first
        .register_in_index(&company.company_id)
        .await
        .unwrap();

    let restarted = workspace();
    restarted.attach_store(store);
    let loaded = restarted.restore().await.unwrap();
    assert_eq!(loaded, 1);
    assert_eq!(restarted.bots(&company.company_id).unwrap().len(), 6);
    assert_eq!(
        restarted.board(&company.company_id, None).unwrap().cards.len(),
        6
    );
    assert!(restarted.rooms(&company.company_id).unwrap().len() >= 5);
    assert_eq!(
        restarted.policy(&company.company_id).unwrap().autonomy_tier,
        "T2_collaborative"
    );
}

