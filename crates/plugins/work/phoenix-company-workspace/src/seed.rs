//! Demo companies.
//!
//! Three companies of different shapes, each with its own roster, projects,
//! board and rooms. Seeding is additive and idempotent: a company whose slug
//! already exists is skipped, so the demo can be re-run.

use phoenix_company::CompanySpec;
use phoenix_kanban::CardStatus;

use crate::{
    slugify, CompanyWorkspace, NewCard, NewProject, ProvisionRequest, WorkspaceError, HUMAN,
};

/// The demo companies and their blueprints.
pub const DEMO: &[(&str, &str)] = &[
    ("Northwind Robotics", "software_agency"),
    ("Helios Studio", "design_studio"),
    ("Lumen Labs", "research_lab"),
];

/// Provision the demo companies that do not exist yet.
pub async fn seed_demo(workspace: &CompanyWorkspace) -> Result<Vec<CompanySpec>, WorkspaceError> {
    let mut created = Vec::new();
    for (name, blueprint) in DEMO {
        let slug = slugify(name);
        if workspace.resolve(&slug).await.is_ok() {
            continue;
        }
        let company = workspace
            .provision(ProvisionRequest {
                name: (*name).to_string(),
                blueprint: (*blueprint).to_string(),
                tagline: None,
                autonomy_tier: Some("T2_collaborative".into()),
            })
            .await?;
        decorate(workspace, &company.company_id)?;
        workspace.sync_projects_with_store(&company.company_id).await?;
        workspace.sync_board_with_store(&company.company_id).await?;
        workspace.sync_rooms_with_store(&company.company_id).await?;
        created.push(company);
    }
    Ok(created)
}

fn decorate(workspace: &CompanyWorkspace, company_id: &str) -> Result<(), WorkspaceError> {
    let bots = workspace.bots(company_id)?;
    let projects = workspace.projects(company_id)?;
    let first_project = projects.first().map(|project| project.id.clone());
    let lead = bots.first().map(|bot| bot.id.clone());
    let second = bots.get(1).map(|bot| bot.id.clone());

    if let Some(project) = &first_project {
        let _ = workspace.create_card(
            company_id,
            NewCard {
                title: "Close the first review".into(),
                description: Some("Sample card created by the demo seed.".into()),
                project_id: Some(project.clone()),
                assignee: lead.clone(),
                status: "in_progress".into(),
                priority: "high".into(),
            },
        )?;
        let _ = workspace.create_card(
            company_id,
            NewCard {
                title: "Prepare the weekly readout".into(),
                description: Some("Sample card created by the demo seed.".into()),
                project_id: Some(project.clone()),
                assignee: second.clone(),
                status: "todo".into(),
                priority: "medium".into(),
            },
        )?;
    }

    if let Some(board) = first_project.as_ref() {
        let cards = workspace.board(company_id, Some(board))?.cards;
        if let Some(done) = cards.iter().find(|card| card.status != CardStatus::Done) {
            let _ = workspace.move_card(company_id, &done.id, CardStatus::Done);
        }
    }

    for (speaker, text) in [
        (HUMAN, "Kickoff: this week we close the first milestone."),
        (
            lead.as_deref().unwrap_or(HUMAN),
            "I will take the review and report back in the delivery room.",
        ),
        (
            second.as_deref().unwrap_or(HUMAN),
            "I am preparing the readout and the evidence links.",
        ),
    ] {
        let _ = workspace.post_message(company_id, "general", speaker, text);
    }

    let participants: Vec<String> = bots.iter().take(2).map(|bot| bot.id.clone()).collect();
    if !participants.is_empty() {
        let session = workspace.start_group_session(
            company_id,
            "general",
            "Pick the one risk to retire this week",
            participants.clone(),
        )?;
        for (index, participant) in participants.iter().enumerate() {
            let position = format!(
                "Position {}: we should retire the review bottleneck first, because it blocks every downstream card.",
                index + 1
            );
            let _ = workspace.record_turn(&session.id, &position);
            let _ = participant;
        }
        let _ = workspace.conclude_session(
            &session.id,
            "Retire the review bottleneck this week; the readout follows.",
        );
    }

    let _ = workspace.create_project(
        company_id,
        NewProject {
            name: "Quarterly operating review".into(),
            summary: "Sample project created by the demo seed.".into(),
            lead_bot: lead,
        },
    )?;
    Ok(())
}
