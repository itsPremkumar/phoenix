//! Workspace behaviour, including the tenant-isolation gate.

use std::sync::Arc;

use phoenix_company_workspace::{
    blueprint, seed, BotStatus, CompanyWorkspace, InMemoryCompanyRepository, NewCard, NewProject,
    ProvisionRequest, WorkspaceError, HUMAN,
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

#[tokio::test]
async fn a_companys_employees_are_bot_profiles() {
    // A company's employee is a bot profile: the same bot the roster shows and
    // the Bots view lists, with the same soul and the same capabilities.
    //
    // Without this, a company has two lists of bots that look alike and are not
    // the same bots.
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .unwrap();
    let service = Arc::new(phoenix_bot::BotService::new(Arc::new(
        phoenix_bot::SurrealBotStore::new(repositories.bots.clone()),
    )));
    let workspace = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
    workspace.with_profiles(service.clone());

    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let roster = workspace.bots(&company.company_id).unwrap();
    assert!(!roster.is_empty(), "the company staffs its teams");

    for bot in &roster {
        let profile_id = bot
            .profile_id
            .as_deref()
            .expect("the employee has a bot profile");
        let profile = service
            .get_bot(profile_id)
            .await
            .unwrap()
            .expect("the bot profile is there");
        assert_eq!(profile.name, bot.name.to_lowercase());
        assert!(profile.soul.is_some(), "the profile carries a soul");
    }

    // And the company's bots are on the shared roster, so the Bots view lists
    // them with the rest.
    let listed = service.list_bots(None, None, 100).await.unwrap();
    assert_eq!(listed.len(), roster.len());
}

#[tokio::test]
async fn provisioning_staffs_and_equips_a_company() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();

    assert_eq!(company.company_id, "co-alpha-works");
    assert_eq!(company.slug, "alpha-works");
    assert_eq!(company.departments.len(), 3);
    assert_eq!(company.roles.len(), 6);
    assert_eq!(company.employments.len(), 6);

    let bots = workspace.bots(&company.company_id).unwrap();
    assert_eq!(bots.len(), 6);
    // Seeded cards are assigned, so a provisioned roster starts partly loaded.
    assert!(bots
        .iter()
        .all(|bot| matches!(bot.status, BotStatus::Available | BotStatus::Working)));

    let board = workspace.board(&company.company_id, None).unwrap();
    assert_eq!(board.cards.len(), 6);
    assert!(board
        .cards
        .iter()
        .all(|card| { card.company_id.as_deref() == Some(company.company_id.as_str()) }));

    let rooms = workspace.rooms(&company.company_id).unwrap();
    // three blueprint rooms plus one room per seeded project
    assert_eq!(rooms.len(), 5);

    let projects = workspace.projects(&company.company_id).unwrap();
    assert_eq!(projects.len(), 2);
}

#[tokio::test]
async fn duplicate_slugs_are_refused() {
    let workspace = workspace();
    workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let error = workspace
        .provision(request("Alpha  Works!", "research_lab"))
        .await
        .unwrap_err();
    assert!(matches!(error, WorkspaceError::DuplicateCompany(_)));
}

#[tokio::test]
async fn unknown_blueprints_are_refused() {
    let workspace = workspace();
    let error = workspace
        .provision(request("Gamma", "not_a_blueprint"))
        .await
        .unwrap_err();
    assert!(matches!(error, WorkspaceError::Invalid(_)));
}

#[tokio::test]
async fn two_companies_cannot_see_each_other() {
    let workspace = workspace();
    let alpha = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let beta = workspace
        .provision(request("Beta Labs", "research_lab"))
        .await
        .unwrap();

    let alpha_board = workspace.board(&alpha.company_id, None).unwrap();
    let beta_board = workspace.board(&beta.company_id, None).unwrap();
    let alpha_cards: Vec<&str> = alpha_board
        .cards
        .iter()
        .map(|card| card.id.as_str())
        .collect();
    assert!(beta_board
        .cards
        .iter()
        .all(|card| !alpha_cards.contains(&card.id.as_str())));

    let alpha_card = alpha_board.cards[0].id.clone();
    let beta_bot = workspace.bots(&beta.company_id).unwrap()[0].id.clone();
    let beta_project = workspace.projects(&beta.company_id).unwrap()[0].id.clone();

    assert!(matches!(
        workspace.move_card(&beta.company_id, &alpha_card, CardStatus::Done),
        Err(WorkspaceError::UnknownCard(_))
    ));
    assert!(matches!(
        workspace.assign_card(&alpha.company_id, &alpha_card, &beta_bot),
        Err(WorkspaceError::UnknownBot(_))
    ));
    assert!(matches!(
        workspace.create_card(
            &alpha.company_id,
            NewCard {
                title: "leak".into(),
                description: None,
                project_id: Some(beta_project),
                assignee: None,
                status: String::new(),
                priority: String::new(),
            }
        ),
        Err(WorkspaceError::ForeignResource { .. })
    ));
    assert!(matches!(
        workspace.post_message(&alpha.company_id, "general", &beta_bot, "hello"),
        Err(WorkspaceError::UnknownBot(_))
    ));
    assert!(matches!(
        workspace.room(&alpha.company_id, "lab-notes"),
        Err(WorkspaceError::UnknownRoom(_))
    ));
}

#[tokio::test]
async fn cards_move_and_metrics_follow() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let board = workspace.board(&company.company_id, None).unwrap();
    let before = workspace.board_metrics(&company.company_id, None).unwrap();
    let open = board
        .cards
        .iter()
        .find(|card| card.status != CardStatus::Done)
        .map(|card| card.id.clone())
        .unwrap();
    workspace
        .move_card(&company.company_id, &open, CardStatus::Done)
        .unwrap();
    let after = workspace.board_metrics(&company.company_id, None).unwrap();
    assert_eq!(after.done_cards, before.done_cards + 1);
    let moved = workspace
        .board(&company.company_id, None)
        .unwrap()
        .cards
        .into_iter()
        .find(|card| card.id == open)
        .unwrap();
    assert_eq!(moved.status, CardStatus::Done);
}

#[tokio::test]
async fn project_views_filter_the_company_board() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let project = workspace.projects(&company.company_id).unwrap()[0]
        .id
        .clone();
    let view = workspace
        .workspace(&company.company_id, Some(&project))
        .await
        .unwrap();
    assert!(!view.board.cards.is_empty());
    assert!(view
        .board
        .cards
        .iter()
        .all(|card| card.project_id.as_deref() == Some(project.as_str())));
    assert_eq!(view.bots.len(), 6);
    assert_eq!(view.rooms.len(), 5);
}

#[tokio::test]
async fn bots_track_their_card_load() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let bots = workspace.bots(&company.company_id).unwrap();
    let total_active: usize = bots.iter().map(|bot| bot.active_cards).sum();
    assert_eq!(total_active, 6);
    assert!(bots.iter().any(|bot| bot.status == BotStatus::Working));
    let bot = bots[0].id.clone();
    // An offline bot keeps its status even while holding cards.
    workspace
        .set_bot_status(&company.company_id, &bot, BotStatus::Offline)
        .unwrap();
    let offline = workspace
        .bots(&company.company_id)
        .unwrap()
        .into_iter()
        .find(|entry| entry.id == bot)
        .unwrap();
    assert_eq!(offline.status, BotStatus::Offline);
}

#[tokio::test]
async fn messages_append_and_senders_are_checked() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let bot = workspace.bots(&company.company_id).unwrap()[0].id.clone();
    let before = workspace
        .room(&company.company_id, "general")
        .unwrap()
        .messages
        .len();
    workspace
        .post_message(
            &company.company_id,
            "general",
            &bot,
            "Standing up the delivery room.",
        )
        .unwrap();
    workspace
        .post_message(&company.company_id, "general", HUMAN, "Acknowledged.")
        .unwrap();
    let room = workspace.room(&company.company_id, "general").unwrap();
    assert_eq!(room.messages.len(), before + 2);
    assert!(matches!(
        workspace.post_message(&company.company_id, "general", "stranger", "hi"),
        Err(WorkspaceError::UnknownBot(_))
    ));
    assert!(matches!(
        workspace.post_message(&company.company_id, "missing", HUMAN, "hi"),
        Err(WorkspaceError::UnknownRoom(_))
    ));
}

#[tokio::test]
async fn group_sessions_need_every_turn_before_a_decision() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let bots = workspace.bots(&company.company_id).unwrap();
    let participants = vec![bots[0].id.clone(), bots[1].id.clone()];
    let session = workspace
        .start_group_session(
            &company.company_id,
            "delivery",
            "Choose the release gate",
            participants,
        )
        .unwrap();
    assert_eq!(session.turns.len(), 2);
    assert!(matches!(
        workspace.conclude_session(&session.id, "ship it"),
        Err(WorkspaceError::Invalid(_))
    ));
    workspace
        .record_turn(&session.id, "Gate on evidence.")
        .unwrap();
    workspace
        .record_turn(&session.id, "Gate on review.")
        .unwrap();
    let concluded = workspace
        .conclude_session(&session.id, "Ship after review and evidence.")
        .unwrap();
    assert_eq!(concluded.status, "concluded");
    assert!(concluded.decision.is_some());
}

#[tokio::test]
async fn seeding_creates_three_companies_and_is_idempotent() {
    let workspace = workspace();
    let created = seed::seed_demo(&workspace).await.unwrap();
    assert_eq!(created.len(), 3);
    let again = seed::seed_demo(&workspace).await.unwrap();
    assert!(again.is_empty());
    let companies = workspace.list_companies().await.unwrap();
    assert_eq!(companies.len(), 3);
    for company in &companies {
        assert!(company.bots >= 6, "{} has bots", company.slug);
        assert!(company.projects >= 3, "{} has projects", company.slug);
        assert!(company.cards >= 6, "{} has cards", company.slug);
        assert!(company.rooms >= 5, "{} has rooms", company.slug);
    }
}

#[tokio::test]
async fn workspace_view_composes_every_surface() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let view = workspace
        .workspace(&company.company_id, None)
        .await
        .unwrap();
    assert_eq!(view.company.name, "Alpha Works");
    assert_eq!(view.bots.len(), 6);
    assert_eq!(view.projects.len(), 2);
    assert!(!view.board.cards.is_empty());
    assert_eq!(view.metrics.total_cards, view.board.cards.len());
    assert_eq!(view.rooms.len(), 5);
}

#[tokio::test]
async fn projects_can_be_added_after_provisioning() {
    let workspace = workspace();
    let company = workspace
        .provision(request("Alpha Works", "software_agency"))
        .await
        .unwrap();
    let bot = workspace.bots(&company.company_id).unwrap()[0].id.clone();
    let project = workspace
        .create_project(
            &company.company_id,
            NewProject {
                name: "Launch readiness".into(),
                summary: "Ship the first release.".into(),
                lead_bot: Some(bot),
            },
        )
        .unwrap();
    assert_eq!(
        project.status,
        phoenix_company_workspace::ProjectStatus::Planned
    );
    assert_eq!(workspace.projects(&company.company_id).unwrap().len(), 3);
    let rooms = workspace.rooms(&company.company_id).unwrap();
    assert!(rooms
        .iter()
        .any(|entry| entry.room.name == "project-launch-readiness"));
}

#[tokio::test]
async fn every_blueprint_provisions_a_working_company() {
    let workspace = workspace();
    for plan in blueprint::blueprints() {
        let name = format!("Demo {}", plan.key);
        let company = workspace
            .provision(request(&name, &plan.key))
            .await
            .unwrap();
        let view = workspace
            .workspace(&company.company_id, None)
            .await
            .unwrap();
        assert_eq!(view.bots.len(), blueprint::headcount(&plan));
        assert!(!view.board.cards.is_empty());
        assert_eq!(
            view.rooms.len(),
            plan.rooms.len() + plan.seed_projects.len()
        );
    }
}
