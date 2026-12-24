#![forbid(unsafe_code)]
pub mod analytics;
pub mod api;
pub mod automation;
pub mod blueprint;
pub mod bundle;
pub mod persistence;
pub mod policy;
pub mod work;

pub use analytics::CompanyAnalytics;
pub use automation::{Action, AutomationRule, AutomationRuleSet, Trigger};
pub use bundle::CompanyBundle;
pub use persistence::{KvSnapshotStore, MemorySnapshotStore, SnapshotStore, WorkspaceSnapshot};
pub use policy::{Capability, CompanyPolicy, Member, Role};
pub use work::{CompanyWorkBoard, NewWorkItem, WorkItemTransition, WORK_METADATA_KEY};

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use phoenix_company::{
    ApexDirective, CompanyPluginRepository, CompanyRole, CompanySpec, Department, Employment,
    ReleaseTracker,
};
use phoenix_kanban::{
    services::{CardDraft, CardPatch, CardScope, KanbanService},
    BoardMetrics, CardPriority, CardStatus, KanbanBoard, KanbanCard,
};
use phoenix_messages::{ChatMessage, GroupRoom, RoomMode};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

use crate::automation::{Event, EventContext};

pub const WORKSPACE_SERVICE: &str = "company.workspace";
pub const WORKSPACE_TOOL: &str = "workspace_ops";
pub const HUMAN: &str = "human";
pub const BOT_CAPACITY: usize = 3;
pub const SYSTEM: &str = "system";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    #[error("company {0} is unknown")]
    UnknownCompany(String),
    #[error("company {0} already exists")]
    DuplicateCompany(String),
    #[error("{resource} {id} does not belong to company {company}")]
    ForeignResource {
        resource: &'static str,
        id: String,
        company: String,
    },
    #[error("bot {0} is unknown in this company")]
    UnknownBot(String),
    #[error("project {0} is unknown in this company")]
    UnknownProject(String),
    #[error("room {0} is unknown in this company")]
    UnknownRoom(String),
    #[error("card {0} is unknown in this company")]
    UnknownCard(String),
    #[error("member {member} may not {capability} in company {company}")]
    Denied {
        member: String,
        capability: &'static str,
        company: String,
    },
    #[error("member {0} is unknown in this company")]
    UnknownMember(String),
    #[error("column {column} is at its WIP limit of {limit}")]
    WipLimit { column: String, limit: usize },
    #[error("card {card} is blocked by {blockers:?}")]
    Blocked { card: String, blockers: Vec<String> },
    #[error("automation rule {0} is unknown")]
    UnknownRule(String),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("storage error: {0}")]
    Storage(String),
}

pub(crate) fn storage(error: phoenix_core::PhoenixError) -> WorkspaceError {
    WorkspaceError::Storage(error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotStatus {
    Available,
    Working,
    InReview,
    Offline,
}

impl BotStatus {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "available" => Self::Available,
            "working" => Self::Working,
            "in_review" => Self::InReview,
            "offline" => Self::Offline,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Working => "working",
            Self::InReview => "in_review",
            Self::Offline => "offline",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    pub company_id: String,
    pub name: String,
    pub title: String,
    pub department_id: String,
    pub department_name: String,
    pub role_id: String,
    pub capabilities: Vec<String>,
    pub status: BotStatus,
    pub active_cards: usize,
    pub workload_percent: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    Planned,
    Active,
    AtRisk,
    Shipped,
    Archived,
}

impl ProjectStatus {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "planned" => Self::Planned,
            "active" => Self::Active,
            "at_risk" => Self::AtRisk,
            "shipped" => Self::Shipped,
            "archived" => Self::Archived,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Active => "active",
            Self::AtRisk => "at_risk",
            Self::Shipped => "shipped",
            Self::Archived => "archived",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub company_id: String,
    pub name: String,
    pub summary: String,
    pub status: ProjectStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_bot: Option<String>,
    pub milestones: Vec<Milestone>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompanyRoom {
    pub company_id: String,
    pub room: GroupRoom,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupTurn {
    pub index: usize,
    pub speaker: String,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupSession {
    pub id: String,
    pub company_id: String,
    pub room: String,
    pub agenda: String,
    pub turns: Vec<GroupTurn>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvisionRequest {
    pub name: String,
    #[serde(default)]
    pub blueprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autonomy_tier: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompanyPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autonomy_tier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProject {
    pub name: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_bot: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCard {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub priority: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanySummary {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub archetype: String,
    pub status: String,
    pub bots: usize,
    pub projects: usize,
    pub cards: usize,
    pub open_cards: usize,
    pub rooms: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceView {
    pub company: CompanySpec,
    pub bots: Vec<Bot>,
    pub projects: Vec<Project>,
    pub board: KanbanBoard,
    pub metrics: BoardMetrics,
    pub rooms: Vec<RoomSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSummary {
    pub name: String,
    pub purpose: String,
    pub mode: String,
    #[serde(default)]
    pub category: Option<String>,
    pub members: usize,
    pub messages: usize,
}

#[derive(Default)]
struct WorkspaceState {
    companies: BTreeMap<String, CompanySpec>,
    boards: BTreeMap<String, KanbanBoard>,
    bots: BTreeMap<String, Vec<Bot>>,
    projects: BTreeMap<String, Vec<Project>>,
    rooms: BTreeMap<String, Vec<CompanyRoom>>,
    sessions: BTreeMap<String, GroupSession>,
    wip: BTreeMap<String, BTreeMap<String, usize>>,
    policies: BTreeMap<String, CompanyPolicy>,
    members: BTreeMap<String, Vec<Member>>,
    automation: BTreeMap<String, AutomationRuleSet>,
    audit: BTreeMap<String, Vec<AuditEntry>>,
    automation_runs: usize,
    sequence: u64,
}

pub struct CompanyWorkspace {
    repository: Arc<dyn CompanyPluginRepository>,
    state: Arc<Mutex<WorkspaceState>>,
    snapshots: Mutex<Option<Arc<dyn SnapshotStore>>>,
    snapshot_writes: Arc<tokio::sync::Mutex<()>>,
    profiles: Mutex<Option<Arc<phoenix_bot::BotService>>>,
    project_repo: Mutex<Option<Arc<dyn phoenix_storage_surrealdb::ProjectRepository>>>,
    kanban_repo: Mutex<Option<Arc<dyn phoenix_kanban::KanbanRepository>>>,
    /// The canonical card write path. Board operations go through this service
    /// (and therefore through `SurrealKanbanStore`) instead of mutating a
    /// second, in-memory card store (PA-01).
    kanban_service: Mutex<Option<Arc<KanbanService>>>,
    /// Automation rules can fire from synchronous workspace methods, so their
    /// card writes are handed to a dedicated async writer instead of mutating
    /// the in-memory board (PA-01).
    automation_writer: Mutex<Option<Arc<AutomationWriter>>>,
    group_repo: Mutex<Option<Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>>>,
    message_repo: Mutex<Option<Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>>>,
}

impl std::fmt::Debug for CompanyWorkspace {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("CompanyWorkspace")
    }
}

impl CompanyWorkspace {
    pub fn new(repository: Arc<dyn CompanyPluginRepository>) -> Self {
        Self {
            repository,
            state: Arc::new(Mutex::new(WorkspaceState::default())),
            snapshots: Mutex::new(None),
            snapshot_writes: Arc::new(tokio::sync::Mutex::new(())),
            profiles: Mutex::new(None),
            project_repo: Mutex::new(None),
            kanban_repo: Mutex::new(None),
            kanban_service: Mutex::new(None),
            automation_writer: Mutex::new(None),
            group_repo: Mutex::new(None),
            message_repo: Mutex::new(None),
        }
    }

    pub fn with_projects(
        &self,
        repo: Arc<dyn phoenix_storage_surrealdb::ProjectRepository>,
    ) -> &Self {
        let mut slot = self
            .project_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = Some(repo);
        self
    }

    pub fn with_kanban(&self, repo: Arc<dyn phoenix_kanban::KanbanRepository>) -> &Self {
        let mut slot = self
            .kanban_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *slot = Some(repo.clone());
        let mut service = self
            .kanban_service
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if service.is_none() {
            *service = Some(Arc::new(KanbanService::new(repo)));
        }
        self
    }

    /// Adopt the host's canonical `KanbanService` so workspace tools and the
    /// Kanban API operate on exactly the same service instance (PA-01).
    pub fn with_kanban_service(&self, service: Arc<KanbanService>) -> &Self {
        *self
            .kanban_service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(service);
        self
    }

    pub fn with_groups(
        &self,
        groups: Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>,
        messages: Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>,
    ) -> &Self {
        *self
            .group_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(groups);
        *self
            .message_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(messages);
        self
    }

    fn project_repo(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::ProjectRepository>> {
        self.project_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn kanban_repo(&self) -> Option<Arc<dyn phoenix_kanban::KanbanRepository>> {
        self.kanban_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn kanban_service(&self) -> Option<Arc<KanbanService>> {
        self.kanban_service
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn automation_writer(&self) -> Result<Arc<AutomationWriter>, WorkspaceError> {
        let mut slot = self
            .automation_writer
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(writer) = slot.as_ref() {
            return Ok(Arc::clone(writer));
        }
        let writer = Arc::new(AutomationWriter::start()?);
        *slot = Some(Arc::clone(&writer));
        Ok(writer)
    }

    fn kanban_error(error: phoenix_core::PhoenixError) -> WorkspaceError {
        match error {
            phoenix_core::PhoenixError::NotFound { id, .. } => WorkspaceError::UnknownCard(id),
            other => WorkspaceError::Storage(other.to_string()),
        }
    }

    fn group_repo(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::GroupGraphRepository>> {
        self.group_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn message_repo(&self) -> Option<Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>> {
        self.message_repo
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub async fn sync_project_row(
        &self,
        company_id: &str,
        project: &Project,
    ) -> Result<(), WorkspaceError> {
        let Some(repo) = self.project_repo() else {
            return Ok(());
        };
        if repo
            .get_project(&project.id)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?
            .is_some()
        {
            return Ok(());
        }
        let state_str = project.status.as_str();
        let row = phoenix_storage_surrealdb::ProjectRow {
            id: project.id.clone(),
            name: project.name.clone(),
            description: Some(project.summary.clone()),
            constitution: "{}".to_string(),
            phase: "execution".to_string(),
            state: state_str.to_string(),
            owner_id: Some(phoenix_storage_surrealdb::configured_owner()),
            created_at: project.created_at.to_rfc3339(),
            updated_at: Some(Utc::now().to_rfc3339()),
            archived_at: None,
            company_id: Some(company_id.to_string()),
            folder: None,
            presentation: None,
        };
        repo.upsert_project(&row)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))
    }

    pub async fn sync_projects_with_store(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(repo) = self.project_repo() else {
            return Ok(());
        };
        let existing = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.projects.get(company_id).cloned().unwrap_or_default()
        };
        for project in &existing {
            self.sync_project_row(company_id, project).await?;
        }
        let store_rows = repo
            .list_projects(500)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let list = state.projects.entry(company_id.to_string()).or_default();
        for row in store_rows {
            if row.archived_at.is_some() || row.company_id.as_deref() != Some(company_id) {
                continue;
            }
            if list.iter().any(|p| p.id == row.id || p.name == row.name) {
                continue;
            }
            let status = ProjectStatus::parse(&row.state).unwrap_or(match row.state.as_str() {
                "completed" | "done" => ProjectStatus::Shipped,
                _ => ProjectStatus::Active,
            });
            let created_at = chrono::DateTime::parse_from_rfc3339(&row.created_at)
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            list.push(Project {
                id: row.id,
                company_id: company_id.to_string(),
                name: row.name,
                summary: row.description.unwrap_or_default(),
                status,
                lead_bot: None,
                milestones: Vec::new(),
                created_at,
            });
        }
        Ok(())
    }

    pub async fn sync_card_row(
        &self,
        company_id: &str,
        card: &KanbanCard,
    ) -> Result<(), WorkspaceError> {
        let Some(repo) = self.kanban_repo() else {
            return Ok(());
        };
        let board_id = phoenix_kanban::storage::surrealdb::company_board(company_id);
        let mut card = card.clone();
        if card.company_id.is_none() {
            card.company_id = Some(company_id.to_string());
        }
        repo.save_card(&board_id, &card)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))
    }

    /// The Kanban store is the single source of truth for cards. Seed it from
    /// a freshly provisioned local board only when it has no cards yet, then
    /// replace the in-memory projection with what the store actually holds.
    pub async fn sync_board_with_store(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let Some(repo) = self.kanban_repo() else {
            return Ok(());
        };
        let board_id = phoenix_kanban::storage::surrealdb::company_board(company_id);
        let store_cards = repo
            .list_cards(&board_id, None, None)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;

        if store_cards.is_empty() {
            let to_push: Vec<KanbanCard> = {
                let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                state
                    .boards
                    .get(company_id)
                    .map(|board| board.cards.clone())
                    .unwrap_or_default()
            };
            for card in &to_push {
                self.sync_card_row(company_id, card).await?;
            }
        }

        let authoritative = repo
            .list_cards(&board_id, None, None)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let board = state
                .boards
                .entry(company_id.to_string())
                .or_insert_with(|| KanbanBoard::new(board_id.clone(), company_id.to_string()));
            board.cards = authoritative;
        }
        self.recalculate_workload(company_id);
        Ok(())
    }

    /// Refresh the in-memory board projection after an authoritative Kanban
    /// write. A failed projection refresh must not turn a successful store
    /// write into an error: the caller would retry and create a duplicate card.
    pub(crate) async fn refresh_board_projection(&self, company_id: &str) {
        if let Err(error) = self.sync_board_with_store(company_id).await {
            tracing::warn!(
                company = company_id,
                %error,
                "board projection refresh failed after a successful Kanban write"
            );
        }
    }

    fn company_group_name(company_id: &str, room_name: &str) -> String {
        format!("company:{company_id}:{room_name}")
    }

    async fn ensure_group_row(
        &self,
        groups: &dyn phoenix_storage_surrealdb::GroupGraphRepository,
        company_id: &str,
        room: &GroupRoom,
    ) -> Result<phoenix_storage_surrealdb::groups::GroupRow, WorkspaceError> {
        let group_name = Self::company_group_name(company_id, &room.name);
        let owner = phoenix_storage_surrealdb::configured_owner();
        // Company rooms belong to the configured owner. The previous
        // installation-wide fallback reused a same-named room from another
        // owner, which is exactly the cross-tenant lookup the owner-scoped
        // trait removes; a missing row is now created for this owner instead.
        let existing = groups
            .get_group_by_name_for_owner(&group_name, &owner)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        let policy = json!({
            "mode": room.mode,
            "category": room.category,
            "company_id": company_id,
            "room": room.name,
        })
        .to_string();
        let group = match existing {
            Some(row) => row,
            None => {
                let row = phoenix_storage_surrealdb::groups::GroupRow {
                    id: format!("grp_{}", uuid::Uuid::now_v7().simple()),
                    name: group_name,
                    parent_id: None,
                    project_id: None,
                    description: room.description.clone(),
                    state: room.status.as_str().to_string(),
                    policy,
                    owner_id: Some(owner.to_string()),
                    created_at: room.created_at.to_rfc3339(),
                    updated_at: Some(room.updated_at.to_rfc3339()),
                    archived_at: None,
                };
                groups
                    .insert_group(&row)
                    .await
                    .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
                row
            }
        };
        let current = groups
            .list_group_members(&group.id)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        for member in &room.members {
            if !current.iter().any(|row| &row.bot_name == member) {
                groups
                    .add_group_member(&group.id, member, None)
                    .await
                    .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
            }
        }
        Ok(group)
    }

    pub async fn sync_room_message(
        &self,
        company_id: &str,
        room_name: &str,
        message: &ChatMessage,
    ) -> Result<(), WorkspaceError> {
        let (Some(groups), Some(messages)) = (self.group_repo(), self.message_repo()) else {
            return Ok(());
        };
        let room = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state
                .rooms
                .get(company_id)
                .and_then(|rooms| rooms.iter().find(|entry| entry.room.name == room_name))
                .map(|entry| entry.room.clone())
        };
        let Some(room) = room else {
            return Ok(());
        };
        let group = self
            .ensure_group_row(groups.as_ref(), company_id, &room)
            .await?;
        if messages
            .get_owner_message(&message.id)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?
            .is_some()
        {
            return Ok(());
        }
        let kind = if message.kind.trim().is_empty() {
            "text".to_string()
        } else {
            message.kind.clone()
        };
        let row = phoenix_storage_surrealdb::AgentMessageRow {
            id: message.id.clone(),
            swarm_id: None,
            topic: None,
            from_bot: message.sender.clone(),
            to_bot: message.to.clone(),
            kind,
            content: message.content.clone(),
            payload: serde_json::to_string(message).unwrap_or_else(|_| "{}".into()),
            correlation_id: None,
            group_id: Some(group.id),
            reply_to: message.reply_to.clone(),
            pinned: message.pinned,
            status: if message.read == Some(true) {
                "read".into()
            } else {
                "unread".into()
            },
            read_at: message
                .read
                .filter(|read| *read)
                .map(|_| message.at.to_rfc3339()),
            acked_at: None,
            created_at: message.at.to_rfc3339(),
        };
        messages
            .insert_owner_message(&row)
            .await
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        Ok(())
    }

    pub async fn sync_rooms_with_store(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let (Some(groups), Some(messages)) = (self.group_repo(), self.message_repo()) else {
            return Ok(());
        };
        let local_rooms = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.rooms.get(company_id).cloned().unwrap_or_default()
        };
        for entry in &local_rooms {
            let group = self
                .ensure_group_row(groups.as_ref(), company_id, &entry.room)
                .await?;
            let store_rows = messages
                .list_owner_messages(Some(&group.id), None, 500)
                .await
                .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
            for msg in &entry.messages {
                if !store_rows.iter().any(|row| row.id == msg.id) {
                    self.sync_room_message(company_id, &entry.room.name, msg)
                        .await?;
                }
            }
            let mut pulled = Vec::new();
            for row in store_rows {
                if entry.messages.iter().any(|m| m.id == row.id) {
                    continue;
                }
                let msg = if let Ok(mut parsed) = serde_json::from_str::<ChatMessage>(&row.payload)
                {
                    if parsed.id.is_empty() {
                        parsed.id = row.id.clone();
                    }
                    if parsed.room_name.is_none() {
                        parsed.room_name = Some(entry.room.name.clone());
                    }
                    parsed
                } else {
                    let at = chrono::DateTime::parse_from_rfc3339(&row.created_at)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now());
                    let mut m = ChatMessage::new(row.id, row.from_bot, row.content, row.kind)
                        .in_room(&entry.room.name);
                    m.at = at;
                    m.to = row.to_bot;
                    m.reply_to = row.reply_to;
                    m.pinned = row.pinned;
                    m.read = Some(row.status == "read");
                    m
                };
                pulled.push(msg);
            }
            if !pulled.is_empty() {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(rooms) = state.rooms.get_mut(company_id) {
                    if let Some(target) = rooms.iter_mut().find(|r| r.room.name == entry.room.name)
                    {
                        for msg in pulled {
                            if !target.messages.iter().any(|m| m.id == msg.id) {
                                target.messages.push(msg);
                            }
                        }
                        target.messages.sort_by_key(|m| m.at);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn with_profiles(&self, service: Arc<phoenix_bot::BotService>) -> &Self {
        let mut profiles = self
            .profiles
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *profiles = Some(service);
        self
    }

    pub fn repository(&self) -> Arc<dyn CompanyPluginRepository> {
        self.repository.clone()
    }

    pub async fn resolve(&self, id_or_slug: &str) -> Result<CompanySpec, WorkspaceError> {
        if let Some(company) = self
            .repository
            .get_company(id_or_slug)
            .await
            .map_err(storage)?
        {
            return Ok(company);
        }
        let companies = self.repository.list_companies().await.map_err(storage)?;
        companies
            .into_iter()
            .find(|company| company.slug == id_or_slug)
            .ok_or_else(|| WorkspaceError::UnknownCompany(id_or_slug.to_string()))
    }

    pub async fn list_companies(&self) -> Result<Vec<CompanySummary>, WorkspaceError> {
        let companies = self.repository.list_companies().await.map_err(storage)?;
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        Ok(companies
            .into_iter()
            .map(|company| {
                let id = company.company_id.clone();
                let board = state.boards.get(&id);
                let cards = board.map(|board| board.cards.len()).unwrap_or(0);
                let open = board
                    .map(|board| {
                        board
                            .cards
                            .iter()
                            .filter(|card| card.status != CardStatus::Done)
                            .count()
                    })
                    .unwrap_or(0);
                CompanySummary {
                    id: id.clone(),
                    name: company.name,
                    slug: company.slug,
                    archetype: company.archetype,
                    status: company.state,
                    bots: state.bots.get(&id).map(Vec::len).unwrap_or(0),
                    projects: state.projects.get(&id).map(Vec::len).unwrap_or(0),
                    cards,
                    open_cards: open,
                    rooms: state.rooms.get(&id).map(Vec::len).unwrap_or(0),
                }
            })
            .collect())
    }

    pub async fn provision(
        &self,
        request: ProvisionRequest,
    ) -> Result<CompanySpec, WorkspaceError> {
        let name = request.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(WorkspaceError::Invalid(
                "company name must be 1..=80 characters".into(),
            ));
        }
        let key = if request.blueprint.trim().is_empty() {
            "software_agency"
        } else {
            request.blueprint.trim()
        };
        let plan = blueprint::blueprint(key).ok_or_else(|| {
            WorkspaceError::Invalid(format!(
                "unknown blueprint {key}; available: {}",
                blueprint::blueprints()
                    .iter()
                    .map(|plan| plan.key.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
        let slug = slugify(&name);
        let company_id = format!("co-{slug}");
        if self
            .repository
            .get_company(&slug)
            .await
            .map_err(storage)?
            .is_some()
            || self
                .repository
                .get_company(&company_id)
                .await
                .map_err(storage)?
                .is_some()
        {
            return Err(WorkspaceError::DuplicateCompany(slug));
        }

        let mut company = CompanySpec::new(&company_id, &name, &plan.key);
        company.slug = slug.clone();
        company.description = request.tagline.unwrap_or_else(|| plan.tagline.clone());
        if let Some(tier) = request.autonomy_tier {
            company.charter.autonomy_tier = tier;
        }

        let mut employments: Vec<Employment> = Vec::new();
        let mut bots: Vec<Bot> = Vec::new();
        let mut index = 0usize;
        for (department_index, department) in plan.departments.iter().enumerate() {
            let department_id = format!("dept-{slug}-{}", department_index + 1);
            let mut lead: Option<String> = None;
            for role in &department.roles {
                let role_id = format!("role-{slug}-{}-{}", department_index + 1, index + 1);
                index += 1;
                company.roles.push(CompanyRole {
                    role_id: role_id.clone(),
                    title: role.title.clone(),
                    department: department_id.clone(),
                    responsibilities: role.responsibilities.clone(),
                    required_capabilities: role.capabilities.clone(),
                });
                let employment_id = format!("emp-{slug}-{index}");
                if lead.is_none() {
                    lead = Some(employment_id.clone());
                }
                let name_for_bot = bot_name(&plan.key, index - 1);
                employments.push(Employment {
                    employment_id: employment_id.clone(),
                    bot_name: name_for_bot.clone(),
                    role_id: role_id.clone(),
                    department_id: department_id.clone(),
                    employment_type: "agent".into(),
                    status: "active".into(),
                    performance_score: Some(94.0),
                    hired_at: Utc::now(),
                });
                bots.push(Bot {
                    id: employment_id.clone(),
                    profile_id: None,
                    company_id: company_id.clone(),
                    name: name_for_bot,
                    title: role.title.clone(),
                    department_id: department_id.clone(),
                    department_name: department.name.clone(),
                    role_id,
                    capabilities: role.capabilities.clone(),
                    status: BotStatus::Available,
                    active_cards: 0,
                    workload_percent: 0,
                });
            }
            company.departments.push(Department {
                id: department_id,
                name: department.name.clone(),
                description: department.purpose.clone(),
                lead_agent: lead,
            });
        }
        company.employments = employments.clone();
        company.updated_at = Utc::now();

        self.repository
            .save_company(&company)
            .await
            .map_err(storage)?;
        for employment in &employments {
            self.repository
                .hire_employee(employment)
                .await
                .map_err(storage)?;
        }

        let mut board = KanbanBoard::new(format!("board-{slug}"), plan.board_name.clone());
        let mut rooms: Vec<CompanyRoom> = Vec::new();
        let members: Vec<String> = std::iter::once(HUMAN.to_string())
            .chain(bots.iter().map(|bot| bot.id.clone()))
            .collect();
        for (room_index, plan_room) in plan.rooms.iter().enumerate() {
            let mut room = GroupRoom::new(plan_room.name.clone(), members.clone());
            room.mode = parse_mode(&plan_room.mode);
            room.description = Some(plan_room.purpose.clone());
            room.category = Some("company".into());
            let mut messages = Vec::new();
            messages.push(
                ChatMessage::new(
                    format!("msg-{slug}-r{}-1", room_index + 1),
                    "system",
                    format!("{} opened. Purpose: {}", plan_room.name, plan_room.purpose),
                    "system",
                )
                .in_room(plan_room.name.clone()),
            );
            rooms.push(CompanyRoom {
                company_id: company_id.clone(),
                room,
                messages,
            });
        }

        let mut projects: Vec<Project> = Vec::new();
        for (project_index, project_name) in plan.seed_projects.iter().enumerate() {
            let project = Project {
                id: format!("prj-{slug}-{}", project_index + 1),
                company_id: company_id.clone(),
                name: project_name.clone(),
                summary: format!("{} workstream for {}.", project_name, name),
                status: if project_index == 0 {
                    ProjectStatus::Active
                } else {
                    ProjectStatus::Planned
                },
                lead_bot: bots.get(project_index).map(|bot| bot.id.clone()),
                milestones: vec![Milestone {
                    id: format!("ms-{slug}-{}-1", project_index + 1),
                    title: "First review".into(),
                    done: false,
                }],
                created_at: Utc::now(),
            };
            projects.push(project);
        }

        for (project_index, project) in projects.iter().enumerate() {
            let mut room = GroupRoom::new(
                format!("project-{}", slug_for(&project.name)),
                members.clone(),
            );
            room.mode = RoomMode::RoundRobin;
            room.description = Some(format!("Delivery room for {}", project.name));
            room.category = Some("project".into());
            rooms.push(CompanyRoom {
                company_id: company_id.clone(),
                room,
                messages: vec![ChatMessage::new(
                    format!("msg-{slug}-p{}-1", project_index + 1),
                    "system",
                    format!("Project room for {} opened.", project.name),
                    "system",
                )],
            });
        }

        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            for (project_index, project) in projects.iter().enumerate() {
                for offset in 0..3 {
                    let status = match (project_index + offset) % 3 {
                        0 => CardStatus::Backlog,
                        1 => CardStatus::InProgress,
                        _ => CardStatus::Review,
                    };
                    let assignee = bots
                        .get((project_index + offset) % bots.len().max(1))
                        .map(|bot| bot.id.clone());
                    let mut card = KanbanCard::new(
                        format!("card-{slug}-{}-{}", project_index + 1, offset + 1),
                        format!("{} - step {}", project.name, offset + 1),
                        status.clone(),
                    );
                    card.company_id = Some(company_id.clone());
                    card.project_id = Some(project.id.clone());
                    card.project_name = Some(project.name.clone());
                    card.assignee = assignee;
                    card.description = Some(format!(
                        "Seeded {} card for {}.",
                        status.as_str(),
                        project.name
                    ));
                    board.cards.push(card);
                }
            }
            state.boards.insert(company_id.clone(), board);
            state.bots.insert(company_id.clone(), bots);
            state.projects.insert(company_id.clone(), projects);
            state.rooms.insert(company_id.clone(), rooms);
        }
        self.ensure_profiles(&company_id).await?;
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.companies.insert(company_id.clone(), company.clone());
            state.wip.entry(company_id.clone()).or_default().extend([
                ("review".to_string(), 4usize),
                ("in_progress".to_string(), 6),
            ]);
            state
                .policies
                .insert(company_id.clone(), CompanyPolicy::default());
            state.members.insert(
                company_id.clone(),
                vec![Member {
                    id: "owner".to_string(),
                    name: "Operator".to_string(),
                    role: Role::Owner,
                }],
            );
            state
                .automation
                .insert(company_id.clone(), AutomationRuleSet::shipped());
            state
                .audit
                .entry(company_id.clone())
                .or_default()
                .push(AuditEntry {
                    at: Utc::now(),
                    actor: SYSTEM.to_string(),
                    action: "company.provisioned".to_string(),
                    subject: company_id.clone(),
                    detail: Some(plan.key.clone()),
                });
        }
        self.recalculate_workload(&company_id);
        self.save_now(&company_id).await?;
        self.register_in_index(&company_id).await?;
        Ok(company)
    }

    pub async fn update_company(
        &self,
        id_or_slug: &str,
        patch: CompanyPatch,
    ) -> Result<CompanySpec, WorkspaceError> {
        let mut company = self.resolve(id_or_slug).await?;
        let company_id = company.company_id.clone();
        if let Some(name) = patch.name.as_deref() {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > 80 {
                return Err(WorkspaceError::Invalid(
                    "company name must be 1..=80 characters".into(),
                ));
            }
            company.name = name.to_string();
        }
        if let Some(description) = patch.description {
            company.description = description;
        }
        if let Some(tier) = patch.autonomy_tier {
            company.charter.autonomy_tier = tier;
        }
        company.updated_at = Utc::now();
        self.repository
            .save_company(&company)
            .await
            .map_err(storage)?;
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.companies.insert(company_id.clone(), company.clone());
            state
                .audit
                .entry(company_id.clone())
                .or_default()
                .push(AuditEntry {
                    at: Utc::now(),
                    actor: SYSTEM.to_string(),
                    action: "company.updated".to_string(),
                    subject: company_id.clone(),
                    detail: None,
                });
        }
        self.save_now(&company_id).await?;
        Ok(company)
    }

    pub async fn delete_company(&self, id_or_slug: &str) -> Result<(), WorkspaceError> {
        let company = self.resolve(id_or_slug).await?;
        let company_id = company.company_id.clone();
        let deleted = self
            .repository
            .delete_company(&company_id)
            .await
            .map_err(storage)?;
        if !deleted {
            self.repository
                .delete_company(id_or_slug)
                .await
                .map_err(storage)?;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.companies.remove(&company_id);
            state.boards.remove(&company_id);
            state.bots.remove(&company_id);
            state.projects.remove(&company_id);
            state.rooms.remove(&company_id);
            state
                .sessions
                .retain(|_id, session| session.company_id.as_str() != company_id.as_str());
            state.wip.remove(&company_id);
            state.policies.remove(&company_id);
            state.members.remove(&company_id);
            state.automation.remove(&company_id);
            state.audit.remove(&company_id);
        }
        self.forget_company(&company_id).await?;
        Ok(())
    }

    pub async fn workspace(
        &self,
        id_or_slug: &str,
        project: Option<&str>,
    ) -> Result<WorkspaceView, WorkspaceError> {
        let company = self.resolve(id_or_slug).await?;
        let company_id = company.company_id.clone();
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get(&company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.clone()))?;
        let board = match project {
            Some(project_id) => {
                let mut filtered = board.clone();
                filtered
                    .cards
                    .retain(|card| card.project_id.as_deref() == Some(project_id));
                filtered
            }
            None => board,
        };
        let metrics = board.metrics();
        let rooms = state
            .rooms
            .get(&company_id)
            .map(|rooms| {
                rooms
                    .iter()
                    .map(|entry| RoomSummary {
                        name: entry.room.name.clone(),
                        purpose: entry.room.description.clone().unwrap_or_default(),
                        mode: format!("{:?}", entry.room.mode).to_lowercase(),
                        category: entry.room.category.clone(),
                        members: entry.room.members.len(),
                        messages: entry.messages.len(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(WorkspaceView {
            company: company.clone(),
            bots: state.bots.get(&company_id).cloned().unwrap_or_default(),
            projects: state.projects.get(&company_id).cloned().unwrap_or_default(),
            board,
            metrics,
            rooms,
        })
    }

    pub fn bots(&self, company_id: &str) -> Result<Vec<Bot>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .bots
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn set_bot_status(
        &self,
        company_id: &str,
        bot_id: &str,
        status: BotStatus,
    ) -> Result<Bot, WorkspaceError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let bots = state
            .bots
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let bot = bots
            .iter_mut()
            .find(|bot| bot.id == bot_id)
            .ok_or_else(|| WorkspaceError::UnknownBot(bot_id.to_string()))?;
        bot.status = status;
        Ok(bot.clone())
    }

    pub fn projects(&self, company_id: &str) -> Result<Vec<Project>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .projects
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn create_project(
        &self,
        company_id: &str,
        request: NewProject,
    ) -> Result<Project, WorkspaceError> {
        let name = request.name.trim().to_string();
        if name.is_empty() {
            return Err(WorkspaceError::Invalid("project name is empty".into()));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let bots = state
            .bots
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        if let Some(lead) = &request.lead_bot {
            if !bots.iter().any(|bot| &bot.id == lead) {
                return Err(WorkspaceError::UnknownBot(lead.clone()));
            }
        }
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        let project = Project {
            id: format!("prj-{sequence}"),
            company_id: company_id.to_string(),
            name: name.clone(),
            summary: if request.summary.trim().is_empty() {
                format!("Workstream for {name}")
            } else {
                request.summary.trim().to_string()
            },
            status: ProjectStatus::Planned,
            lead_bot: request.lead_bot,
            milestones: vec![Milestone {
                id: format!("ms-{sequence}-1"),
                title: "Kickoff".into(),
                done: false,
            }],
            created_at: Utc::now(),
        };
        state
            .projects
            .entry(company_id.to_string())
            .or_default()
            .push(project.clone());
        let room_members = std::iter::once(HUMAN.to_string())
            .chain(bots.iter().map(|bot| bot.id.clone()))
            .collect();
        let mut room = GroupRoom::new(format!("project-{}", slug_for(&name)), room_members);
        room.mode = RoomMode::RoundRobin;
        room.description = Some(format!("Delivery room for {name}"));
        room.category = Some("project".into());
        state
            .rooms
            .entry(company_id.to_string())
            .or_default()
            .push(CompanyRoom {
                company_id: company_id.to_string(),
                room,
                messages: Vec::new(),
            });
        drop(state);
        self.push_audit(
            company_id,
            SYSTEM,
            "project.created",
            &project.id,
            Some(project.name.clone()),
        );
        Ok(project)
    }

    pub fn board(
        &self,
        company_id: &str,
        project: Option<&str>,
    ) -> Result<KanbanBoard, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let mut board = board.clone();
        if let Some(project_id) = project {
            board
                .cards
                .retain(|card| card.project_id.as_deref() == Some(project_id));
        }
        Ok(board)
    }

    pub fn board_metrics(
        &self,
        company_id: &str,
        project: Option<&str>,
    ) -> Result<BoardMetrics, WorkspaceError> {
        Ok(self.board(company_id, project)?.metrics())
    }

    pub async fn create_card(
        &self,
        company_id: &str,
        request: NewCard,
    ) -> Result<KanbanCard, WorkspaceError> {
        let title = request.title.trim().to_string();
        if title.is_empty() {
            return Err(WorkspaceError::Invalid("card title is empty".into()));
        }
        let status = if request.status.trim().is_empty() {
            CardStatus::Backlog
        } else {
            CardStatus::parse(&request.status)
        };
        let priority = if request.priority.trim().is_empty() {
            CardPriority::Medium
        } else {
            CardPriority::parse(&request.priority)
        };
        let project_name = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let bots = state
                .bots
                .get(company_id)
                .cloned()
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            if let Some(assignee) = &request.assignee {
                if !bots.iter().any(|bot| &bot.id == assignee) {
                    return Err(WorkspaceError::UnknownBot(assignee.clone()));
                }
            }
            if let Some(project_id) = &request.project_id {
                let owned = state
                    .projects
                    .get(company_id)
                    .map(|projects| projects.iter().any(|project| &project.id == project_id))
                    .unwrap_or(false);
                if !owned {
                    return Err(WorkspaceError::ForeignResource {
                        resource: "project",
                        id: project_id.clone(),
                        company: company_id.to_string(),
                    });
                }
            }
            if let Some(limits) = state.wip.get(company_id) {
                if let Some(limit) = limits.get(status.as_str()) {
                    if status != CardStatus::Done {
                        let current = state
                            .boards
                            .get(company_id)
                            .map(|board| {
                                board
                                    .cards
                                    .iter()
                                    .filter(|card| card.status == status)
                                    .count()
                            })
                            .unwrap_or(0);
                        if current >= *limit {
                            return Err(WorkspaceError::WipLimit {
                                column: status.as_str().to_string(),
                                limit: *limit,
                            });
                        }
                    }
                }
            }
            state
                .projects
                .get(company_id)
                .and_then(|projects| {
                    projects
                        .iter()
                        .find(|project| Some(&project.id) == request.project_id.as_ref())
                })
                .map(|project| project.name.clone())
        };

        if let Some(service) = self.kanban_service() {
            let card = service
                .create_card_scoped(
                    &phoenix_kanban::storage::surrealdb::company_board(company_id),
                    &title,
                    CardDraft {
                        description: request.description.clone(),
                        // `status` is still used by the no-store fallback below.
                        status: Some(status.clone()),
                        assignee: request.assignee.clone(),
                        priority: Some(priority),
                        ..CardDraft::default()
                    },
                    CardScope {
                        project_id: request.project_id.clone(),
                        project_name,
                        company_id: Some(company_id.to_string()),
                    },
                    SYSTEM,
                )
                .await
                .map_err(Self::kanban_error)?;
            self.refresh_board_projection(company_id).await;
            self.push_audit(
                company_id,
                SYSTEM,
                "card.created",
                &card.id,
                Some(card.status.as_str().to_string()),
            );
            return Ok(card);
        }

        // No store is configured (unit tests / standalone workspace): the
        // projection itself is the only store available.
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        let mut card = KanbanCard::new(format!("card-{sequence}"), title, status);
        card.company_id = Some(company_id.to_string());
        card.project_id = request.project_id;
        card.assignee = request.assignee;
        card.description = request.description;
        card.priority = priority;
        state
            .boards
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?
            .cards
            .push(card.clone());
        drop(state);
        self.recalculate_workload(company_id);
        Ok(card)
    }

    pub async fn move_card(
        &self,
        company_id: &str,
        card_id: &str,
        status: CardStatus,
    ) -> Result<KanbanCard, WorkspaceError> {
        {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let board = state
                .boards
                .get(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            let card = board
                .cards
                .iter()
                .find(|card| card.id == card_id)
                .ok_or_else(|| WorkspaceError::UnknownCard(card_id.to_string()))?;
            let blockers: Vec<String> =
                card.dependencies
                    .iter()
                    .filter(|dependency| {
                        board.cards.iter().any(|other| {
                            &other.id == *dependency && other.status != CardStatus::Done
                        })
                    })
                    .cloned()
                    .collect();
            if !blockers.is_empty() {
                return Err(WorkspaceError::Blocked {
                    card: card_id.to_string(),
                    blockers,
                });
            }
            if status != CardStatus::Done {
                if let Some(limits) = state.wip.get(company_id) {
                    if let Some(limit) = limits.get(status.as_str()) {
                        let current = board
                            .cards
                            .iter()
                            .filter(|other| other.status == status && other.id != card_id)
                            .count();
                        if current >= *limit {
                            return Err(WorkspaceError::WipLimit {
                                column: status.as_str().to_string(),
                                limit: *limit,
                            });
                        }
                    }
                }
            }
        }
        if let Some(service) = self.kanban_service() {
            let moved = service
                .move_card(
                    &phoenix_kanban::storage::surrealdb::company_board(company_id),
                    card_id,
                    status.clone(),
                    Some("moved from the workspace board".into()),
                    SYSTEM,
                )
                .await
                .map_err(Self::kanban_error)?;
            self.refresh_board_projection(company_id).await;
            self.push_audit(
                company_id,
                SYSTEM,
                "card.moved",
                &moved.id,
                Some(status.as_str().to_string()),
            );
            self.emit(
                company_id,
                Event::CardMoved {
                    card: moved.id.clone(),
                    status: status.as_str().to_string(),
                    actor: SYSTEM.to_string(),
                },
                EventContext {
                    card: Some(moved.id.clone()),
                    actor: Some(SYSTEM.to_string()),
                    ..EventContext::default()
                },
            );
            return Ok(moved);
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let card = board
            .cards
            .iter_mut()
            .find(|card| card.id == card_id)
            .ok_or_else(|| WorkspaceError::UnknownCard(card_id.to_string()))?;
        card.move_to(
            status.clone(),
            Some("moved from the workspace board".into()),
        );
        let moved = card.clone();
        drop(state);
        self.recalculate_workload(company_id);
        self.push_audit(
            company_id,
            SYSTEM,
            "card.moved",
            &moved.id,
            Some(status.as_str().to_string()),
        );
        self.emit(
            company_id,
            Event::CardMoved {
                card: moved.id.clone(),
                status: status.as_str().to_string(),
                actor: SYSTEM.to_string(),
            },
            EventContext {
                card: Some(moved.id.clone()),
                actor: Some(SYSTEM.to_string()),
                ..EventContext::default()
            },
        );
        Ok(moved)
    }

    pub async fn assign_card(
        &self,
        company_id: &str,
        card_id: &str,
        bot_id: &str,
    ) -> Result<KanbanCard, WorkspaceError> {
        {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let owns_bot = state
                .bots
                .get(company_id)
                .map(|bots| bots.iter().any(|bot| bot.id == bot_id))
                .unwrap_or(false);
            if !owns_bot {
                return Err(WorkspaceError::UnknownBot(bot_id.to_string()));
            }
        }
        if let Some(service) = self.kanban_service() {
            let assigned = service
                .update_card(
                    &phoenix_kanban::storage::surrealdb::company_board(company_id),
                    card_id,
                    CardPatch {
                        assignee: Some(Some(bot_id.to_string())),
                        ..CardPatch::default()
                    },
                    SYSTEM,
                )
                .await
                .map_err(Self::kanban_error)?;
            self.refresh_board_projection(company_id).await;
            self.push_audit(
                company_id,
                SYSTEM,
                "card.assigned",
                card_id,
                Some(bot_id.to_string()),
            );
            return Ok(assigned);
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let card = board
            .cards
            .iter_mut()
            .find(|card| card.id == card_id)
            .ok_or_else(|| WorkspaceError::UnknownCard(card_id.to_string()))?;
        card.assignee = Some(bot_id.to_string());
        card.updated_at = Utc::now();
        let assigned = card.clone();
        drop(state);
        self.recalculate_workload(company_id);
        Ok(assigned)
    }

    pub fn rooms(&self, company_id: &str) -> Result<Vec<CompanyRoom>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .rooms
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn room(&self, company_id: &str, name: &str) -> Result<CompanyRoom, WorkspaceError> {
        self.rooms(company_id)?
            .into_iter()
            .find(|entry| entry.room.name == name)
            .ok_or_else(|| WorkspaceError::UnknownRoom(name.to_string()))
    }

    pub fn direct_room(
        &self,
        company_id: &str,
        bot_id: &str,
    ) -> Result<CompanyRoom, WorkspaceError> {
        let bot = self
            .bots(company_id)?
            .into_iter()
            .find(|bot| bot.id == bot_id)
            .ok_or_else(|| WorkspaceError::UnknownBot(bot_id.to_string()))?;
        let room_name = format!("direct-{}", slugify(&bot.id));
        {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(room) = state
                .rooms
                .get(company_id)
                .and_then(|rooms| rooms.iter().find(|entry| entry.room.name == room_name))
            {
                return Ok(room.clone());
            }
        }

        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let rooms = state
            .rooms
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        if let Some(room) = rooms.iter().find(|entry| entry.room.name == room_name) {
            return Ok(room.clone());
        }
        let mut room = GroupRoom::new(room_name.clone(), vec![HUMAN.to_string(), bot.id.clone()]);
        room.category = Some("direct".into());
        room.description = Some(format!("Private conversation with {}", bot.name));
        let entry = CompanyRoom {
            company_id: company_id.to_string(),
            room,
            messages: Vec::new(),
        };
        rooms.push(entry.clone());
        drop(state);
        self.push_audit(
            company_id,
            HUMAN,
            "direct_room.opened",
            &room_name,
            Some(bot.id),
        );
        Ok(entry)
    }

    pub fn post_message(
        &self,
        company_id: &str,
        room_name: &str,
        sender: &str,
        content: &str,
    ) -> Result<ChatMessage, WorkspaceError> {
        let text = content.trim();
        if text.is_empty() {
            return Err(WorkspaceError::Invalid("message is empty".into()));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let owns_sender = sender == HUMAN
            || sender == SYSTEM
            || state
                .bots
                .get(company_id)
                .map(|bots| bots.iter().any(|bot| bot.id == sender))
                .unwrap_or(false);
        if !owns_sender {
            return Err(WorkspaceError::UnknownBot(sender.to_string()));
        }
        let room = state
            .rooms
            .get(company_id)
            .and_then(|rooms| rooms.iter().find(|entry| entry.room.name == room_name))
            .ok_or_else(|| WorkspaceError::UnknownRoom(room_name.to_string()))?;
        if sender != SYSTEM && !room.room.members.iter().any(|member| member == sender) {
            return Err(WorkspaceError::Denied {
                member: sender.to_string(),
                capability: "post messages to this room",
                company: company_id.to_string(),
            });
        }
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        let rooms = state
            .rooms
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let entry = rooms
            .iter_mut()
            .find(|entry| entry.room.name == room_name)
            .ok_or_else(|| WorkspaceError::UnknownRoom(room_name.to_string()))?;
        let message =
            ChatMessage::new(format!("msg-{sequence}"), sender, text, "text").in_room(room_name);
        entry.messages.push(message.clone());
        entry.room.updated_at = Utc::now();
        drop(state);
        self.push_audit(company_id, sender, "message.posted", room_name, None);
        self.emit(
            company_id,
            Event::MessagePosted {
                room: room_name.to_string(),
                author: sender.to_string(),
            },
            EventContext {
                room: Some(room_name.to_string()),
                actor: Some(sender.to_string()),
                ..EventContext::default()
            },
        );
        Ok(message)
    }

    pub fn start_group_session(
        &self,
        company_id: &str,
        room_name: &str,
        agenda: &str,
        participants: Vec<String>,
    ) -> Result<GroupSession, WorkspaceError> {
        let agenda = agenda.trim().to_string();
        if agenda.is_empty() {
            return Err(WorkspaceError::Invalid("agenda is empty".into()));
        }
        if participants.is_empty() {
            return Err(WorkspaceError::Invalid("no participants".into()));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let bots = state
            .bots
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let room_exists = state
            .rooms
            .get(company_id)
            .map(|rooms| rooms.iter().any(|entry| entry.room.name == room_name))
            .unwrap_or(false);
        if !room_exists {
            return Err(WorkspaceError::UnknownRoom(room_name.to_string()));
        }
        let mut turns = Vec::new();
        for (index, participant) in participants.iter().enumerate() {
            if participant != HUMAN && !bots.iter().any(|bot| &bot.id == participant) {
                return Err(WorkspaceError::UnknownBot(participant.clone()));
            }
            let title = bots
                .iter()
                .find(|bot| &bot.id == participant)
                .map(|bot| bot.title.clone())
                .unwrap_or_else(|| "Operator".into());
            turns.push(GroupTurn {
                index,
                speaker: participant.clone(),
                prompt: format!(
                    "Agenda: {agenda}. You speak as {title}. Give your position, the evidence you rely on, and one risk you see."
                ),
                response: None,
            });
        }
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        let session = GroupSession {
            id: format!("gs-{sequence}"),
            company_id: company_id.to_string(),
            room: room_name.to_string(),
            agenda,
            turns,
            status: "open".into(),
            decision: None,
        };
        state.sessions.insert(session.id.clone(), session.clone());
        Ok(session)
    }

    pub fn record_turn(
        &self,
        session_id: &str,
        response: &str,
    ) -> Result<GroupSession, WorkspaceError> {
        let text = response.trim();
        if text.is_empty() {
            return Err(WorkspaceError::Invalid("response is empty".into()));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let session = state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| WorkspaceError::Invalid(format!("session {session_id} is unknown")))?;
        if session.status == "concluded" {
            return Err(WorkspaceError::Invalid(
                "this session is already concluded".into(),
            ));
        }
        let (company_id, room, speaker) = {
            let turn = session
                .turns
                .iter_mut()
                .find(|turn| turn.response.is_none())
                .ok_or_else(|| WorkspaceError::Invalid("every turn is already recorded".into()))?;
            turn.response = Some(text.to_string());
            (
                session.company_id.clone(),
                session.room.clone(),
                turn.speaker.clone(),
            )
        };
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        if let Some(rooms) = state.rooms.get_mut(&company_id) {
            if let Some(entry) = rooms.iter_mut().find(|entry| entry.room.name == room) {
                entry.messages.push(
                    ChatMessage::new(format!("msg-{sequence}"), speaker, text, "session_turn")
                        .in_room(room),
                );
            }
        }
        state
            .sessions
            .get(session_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::Invalid(format!("session {session_id} is unknown")))
    }

    pub fn conclude_session(
        &self,
        session_id: &str,
        decision: &str,
    ) -> Result<GroupSession, WorkspaceError> {
        let text = decision.trim();
        if text.is_empty() {
            return Err(WorkspaceError::Invalid("decision is empty".into()));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let session = state
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| WorkspaceError::Invalid(format!("session {session_id} is unknown")))?;
        if session.turns.iter().any(|turn| turn.response.is_none()) {
            return Err(WorkspaceError::Invalid(
                "every turn must be recorded before the session concludes".into(),
            ));
        }
        session.status = "concluded".into();
        session.decision = Some(text.to_string());
        let (company_id, room) = (session.company_id.clone(), session.room.clone());
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        if let Some(rooms) = state.rooms.get_mut(&company_id) {
            if let Some(entry) = rooms.iter_mut().find(|entry| entry.room.name == room) {
                entry.messages.push(
                    ChatMessage::new(
                        format!("msg-{sequence}"),
                        "system",
                        format!("Decision: {text}"),
                        "session_decision",
                    )
                    .in_room(room.clone()),
                );
            }
        }
        let concluded =
            state.sessions.get(session_id).cloned().ok_or_else(|| {
                WorkspaceError::Invalid(format!("session {session_id} is unknown"))
            })?;
        drop(state);
        self.push_audit(
            &company_id,
            SYSTEM,
            "session.concluded",
            session_id,
            Some(text.to_string()),
        );
        self.emit(
            &company_id,
            Event::SessionConcluded {
                room: room.clone(),
                decision: text.to_string(),
                actor: SYSTEM.to_string(),
            },
            EventContext {
                room: Some(room),
                decision: Some(text.to_string()),
                actor: Some(SYSTEM.to_string()),
                ..EventContext::default()
            },
        );
        Ok(concluded)
    }

    pub async fn ensure_profiles(&self, company_id: &str) -> Result<(), WorkspaceError> {
        let service = {
            let profiles = self
                .profiles
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            profiles.clone()
        };
        let Some(service) = service else {
            return Ok(());
        };
        let bots = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.bots.get(company_id).cloned().unwrap_or_default()
        };
        if bots.is_empty() {
            return Ok(());
        }
        let mut linked: Vec<(usize, String)> = Vec::new();
        for (index, bot) in bots.iter().enumerate() {
            if bot.profile_id.is_some() {
                continue;
            }
            let Ok(name) = phoenix_core::normalize_bot_name(&bot.name) else {
                continue;
            };
            if let Ok(Some(profile)) = service.get_bot(&name).await {
                linked.push((index, profile.id));
                continue;
            }
            let request = phoenix_bot::ForgeRequest {
                name: name.clone(),
                display_name: Some(bot.name.clone()),
                role: Some(bot.title.clone()),
                soul: Some(format!(
                    "You are {}, the {} of {}. You work on {}'s behalf.",
                    bot.name, bot.title, bot.department_name, bot.company_id
                )),
                template: None,
                department: Some(bot.department_name.clone()),
                model: None,
                capabilities: bot.capabilities.clone(),
                toolsets: Vec::new(),
                skills: Vec::new(),
                budget: None,
                max_concurrency: Some(1),
                metadata: Some(serde_json::json!({
                    "company_id": bot.company_id,
                    "employment_id": bot.id,
                    "role_id": bot.role_id,
                    "department_id": bot.department_id,
                })),
            };
            let Ok(result) = service.forge(request, "company-workspace").await else {
                continue;
            };
            if !result.ok {
                continue;
            }
            let Some(data) = result.data.as_ref() else {
                continue;
            };
            let Some(id) = data.get("id").and_then(|value| value.as_str()) else {
                continue;
            };
            linked.push((index, id.to_string()));
        }
        if linked.is_empty() {
            return Ok(());
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(bots) = state.bots.get_mut(company_id) {
                for (index, id) in linked {
                    if let Some(bot) = bots.get_mut(index) {
                        bot.profile_id = Some(id);
                    }
                }
            }
        }
        Ok(())
    }

    fn recalculate_workload(&self, company_id: &str) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        recalculate_workload_in_state(&mut state, company_id);
    }
}

fn recalculate_workload_in_state(state: &mut WorkspaceState, company_id: &str) {
    let counts: BTreeMap<String, usize> = state
        .boards
        .get(company_id)
        .map(|board| {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for card in &board.cards {
                if card.status == CardStatus::Done {
                    continue;
                }
                if let Some(assignee) = &card.assignee {
                    *counts.entry(assignee.clone()).or_default() += 1;
                }
            }
            counts
        })
        .unwrap_or_default();
    if let Some(bots) = state.bots.get_mut(company_id) {
        for bot in bots.iter_mut() {
            let active = counts.get(&bot.id).copied().unwrap_or(0);
            bot.active_cards = active;
            bot.workload_percent = ((active * 100) / BOT_CAPACITY).min(100) as u8;
            if bot.status != BotStatus::Offline {
                bot.status = if active == 0 {
                    BotStatus::Available
                } else {
                    BotStatus::Working
                };
            }
        }
    }
}

fn parse_mode(value: &str) -> RoomMode {
    match value {
        "moderated" => RoomMode::Moderated,
        "quorum" => RoomMode::Quorum,
        "parallel" => RoomMode::Parallel,
        "round_robin" => RoomMode::RoundRobin,
        _ => RoomMode::Mention,
    }
}

pub fn slugify(name: &str) -> String {
    let slug = phoenix_utils::text::collapse_slug(name);
    if slug.is_empty() {
        "company".to_string()
    } else {
        slug.chars().take(40).collect()
    }
}

fn slug_for(name: &str) -> String {
    slugify(name)
}

fn bot_name(blueprint_key: &str, index: usize) -> String {
    let roster: &[&str] = match blueprint_key {
        "research_lab" => &[
            "Iris", "Noah", "Mira", "Kenji", "Ada", "Ptolemy", "Hedy", "Ruth",
        ],
        "design_studio" => &[
            "Juno", "Milo", "Sana", "Theo", "Nova", "Ezra", "Luna", "Cato",
        ],
        "growth_team" => &["Remy", "Quinn", "Ola", "Dax", "Vera", "Finn", "Zoe", "Bo"],
        _ => &[
            "Arden", "Bram", "Cyrus", "Delia", "Emil", "Faye", "Galen", "Hollis",
        ],
    };
    let base = roster[index % roster.len()];
    let generation = index / roster.len();
    if generation == 0 {
        base.to_string()
    } else {
        format!("{base} {}", generation + 1)
    }
}

#[derive(Debug, Default)]
pub struct InMemoryCompanyRepository {
    companies: Mutex<Vec<CompanySpec>>,
    employees: Mutex<Vec<Employment>>,
    directives: Mutex<Vec<ApexDirective>>,
    releases: Mutex<Vec<ReleaseTracker>>,
}

impl InMemoryCompanyRepository {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl CompanyPluginRepository for InMemoryCompanyRepository {
    async fn list_companies(&self) -> phoenix_core::Result<Vec<CompanySpec>> {
        Ok(self
            .companies
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone())
    }

    async fn get_company(&self, id_or_slug: &str) -> phoenix_core::Result<Option<CompanySpec>> {
        Ok(self
            .companies
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .find(|company| company.company_id == id_or_slug || company.slug == id_or_slug)
            .cloned())
    }

    async fn save_company(&self, company: &CompanySpec) -> phoenix_core::Result<()> {
        let mut companies = self
            .companies
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match companies
            .iter_mut()
            .find(|existing| existing.company_id == company.company_id)
        {
            Some(existing) => *existing = company.clone(),
            None => companies.push(company.clone()),
        }
        Ok(())
    }

    async fn delete_company(&self, id_or_slug: &str) -> phoenix_core::Result<bool> {
        let mut companies = self
            .companies
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let before = companies.len();
        companies.retain(|company| company.company_id != id_or_slug && company.slug != id_or_slug);
        Ok(companies.len() != before)
    }

    async fn list_employees(&self, company_id: &str) -> phoenix_core::Result<Vec<Employment>> {
        let companies = self
            .companies
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(company) = companies
            .iter()
            .find(|company| company.company_id == company_id || company.slug == company_id)
        else {
            return Ok(Vec::new());
        };
        let departments: std::collections::BTreeSet<String> = company
            .departments
            .iter()
            .map(|department| department.id.clone())
            .collect();
        Ok(self
            .employees
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|employment| departments.contains(&employment.department_id))
            .cloned()
            .collect())
    }

    async fn hire_employee(&self, employment: &Employment) -> phoenix_core::Result<()> {
        self.employees
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(employment.clone());
        Ok(())
    }

    async fn list_directives(&self, company_id: &str) -> phoenix_core::Result<Vec<ApexDirective>> {
        Ok(self
            .directives
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|directive| directive.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_directive(&self, directive: &ApexDirective) -> phoenix_core::Result<()> {
        self.directives
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(directive.clone());
        Ok(())
    }

    async fn list_releases(&self, company_id: &str) -> phoenix_core::Result<Vec<ReleaseTracker>> {
        Ok(self
            .releases
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|release| release.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_release(&self, release: &ReleaseTracker) -> phoenix_core::Result<()> {
        self.releases
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(release.clone());
        Ok(())
    }
}

pub struct WorkspacePlugin {
    manifest: PluginManifest,
    workspace: Arc<CompanyWorkspace>,
}

impl WorkspacePlugin {
    pub const ID: &'static str = "phoenix.company.workspace";

    pub fn new() -> Self {
        let repository = Arc::new(InMemoryCompanyRepository::new());
        let workspace = Arc::new(CompanyWorkspace::new(repository));
        Self::with_workspace(workspace)
    }

    pub fn with_store(
        store: phoenix_storage_surrealdb::Store,
        bots: Option<Arc<phoenix_bot::BotService>>,
    ) -> Self {
        let repository = Arc::new(InMemoryCompanyRepository::new());
        let workspace = Arc::new(CompanyWorkspace::new(repository));
        let owner = phoenix_storage_surrealdb::configured_owner();
        let project_repo = phoenix_storage_surrealdb::ProjectRepository::scoped_to(&store, &owner);
        workspace.with_projects(project_repo);
        let kanban_repo = Arc::new(phoenix_kanban::SurrealKanbanStore::new(store.clone()));
        workspace.with_kanban(kanban_repo);
        let repos = store.repositories();
        let group_repo = repos.group_graph.clone();
        let message_repo = repos.agent_messages.scoped_to(&owner);
        workspace.with_groups(group_repo, message_repo);
        workspace.attach_store(Arc::new(persistence::KvSnapshotStore::new(store)));
        if let Some(bots) = bots {
            workspace.with_profiles(bots);
        }
        Self::with_workspace(workspace)
    }

    pub fn with_workspace(workspace: Arc<CompanyWorkspace>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("work", "company_workspace"));
        manifest.capabilities.extend([
            "company.multi_tenant".to_string(),
            "company.bots".to_string(),
            "company.projects".to_string(),
            "company.board".to_string(),
            "company.rooms".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "routes.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            workspace,
        }
    }

    pub fn workspace(&self) -> Arc<CompanyWorkspace> {
        self.workspace.clone()
    }
}

impl Default for WorkspacePlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for WorkspacePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // When the canonical Kanban plugin is part of the composition, share
        // its exact service instance so workspace and Kanban APIs write to one
        // store. Standalone hosts keep the store-backed service installed by
        // `with_store` (PA-01).
        if let Ok(service) = context.service::<KanbanService>(phoenix_kanban::KanbanPlugin::SERVICE)
        {
            self.workspace.with_kanban_service(service);
        }
        context
            .register_service(WORKSPACE_SERVICE, self.workspace.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(WorkspaceTool::new(self.workspace.clone())))
            .map_err(|error| error.to_string())?;
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::api::create_router(self.workspace.clone()),
            )
            .map_err(|error| error.to_string())?;
        if self.workspace.has_store() {
            // A store that cannot be read must fail activation. Starting with an
            // empty in-memory board after a failed restore makes later writes
            // look healthy while the durable state is silently divergent.
            let loaded = self.workspace.restore().await.map_err(|error| {
                tracing::error!(plugin = Self::ID, %error, "workspace restore failed");
                format!("workspace restore failed: {error}")
            })?;
            tracing::info!(plugin = Self::ID, loaded, "workspace restored");
        }
        Ok(())
    }
}

pub struct WorkspaceTool {
    workspace: Arc<CompanyWorkspace>,
}

impl WorkspaceTool {
    pub fn new(workspace: Arc<CompanyWorkspace>) -> Self {
        Self { workspace }
    }

    fn spec() -> phoenix_core::ToolSpec {
        phoenix_core::ToolSpec::new(
            WORKSPACE_TOOL,
            "Operate the multi-company workspace: list, create, edit, or delete companies; inspect the roster, projects, board and rooms; create, move, assign, or hand off cards; find the best-matched bot for required capabilities; post messages and run a group session. Every call is scoped to one company.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "list_bots", "list_projects", "create_project",
                            "get_board", "create_card", "move_card", "assign_card", "handoff", "best_match", "cards_for_bot", "board_metrics",
                            "list_rooms", "read_room", "post_message",
                            "start_group_session", "record_turn", "conclude_session"
                        ]
                    },
                    "company": {"type": "string"},
                    "project": {"type": "string"},
                    "card": {"type": "string"},
                    "room": {"type": "string"},
                    "session": {"type": "string"},
                    "bot": {"type": "string"},
                    "name": {"type": "string"},
                    "title": {"type": "string"},
                    "summary": {"type": "string"},
                    "description": {"type": "string"},
                    "autonomy_tier": {"type": "string"},
                    "blueprint": {"type": "string"},
                    "status": {"type": "string"},
                    "priority": {"type": "string"},
                    "assignee": {"type": "string"},
                    "content": {"type": "string"},
                    "agenda": {"type": "string"},
                    "decision": {"type": "string"},
                    "participants": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["action"],
                "additionalProperties": false
            }),
            phoenix_core::RiskLevel::Mutating,
        )
        .with_timeout_ms(20_000)
        .with_max_output_bytes(256 * 1024)
        .with_categories(&["company", "work"])
        .with_source(phoenix_core::ToolSource::Plugin {
            plugin: WorkspacePlugin::ID.to_string(),
        })
    }
}

#[async_trait]
impl PhoenixTool for WorkspaceTool {
    fn plugin_id(&self) -> &str {
        WorkspacePlugin::ID
    }

    fn spec(&self) -> phoenix_core::ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        self.run(arguments).await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        _context: &PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        self.run(arguments).await
    }
}

impl WorkspaceTool {
    async fn run(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        use phoenix_core::ToolOutput;
        let action = arguments
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("list_companies");
        let company = arguments.get("company").and_then(Value::as_str);
        let result = match action {
            "list_companies" => match self.workspace.list_companies().await {
                Ok(companies) => Ok(json!({"companies": companies})),
                Err(error) => Err(error),
            },
            "create_company" => {
                let Some(name) = arguments.get("name").and_then(Value::as_str) else {
                    return ToolOutput::error("name is required");
                };
                let request = ProvisionRequest {
                    name: name.to_string(),
                    blueprint: arguments
                        .get("blueprint")
                        .and_then(Value::as_str)
                        .unwrap_or("software_agency")
                        .to_string(),
                    tagline: None,
                    autonomy_tier: None,
                };
                match self.workspace.provision(request).await {
                    Ok(company) => Ok(json!({"company": company})),
                    Err(error) => Err(error),
                }
            }
            "update_company" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                let patch = CompanyPatch {
                    name: arguments
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    description: arguments
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    autonomy_tier: arguments
                        .get("autonomy_tier")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                };
                match self.workspace.update_company(company, patch).await {
                    Ok(updated) => Ok(json!({"company": updated})),
                    Err(error) => Err(error),
                }
            }
            "delete_company" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                match self.workspace.delete_company(company).await {
                    Ok(()) => Ok(json!({"deleted": true, "company": company})),
                    Err(error) => Err(error),
                }
            }
            "get_workspace" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                match self.workspace.workspace(company, None).await {
                    Ok(view) => Ok(json!(view)),
                    Err(error) => Err(error),
                }
            }
            "list_bots" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                match self.workspace.resolve(company).await {
                    Ok(company) => match self.workspace.bots(&company.company_id) {
                        Ok(bots) => Ok(json!({"bots": bots})),
                        Err(error) => Err(error),
                    },
                    Err(error) => Err(error),
                }
            }
            "list_projects" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                match self.workspace.resolve(company).await {
                    Ok(company) => {
                        if let Err(error) = self
                            .workspace
                            .sync_projects_with_store(&company.company_id)
                            .await
                        {
                            return ToolOutput::error(error.to_string());
                        }
                        match self.workspace.projects(&company.company_id) {
                            Ok(projects) => Ok(json!({"projects": projects})),
                            Err(error) => Err(error),
                        }
                    }
                    Err(error) => Err(error),
                }
            }
            "create_project" => {
                let (Some(company), Some(name)) =
                    (company, arguments.get("name").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and name are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self.workspace.create_project(
                    &resolved.company_id,
                    NewProject {
                        name: name.to_string(),
                        summary: arguments
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        lead_bot: None,
                    },
                ) {
                    Ok(project) => {
                        if let Err(error) = self
                            .workspace
                            .sync_project_row(&resolved.company_id, &project)
                            .await
                        {
                            return ToolOutput::error(error.to_string());
                        }
                        Ok(json!({"project": project}))
                    }
                    Err(error) => Err(error),
                }
            }
            "get_board" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                if let Err(error) = self
                    .workspace
                    .sync_board_with_store(&resolved.company_id)
                    .await
                {
                    return ToolOutput::error(error.to_string());
                }
                let project = arguments.get("project").and_then(Value::as_str);
                match self.workspace.board(&resolved.company_id, project) {
                    Ok(board) => Ok(json!({"board": board, "metrics": board.metrics()})),
                    Err(error) => Err(error),
                }
            }
            "create_card" => {
                let (Some(company), Some(title)) =
                    (company, arguments.get("title").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and title are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self
                    .workspace
                    .create_card(
                        &resolved.company_id,
                        NewCard {
                            title: title.to_string(),
                            description: arguments
                                .get("summary")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            project_id: arguments
                                .get("project")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            assignee: arguments
                                .get("assignee")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            status: arguments
                                .get("status")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            priority: arguments
                                .get("priority")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                        },
                    )
                    .await
                {
                    Ok(card) => Ok(json!({"card": card})),
                    Err(error) => Err(error),
                }
            }
            "assign_card" => {
                let (Some(company), Some(card)) =
                    (company, arguments.get("card").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and card are required");
                };
                let Some(bot) = arguments.get("bot").and_then(Value::as_str) else {
                    return ToolOutput::error("bot is required for assign_card");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self
                    .workspace
                    .assign_card(&resolved.company_id, card, bot)
                    .await
                {
                    Ok(card) => Ok(json!({"card": card})),
                    Err(error) => Err(error),
                }
            }
            "handoff" => {
                let (Some(company), Some(card)) =
                    (company, arguments.get("card").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and card are required");
                };
                let Some(bot) = arguments.get("bot").and_then(Value::as_str) else {
                    return ToolOutput::error("bot is required for handoff");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self
                    .workspace
                    .handoff(&resolved.company_id, "agent", card, bot)
                    .await
                {
                    Ok(card) => Ok(json!({"card": card})),
                    Err(error) => Err(error),
                }
            }
            "best_match" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                let required: Vec<String> = match arguments.get("participants") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self.workspace.best_match(&resolved.company_id, &required) {
                    Ok(bot) => Ok(json!({"bot": bot})),
                    Err(error) => Err(error),
                }
            }
            "cards_for_bot" => {
                let (Some(company), Some(bot)) =
                    (company, arguments.get("bot").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and bot are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                if let Err(error) = self
                    .workspace
                    .sync_board_with_store(&resolved.company_id)
                    .await
                {
                    return ToolOutput::error(error.to_string());
                }
                match self.workspace.cards_for_bot(&resolved.company_id, bot) {
                    Ok(cards) => Ok(json!({"cards": cards})),
                    Err(error) => Err(error),
                }
            }
            "move_card" => {
                let (Some(company), Some(card)) =
                    (company, arguments.get("card").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and card are required");
                };
                let status = arguments
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("in_progress");
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                match self
                    .workspace
                    .move_card(&resolved.company_id, card, CardStatus::parse(status))
                    .await
                {
                    Ok(card) => Ok(json!({"card": card})),
                    Err(error) => Err(error),
                }
            }
            "board_metrics" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                if let Err(error) = self
                    .workspace
                    .sync_board_with_store(&resolved.company_id)
                    .await
                {
                    return ToolOutput::error(error.to_string());
                }
                let project = arguments.get("project").and_then(Value::as_str);
                match self.workspace.board_metrics(&resolved.company_id, project) {
                    Ok(metrics) => Ok(json!({"metrics": metrics})),
                    Err(error) => Err(error),
                }
            }
            "list_rooms" => {
                let Some(company) = company else {
                    return ToolOutput::error("company is required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                if let Err(error) = self
                    .workspace
                    .sync_rooms_with_store(&resolved.company_id)
                    .await
                {
                    return ToolOutput::error(error.to_string());
                }
                match self.workspace.rooms(&resolved.company_id) {
                    Ok(rooms) => Ok(json!({"rooms": rooms})),
                    Err(error) => Err(error),
                }
            }
            "read_room" => {
                let (Some(company), Some(room)) =
                    (company, arguments.get("room").and_then(Value::as_str))
                else {
                    return ToolOutput::error("company and room are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                if let Err(error) = self
                    .workspace
                    .sync_rooms_with_store(&resolved.company_id)
                    .await
                {
                    return ToolOutput::error(error.to_string());
                }
                match self.workspace.room(&resolved.company_id, room) {
                    Ok(room) => Ok(json!(room)),
                    Err(error) => Err(error),
                }
            }
            "post_message" => {
                let (Some(company), Some(room), Some(content)) = (
                    company,
                    arguments.get("room").and_then(Value::as_str),
                    arguments.get("content").and_then(Value::as_str),
                ) else {
                    return ToolOutput::error("company, room and content are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                let sender = arguments
                    .get("assignee")
                    .and_then(Value::as_str)
                    .unwrap_or(HUMAN);
                match self
                    .workspace
                    .post_message(&resolved.company_id, room, sender, content)
                {
                    Ok(message) => {
                        if let Err(error) = self
                            .workspace
                            .sync_room_message(&resolved.company_id, room, &message)
                            .await
                        {
                            return ToolOutput::error(error.to_string());
                        }
                        Ok(json!({"message": message}))
                    }
                    Err(error) => Err(error),
                }
            }
            "start_group_session" => {
                let (Some(company), Some(room), Some(agenda)) = (
                    company,
                    arguments.get("room").and_then(Value::as_str),
                    arguments.get("agenda").and_then(Value::as_str),
                ) else {
                    return ToolOutput::error("company, room and agenda are required");
                };
                let resolved = match self.workspace.resolve(company).await {
                    Ok(company) => company,
                    Err(error) => return ToolOutput::error(error.to_string()),
                };
                let participants: Vec<String> = arguments
                    .get("participants")
                    .and_then(Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                match self.workspace.start_group_session(
                    &resolved.company_id,
                    room,
                    agenda,
                    participants,
                ) {
                    Ok(session) => Ok(json!({"session": session})),
                    Err(error) => Err(error),
                }
            }
            "record_turn" => {
                let (Some(session), Some(content)) = (
                    arguments.get("session").and_then(Value::as_str),
                    arguments.get("content").and_then(Value::as_str),
                ) else {
                    return ToolOutput::error("session and content are required");
                };
                match self.workspace.record_turn(session, content) {
                    Ok(session) => Ok(json!({"session": session})),
                    Err(error) => Err(error),
                }
            }
            "conclude_session" => {
                let (Some(session), Some(decision)) = (
                    arguments.get("session").and_then(Value::as_str),
                    arguments.get("decision").and_then(Value::as_str),
                ) else {
                    return ToolOutput::error("session and decision are required");
                };
                match self.workspace.conclude_session(session, decision) {
                    Ok(session) => Ok(json!({"session": session})),
                    Err(error) => Err(error),
                }
            }
            other => return ToolOutput::error(format!("unknown action {other}")),
        };
        match result {
            Ok(value) => ToolOutput::ok(format!("{action} completed")).with_structured(value),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub at: DateTime<Utc>,
    pub actor: String,
    pub action: String,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedAction {
    pub rule: String,
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardTotals {
    pub companies: usize,
    pub bots: usize,
    pub projects: usize,
    pub open_cards: usize,
    pub rooms: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyDashboard {
    pub companies: Vec<CompanySummary>,
    pub totals: DashboardTotals,
}

/// A single automation card write. The job is executed on a dedicated async
/// worker so `emit()` can stay synchronous without writing a second card
/// store. The worker uses the canonical `KanbanService` (and therefore the
/// `SurrealKanbanStore`) for the write, then refreshes the board projection
/// from what the service actually holds (PA-01).
struct AutomationCardJob {
    service: Arc<KanbanService>,
    state: Arc<Mutex<WorkspaceState>>,
    company_id: String,
    board_id: String,
    title: String,
    status: String,
}

struct PendingAutomationCard {
    job: AutomationCardJob,
    reply: std::sync::mpsc::SyncSender<Result<KanbanCard, String>>,
}

async fn run_automation_card_job(pending: PendingAutomationCard) {
    let PendingAutomationCard { job, reply } = pending;
    let AutomationCardJob {
        service,
        state,
        company_id,
        board_id,
        title,
        status,
    } = job;

    let result = async {
        let card = service
            .create_card_scoped(
                &board_id,
                &title,
                CardDraft {
                    description: Some("Created by an automation rule.".to_string()),
                    status: Some(CardStatus::parse(&status)),
                    assignee: None,
                    priority: None,
                    ..CardDraft::default()
                },
                CardScope {
                    project_id: None,
                    project_name: None,
                    company_id: Some(company_id.clone()),
                },
                SYSTEM,
            )
            .await
            .map_err(|error| error.to_string())?;
        let cards = service
            .list_cards(&board_id, None, None)
            .await
            .map_err(|error| error.to_string())?;
        {
            let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
            let board = state
                .boards
                .entry(company_id.clone())
                .or_insert_with(|| KanbanBoard::new(board_id.clone(), company_id.clone()));
            board.cards = cards;
            recalculate_workload_in_state(&mut state, &company_id);
        }
        Ok::<KanbanCard, String>(card)
    }
    .await;
    let _ = reply.send(result);
}

struct AutomationWriter {
    jobs: tokio::sync::mpsc::UnboundedSender<PendingAutomationCard>,
}

impl AutomationWriter {
    fn start() -> Result<Self, WorkspaceError> {
        let (jobs, mut receiver) = tokio::sync::mpsc::unbounded_channel::<PendingAutomationCard>();
        std::thread::Builder::new()
            .name("workspace-automation-cards".to_string())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        tracing::error!(%error, "workspace automation card writer could not start");
                        return;
                    }
                };
                runtime.block_on(async move {
                    while let Some(pending) = receiver.recv().await {
                        run_automation_card_job(pending).await;
                    }
                });
            })
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        Ok(Self { jobs })
    }

    /// Submit a card write and wait for it to finish. The worker owns its own
    /// runtime, so blocking here cannot deadlock a caller that is already on
    /// a Tokio runtime.
    fn write_card(&self, job: AutomationCardJob) -> Result<KanbanCard, WorkspaceError> {
        let (reply, response) = std::sync::mpsc::sync_channel(1);
        self.jobs
            .send(PendingAutomationCard { job, reply })
            .map_err(|error| WorkspaceError::Storage(error.to_string()))?;
        response
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| {
                WorkspaceError::Storage(format!("automation card write did not complete: {error}"))
            })?
            .map_err(WorkspaceError::Storage)
    }
}

impl CompanyWorkspace {
    pub(crate) fn push_audit(
        &self,
        company_id: &str,
        actor: &str,
        action: &str,
        subject: &str,
        detail: Option<String>,
    ) {
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let entries = state.audit.entry(company_id.to_string()).or_default();
            entries.push(AuditEntry {
                at: Utc::now(),
                actor: actor.to_string(),
                action: action.to_string(),
                subject: subject.to_string(),
                detail,
            });
            // Bound the RAM ring as well as its snapshot: an unattended
            // workspace records an entry per action and must not grow forever.
            if entries.len() > crate::persistence::MAX_AUDIT_ENTRIES {
                let excess = entries.len() - crate::persistence::MAX_AUDIT_ENTRIES;
                entries.drain(..excess);
            }
        }
        self.autosave(company_id);
    }

    pub(crate) fn emit(
        &self,
        company_id: &str,
        event: Event,
        context: EventContext,
    ) -> Vec<AppliedAction> {
        let actions = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state
                .automation
                .get(company_id)
                .map(|set| set.evaluate(&event, &context))
                .unwrap_or_default()
        };
        let mut applied = Vec::new();
        for action in actions {
            match action {
                Action::PostMessage { room, text } => {
                    if let Ok(message) = self.append_system_message(company_id, &room, &text) {
                        applied.push(AppliedAction {
                            rule: "automation".into(),
                            action: format!("post_message {} {}", room, message.id),
                        });
                    }
                }
                Action::CreateCard { title, status } => {
                    if let Ok(card) = self.create_automation_card(company_id, &title, &status) {
                        applied.push(AppliedAction {
                            rule: "automation".into(),
                            action: format!("create_card {}", card.id),
                        });
                    }
                }
            }
        }
        if !applied.is_empty() {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.automation_runs += applied.len();
            state
                .audit
                .entry(company_id.to_string())
                .or_default()
                .push(AuditEntry {
                    at: Utc::now(),
                    actor: SYSTEM.to_string(),
                    action: "automation.applied".to_string(),
                    subject: company_id.to_string(),
                    detail: Some(format!("{} action(s)", applied.len())),
                });
        }
        applied
    }

    fn append_system_message(
        &self,
        company_id: &str,
        room: &str,
        text: &str,
    ) -> Result<ChatMessage, WorkspaceError> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let sequence = {
            state.sequence += 1;
            state.sequence
        };
        let rooms = state
            .rooms
            .get_mut(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let entry = rooms
            .iter_mut()
            .find(|entry| entry.room.name == room)
            .ok_or_else(|| WorkspaceError::UnknownRoom(room.to_string()))?;
        let message = ChatMessage::new(
            format!("msg-{sequence}"),
            SYSTEM,
            text.to_string(),
            "automation",
        )
        .in_room(room);
        entry.messages.push(message.clone());
        Ok(message)
    }

    /// Create an automation card through the canonical Kanban service when a
    /// store is configured. `emit()` is synchronous, so the write is executed
    /// by a dedicated async writer and awaited here instead of being applied
    /// to a second, in-memory card store (PA-01).
    fn create_automation_card(
        &self,
        company_id: &str,
        title: &str,
        status: &str,
    ) -> Result<KanbanCard, WorkspaceError> {
        let Some(service) = self.kanban_service() else {
            // Standalone workspaces have no persistent card store; the
            // projection is the only store available, as in `create_card`.
            return self.append_automation_card(company_id, title, status);
        };
        self.automation_writer()?.write_card(AutomationCardJob {
            service,
            state: Arc::clone(&self.state),
            company_id: company_id.to_string(),
            board_id: phoenix_kanban::storage::surrealdb::company_board(company_id),
            title: title.to_string(),
            status: status.to_string(),
        })
    }

    /// In-memory fallback used only when no Kanban store is configured.
    fn append_automation_card(
        &self,
        company_id: &str,
        title: &str,
        status: &str,
    ) -> Result<KanbanCard, WorkspaceError> {
        let card = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let sequence = {
                state.sequence += 1;
                state.sequence
            };
            let mut card = KanbanCard::new(
                format!("card-{sequence}"),
                title.to_string(),
                CardStatus::parse(status),
            );
            card.company_id = Some(company_id.to_string());
            card.description = Some("Created by an automation rule.".into());
            state
                .boards
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?
                .cards
                .push(card.clone());
            card
        };
        self.recalculate_workload(company_id);
        Ok(card)
    }

    pub fn policy(&self, company_id: &str) -> Result<CompanyPolicy, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .policies
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn set_policy(
        &self,
        company_id: &str,
        actor: &str,
        policy: CompanyPolicy,
    ) -> Result<CompanyPolicy, WorkspaceError> {
        policy.validate().map_err(WorkspaceError::Invalid)?;
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.boards.contains_key(company_id) {
                return Err(WorkspaceError::UnknownCompany(company_id.to_string()));
            }
            state
                .policies
                .insert(company_id.to_string(), policy.clone());
        }
        self.push_audit(company_id, actor, "policy.updated", company_id, None);
        Ok(policy)
    }

    pub fn members(&self, company_id: &str) -> Result<Vec<Member>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .members
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn add_member(
        &self,
        company_id: &str,
        actor: &str,
        member: Member,
    ) -> Result<Member, WorkspaceError> {
        if member.id.trim().is_empty() || member.name.trim().is_empty() {
            return Err(WorkspaceError::Invalid(
                "member id and name are required".into(),
            ));
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let members = state
                .members
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            if members.iter().any(|existing| existing.id == member.id) {
                return Err(WorkspaceError::Invalid(format!(
                    "member {} already exists",
                    member.id
                )));
            }
            members.push(member.clone());
        }
        self.push_audit(
            company_id,
            actor,
            "member.added",
            &member.id,
            Some(member.role.as_str().to_string()),
        );
        Ok(member)
    }

    pub fn authorize(
        &self,
        company_id: &str,
        member_id: &str,
        capability: Capability,
    ) -> Result<Member, WorkspaceError> {
        let member = self
            .members(company_id)?
            .into_iter()
            .find(|member| member.id == member_id)
            .ok_or_else(|| WorkspaceError::UnknownMember(member_id.to_string()))?;
        if !member.role.allows(capability) {
            return Err(WorkspaceError::Denied {
                member: member.id.clone(),
                capability: capability.as_str(),
                company: company_id.to_string(),
            });
        }
        Ok(member)
    }

    pub fn wip_limits(&self, company_id: &str) -> Result<BTreeMap<String, usize>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .wip
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn set_wip_limit(
        &self,
        company_id: &str,
        actor: &str,
        column: &str,
        limit: usize,
    ) -> Result<BTreeMap<String, usize>, WorkspaceError> {
        if column.trim().is_empty() {
            return Err(WorkspaceError::Invalid("column is required".into()));
        }
        let limits = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.boards.contains_key(company_id) {
                return Err(WorkspaceError::UnknownCompany(company_id.to_string()));
            }
            let limits = state.wip.entry(company_id.to_string()).or_default();
            if limit == 0 {
                limits.remove(column);
            } else {
                limits.insert(column.to_string(), limit);
            }
            limits.clone()
        };
        self.push_audit(
            company_id,
            actor,
            "wip.updated",
            column,
            Some(limit.to_string()),
        );
        Ok(limits)
    }

    pub async fn link_cards(
        &self,
        company_id: &str,
        actor: &str,
        card_id: &str,
        blocker_id: &str,
    ) -> Result<KanbanCard, WorkspaceError> {
        if card_id == blocker_id {
            return Err(WorkspaceError::Invalid("a card cannot block itself".into()));
        }
        if let Some(service) = self.kanban_service() {
            let existing = service
                .get_card(card_id)
                .await
                .map_err(Self::kanban_error)?;
            let mut dependencies = existing.dependencies.clone();
            if !dependencies.iter().any(|entry| entry == blocker_id) {
                dependencies.push(blocker_id.to_string());
            }
            let linked = service
                .set_dependencies(
                    &phoenix_kanban::storage::surrealdb::company_board(company_id),
                    card_id,
                    dependencies,
                    actor,
                )
                .await
                .map_err(Self::kanban_error)?;
            self.refresh_board_projection(company_id).await;
            self.push_audit(
                company_id,
                actor,
                "card.linked",
                card_id,
                Some(blocker_id.to_string()),
            );
            return Ok(linked);
        }
        let linked = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let board = state
                .boards
                .get(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            if !board.cards.iter().any(|card| card.id == blocker_id) {
                return Err(WorkspaceError::UnknownCard(blocker_id.to_string()));
            }
            let board = state
                .boards
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            let card = board
                .cards
                .iter_mut()
                .find(|card| card.id == card_id)
                .ok_or_else(|| WorkspaceError::UnknownCard(card_id.to_string()))?;
            if !card.dependencies.iter().any(|entry| entry == blocker_id) {
                card.dependencies.push(blocker_id.to_string());
            }
            card.clone()
        };
        self.push_audit(
            company_id,
            actor,
            "card.linked",
            card_id,
            Some(blocker_id.to_string()),
        );
        Ok(linked)
    }

    pub fn cards_for_bot(
        &self,
        company_id: &str,
        bot_id: &str,
    ) -> Result<Vec<KanbanCard>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        Ok(board
            .cards
            .iter()
            .filter(|card| card.assignee.as_deref() == Some(bot_id))
            .filter(|card| card.status != CardStatus::Done)
            .cloned()
            .collect())
    }

    pub async fn handoff(
        &self,
        company_id: &str,
        actor: &str,
        card_id: &str,
        to_bot: &str,
    ) -> Result<KanbanCard, WorkspaceError> {
        {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let owns_bot = state
                .bots
                .get(company_id)
                .map(|bots| bots.iter().any(|bot| bot.id == to_bot))
                .unwrap_or(false);
            if !owns_bot {
                return Err(WorkspaceError::UnknownBot(to_bot.to_string()));
            }
        }
        if let Some(service) = self.kanban_service() {
            let card = service
                .update_card(
                    &phoenix_kanban::storage::surrealdb::company_board(company_id),
                    card_id,
                    CardPatch {
                        assignee: Some(Some(to_bot.to_string())),
                        comment: Some(format!("Handed off to {to_bot}.")),
                        ..CardPatch::default()
                    },
                    actor,
                )
                .await
                .map_err(Self::kanban_error)?;
            self.refresh_board_projection(company_id).await;
            self.push_audit(
                company_id,
                actor,
                "card.handoff",
                card_id,
                Some(to_bot.to_string()),
            );
            return Ok(card);
        }
        let card = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let owns_bot = state
                .bots
                .get(company_id)
                .map(|bots| bots.iter().any(|bot| bot.id == to_bot))
                .unwrap_or(false);
            if !owns_bot {
                return Err(WorkspaceError::UnknownBot(to_bot.to_string()));
            }
            let board = state
                .boards
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            let card = board
                .cards
                .iter_mut()
                .find(|card| card.id == card_id)
                .ok_or_else(|| WorkspaceError::UnknownCard(card_id.to_string()))?;
            card.assignee = Some(to_bot.to_string());
            card.updated_at = Utc::now();
            card.history.push(phoenix_kanban::HistoryEntry {
                at: Utc::now(),
                text: format!("Handed off to {to_bot}."),
            });
            card.clone()
        };
        self.recalculate_workload(company_id);
        self.push_audit(
            company_id,
            actor,
            "card.handoff",
            card_id,
            Some(to_bot.to_string()),
        );
        Ok(card)
    }

    pub fn best_match(&self, company_id: &str, required: &[String]) -> Result<Bot, WorkspaceError> {
        let bots = self.bots(company_id)?;
        bots.into_iter()
            .max_by_key(|bot| {
                let overlap = bot
                    .capabilities
                    .iter()
                    .filter(|capability| required.iter().any(|required| required == *capability))
                    .count();
                (
                    overlap,
                    100u16.saturating_sub(u16::from(bot.workload_percent)),
                )
            })
            .ok_or_else(|| WorkspaceError::Invalid("company has no bots".into()))
    }

    pub fn automation_rules(&self, company_id: &str) -> Result<AutomationRuleSet, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .automation
            .get(company_id)
            .cloned()
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))
    }

    pub fn add_rule(
        &self,
        company_id: &str,
        actor: &str,
        rule: AutomationRule,
    ) -> Result<AutomationRuleSet, WorkspaceError> {
        let set = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let set = state
                .automation
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            set.add(rule.clone()).map_err(WorkspaceError::Invalid)?;
            set.clone()
        };
        self.push_audit(company_id, actor, "rule.added", &rule.id, None);
        Ok(set)
    }

    pub fn set_rule_enabled(
        &self,
        company_id: &str,
        actor: &str,
        rule_id: &str,
        enabled: bool,
    ) -> Result<AutomationRuleSet, WorkspaceError> {
        let set = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let set = state
                .automation
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            set.set_enabled(rule_id, enabled)
                .map_err(|_| WorkspaceError::UnknownRule(rule_id.to_string()))?;
            set.clone()
        };
        self.push_audit(
            company_id,
            actor,
            "rule.updated",
            rule_id,
            Some(enabled.to_string()),
        );
        Ok(set)
    }

    pub fn remove_rule(
        &self,
        company_id: &str,
        actor: &str,
        rule_id: &str,
    ) -> Result<AutomationRuleSet, WorkspaceError> {
        let set = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let set = state
                .automation
                .get_mut(company_id)
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
            if !set.remove(rule_id) {
                return Err(WorkspaceError::UnknownRule(rule_id.to_string()));
            }
            set.clone()
        };
        self.push_audit(company_id, actor, "rule.removed", rule_id, None);
        Ok(set)
    }

    pub fn audit_log(
        &self,
        company_id: &str,
        limit: usize,
    ) -> Result<Vec<AuditEntry>, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let entries = state
            .audit
            .get(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let mut newest: Vec<AuditEntry> =
            entries.iter().rev().take(limit.max(1)).cloned().collect();
        newest.reverse();
        Ok(newest)
    }

    pub fn analytics(&self, company_id: &str) -> Result<CompanyAnalytics, WorkspaceError> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let board = state
            .boards
            .get(company_id)
            .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.to_string()))?;
        let bots = state.bots.get(company_id).cloned().unwrap_or_default();
        let wip = state.wip.get(company_id).cloned().unwrap_or_default();
        Ok(analytics::analyze(
            board,
            &bots,
            &wip,
            state.automation_runs,
        ))
    }

    pub async fn dashboard(&self) -> Result<CompanyDashboard, WorkspaceError> {
        let companies = self.list_companies().await?;
        let totals = DashboardTotals {
            companies: companies.len(),
            bots: companies.iter().map(|company| company.bots).sum(),
            projects: companies.iter().map(|company| company.projects).sum(),
            open_cards: companies.iter().map(|company| company.open_cards).sum(),
            rooms: companies.iter().map(|company| company.rooms).sum(),
        };
        Ok(CompanyDashboard { companies, totals })
    }

    pub async fn export(&self, id_or_slug: &str) -> Result<CompanyBundle, WorkspaceError> {
        let company = self.resolve(id_or_slug).await?;
        let company_id = company.company_id.clone();
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        Ok(CompanyBundle {
            version: bundle::BUNDLE_VERSION,
            company: company.clone(),
            bots: state.bots.get(&company_id).cloned().unwrap_or_default(),
            projects: state.projects.get(&company_id).cloned().unwrap_or_default(),
            board: state
                .boards
                .get(&company_id)
                .cloned()
                .ok_or_else(|| WorkspaceError::UnknownCompany(company_id.clone()))?,
            rooms: state.rooms.get(&company_id).cloned().unwrap_or_default(),
            policy: state.policies.get(&company_id).cloned().unwrap_or_default(),
            rules: state
                .automation
                .get(&company_id)
                .cloned()
                .unwrap_or_else(AutomationRuleSet::shipped),
        })
    }

    pub async fn import(&self, bundle: CompanyBundle) -> Result<CompanySpec, WorkspaceError> {
        bundle.validate().map_err(WorkspaceError::Invalid)?;
        let mut company = bundle.company.clone();
        let mut attempt = 0usize;
        loop {
            let slug = if attempt == 0 {
                company.slug.clone()
            } else {
                format!("{}-copy{attempt}", company.slug)
            };
            let company_id = format!("co-{slug}");
            if self
                .repository
                .get_company(&company_id)
                .await
                .map_err(storage)?
                .is_none()
            {
                company.company_id = company_id;
                company.slug = slug;
                break;
            }
            attempt += 1;
            if attempt > 90 {
                return Err(WorkspaceError::DuplicateCompany(company.slug.clone()));
            }
        }
        company.updated_at = Utc::now();
        let company_id = company.company_id.clone();

        let suffix = format!("-c{attempt}");
        let mut bots = bundle.bots.clone();
        let bot_map: BTreeMap<String, String> = bots
            .iter()
            .map(|bot| (bot.id.clone(), format!("{}{}", bot.id, suffix)))
            .collect();
        for bot in bots.iter_mut() {
            let mapped = bot_map
                .get(&bot.id)
                .cloned()
                .unwrap_or_else(|| bot.id.clone());
            bot.id = mapped;
            bot.company_id = company_id.clone();
        }
        let mut projects = bundle.projects.clone();
        let project_map: BTreeMap<String, String> = projects
            .iter()
            .map(|project| (project.id.clone(), format!("{}{}", project.id, suffix)))
            .collect();
        for project in projects.iter_mut() {
            let mapped = project_map
                .get(&project.id)
                .cloned()
                .unwrap_or_else(|| project.id.clone());
            project.id = mapped;
            project.company_id = company_id.clone();
            project.lead_bot = project
                .lead_bot
                .as_ref()
                .and_then(|bot| bot_map.get(bot).cloned());
        }
        let mut board = bundle.board.clone();
        let card_map: BTreeMap<String, String> = board
            .cards
            .iter()
            .map(|card| (card.id.clone(), format!("{}{}", card.id, suffix)))
            .collect();
        for card in board.cards.iter_mut() {
            let mapped = card_map
                .get(&card.id)
                .cloned()
                .unwrap_or_else(|| card.id.clone());
            card.id = mapped;
            card.company_id = Some(company_id.clone());
            card.assignee = card
                .assignee
                .as_ref()
                .and_then(|bot| bot_map.get(bot).cloned());
            card.project_id = card
                .project_id
                .as_ref()
                .and_then(|project| project_map.get(project).cloned());
            card.dependencies = card
                .dependencies
                .iter()
                .filter_map(|dependency| card_map.get(dependency).cloned())
                .collect();
        }
        let mut rooms = bundle.rooms.clone();
        for room in rooms.iter_mut() {
            room.company_id = company_id.clone();
            room.room.members = room
                .room
                .members
                .iter()
                .filter_map(|bot| bot_map.get(bot).cloned())
                .collect();
        }

        self.repository
            .save_company(&company)
            .await
            .map_err(storage)?;
        let employment_count = company.employments.len();
        let mut persisted_employments = 0usize;
        for employment in &company.employments {
            self.repository
                .hire_employee(employment)
                .await
                .map_err(|error| {
                    tracing::error!(
                        company = %company_id,
                        persisted = persisted_employments,
                        total = employment_count,
                        employment = %employment.employment_id,
                        %error,
                        "company import could not persist an employment; reporting failure instead of imported"
                    );
                    storage(error)
                })?;
            persisted_employments += 1;
        }
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.companies.insert(company_id.clone(), company.clone());
            state.boards.insert(company_id.clone(), board);
            state.bots.insert(company_id.clone(), bots);
            state.projects.insert(company_id.clone(), projects);
            state.rooms.insert(company_id.clone(), rooms);
            state
                .policies
                .insert(company_id.clone(), bundle.policy.clone());
            state.members.insert(
                company_id.clone(),
                vec![Member {
                    id: "owner".to_string(),
                    name: "Operator".to_string(),
                    role: Role::Owner,
                }],
            );
            state
                .automation
                .insert(company_id.clone(), bundle.rules.clone());
        }
        self.recalculate_workload(&company_id);
        self.ensure_profiles(&company_id).await?;
        self.push_audit(&company_id, SYSTEM, "company.imported", &company_id, None);
        self.save_now(&company_id).await?;
        self.register_in_index(&company_id).await?;
        Ok(company)
    }

    pub async fn clone_company(
        &self,
        source: &str,
        new_name: &str,
    ) -> Result<CompanySpec, WorkspaceError> {
        let source = self.resolve(source).await?;
        let policy = self
            .policy(&source.company_id)
            .unwrap_or_else(|_| CompanyPolicy::default());
        let company = self
            .provision(ProvisionRequest {
                name: new_name.to_string(),
                blueprint: source.archetype.clone(),
                tagline: Some(source.description.clone()),
                autonomy_tier: Some(policy.autonomy_tier.clone()),
            })
            .await?;
        if let Err(error) = self.set_policy(&company.company_id, SYSTEM, policy) {
            tracing::error!(
                company = %company.company_id,
                %error,
                "company clone could not apply the source policy; the clone keeps the default policy"
            );
        }
        self.push_audit(
            &company.company_id,
            SYSTEM,
            "company.cloned",
            &source.company_id,
            None,
        );
        Ok(company)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provision_request() -> ProvisionRequest {
        ProvisionRequest {
            name: "QA Consolidation Shop".into(),
            blueprint: "software_agency".into(),
            tagline: None,
            autonomy_tier: None,
        }
    }

    #[tokio::test]
    async fn a_workspace_card_is_readable_via_kanban_and_survives_a_restart() {
        let store =
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).unwrap();

        let plugin = WorkspacePlugin::with_store(store.clone(), None);
        let workspace = plugin.workspace();
        let company = workspace.provision(provision_request()).await.unwrap();
        let created = workspace
            .create_card(
                &company.company_id,
                NewCard {
                    title: "QA consolidated card".into(),
                    description: None,
                    project_id: None,
                    assignee: None,
                    status: "backlog".into(),
                    priority: "medium".into(),
                },
            )
            .await
            .expect("the workspace creates the card through the Kanban service");

        // The Kanban service is the single source of truth: the card is
        // immediately visible through it.
        let kanban = workspace.kanban_service().expect("a store-backed service");
        let board_id = phoenix_kanban::storage::surrealdb::company_board(&company.company_id);
        let from_kanban = kanban
            .list_cards(&board_id, None, None)
            .await
            .expect("cards are readable via the Kanban API");
        assert!(from_kanban.iter().any(|card| card.id == created.id));

        // A fresh workspace over the same store models a restart. Its board
        // projection is rebuilt from the store, not from a second RAM store.
        let restarted = WorkspacePlugin::with_store(store, None);
        let restarted_workspace = restarted.workspace();
        restarted_workspace.restore().await.unwrap();
        restarted_workspace
            .sync_board_with_store(&company.company_id)
            .await
            .unwrap();
        let board = restarted_workspace
            .board(&company.company_id, None)
            .unwrap();
        assert!(
            board.cards.iter().any(|card| card.id == created.id),
            "the card persists across a restart"
        );
    }

    #[tokio::test]
    async fn a_moved_workspace_card_is_visible_via_the_kanban_service() {
        let store =
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).unwrap();
        let plugin = WorkspacePlugin::with_store(store, None);
        let workspace = plugin.workspace();
        let company = workspace.provision(provision_request()).await.unwrap();
        let created = workspace
            .create_card(
                &company.company_id,
                NewCard {
                    title: "QA move".into(),
                    description: None,
                    project_id: None,
                    assignee: None,
                    status: "backlog".into(),
                    priority: "medium".into(),
                },
            )
            .await
            .unwrap();
        let moved = workspace
            .move_card(&company.company_id, &created.id, CardStatus::InProgress)
            .await
            .unwrap();
        assert_eq!(moved.status, CardStatus::InProgress);
        let kanban = workspace.kanban_service().unwrap();
        let persisted = kanban.get_card(&created.id).await.unwrap();
        assert_eq!(persisted.status, CardStatus::InProgress);
    }

    /// PA-01 regression: the shipped `decision-follow-up` automation rule fires
    /// from the synchronous `conclude_session()` path. Its card must be written
    /// through `KanbanService`/`SurrealKanbanStore`, not into a second RAM
    /// board, and must survive a workspace restart over the same store.
    #[tokio::test]
    async fn an_automation_card_is_persisted_via_kanban_and_survives_a_restart() {
        let store =
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).unwrap();

        let plugin = WorkspacePlugin::with_store(store.clone(), None);
        let workspace = plugin.workspace();
        let company = workspace.provision(provision_request()).await.unwrap();
        let bots = workspace.bots(&company.company_id).unwrap();
        let session = workspace
            .start_group_session(
                &company.company_id,
                "delivery",
                "Pick a risk",
                vec![bots[0].id.clone()],
            )
            .unwrap();
        workspace
            .record_turn(&session.id, "Retire the review queue.")
            .unwrap();
        workspace
            .conclude_session(&session.id, "Retire the review queue")
            .unwrap();

        let kanban = workspace.kanban_service().expect("a store-backed service");
        let board_id = phoenix_kanban::storage::surrealdb::company_board(&company.company_id);
        let cards = kanban
            .list_cards(&board_id, None, None)
            .await
            .expect("automation cards are readable via the Kanban service");
        let automation_card = cards
            .iter()
            .find(|card| card.title == "Follow up: Retire the review queue")
            .expect("the automation rule created its card in the Kanban store");
        assert_eq!(automation_card.status, CardStatus::Todo);
        assert_eq!(
            automation_card.description.as_deref(),
            Some("Created by an automation rule.")
        );

        let restarted = WorkspacePlugin::with_store(store, None);
        let restarted_workspace = restarted.workspace();
        restarted_workspace.restore().await.unwrap();
        restarted_workspace
            .sync_board_with_store(&company.company_id)
            .await
            .unwrap();
        let restarted_kanban = restarted_workspace.kanban_service().unwrap();
        let persisted = restarted_kanban
            .get_card(&automation_card.id)
            .await
            .expect("the automation card persists across a workspace restart");
        assert_eq!(persisted.title, automation_card.title);
        let board = restarted_workspace
            .board(&company.company_id, None)
            .unwrap();
        assert!(
            board.cards.iter().any(|card| card.id == automation_card.id),
            "the restarted board projection is rebuilt from the persistent store"
        );
    }

    struct FailingProjectionRepo;

    #[async_trait::async_trait]
    impl phoenix_kanban::KanbanRepository for FailingProjectionRepo {
        async fn get_board(&self, _board_id: &str) -> phoenix_core::Result<KanbanBoard> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn list_cards(
            &self,
            _board_id: &str,
            _status: Option<&str>,
            _assignee: Option<&str>,
        ) -> phoenix_core::Result<Vec<KanbanCard>> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn get_card(&self, _card_id: &str) -> phoenix_core::Result<Option<KanbanCard>> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn save_card(&self, _board_id: &str, _card: &KanbanCard) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn delete_card(&self, _card_id: &str) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn log_event(&self, _event: &phoenix_kanban::BoardEvent) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }

        async fn list_events(
            &self,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<phoenix_kanban::BoardEvent>> {
            Err(phoenix_core::PhoenixError::Storage(
                "projection read failed".into(),
            ))
        }
    }

    #[tokio::test]
    async fn a_projection_refresh_failure_does_not_report_a_written_card_as_failed() {
        let store =
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).unwrap();
        let plugin = WorkspacePlugin::with_store(store, None);
        let workspace = plugin.workspace();
        let company = workspace.provision(provision_request()).await.unwrap();

        // The authoritative service still uses the real store; only the
        // projection refresh is broken.
        workspace.with_kanban(Arc::new(FailingProjectionRepo));
        let created = workspace
            .create_card(
                &company.company_id,
                NewCard {
                    title: "QA projection failure".into(),
                    description: None,
                    project_id: None,
                    assignee: None,
                    status: "backlog".into(),
                    priority: "medium".into(),
                },
            )
            .await
            .expect("the persistent Kanban write succeeded");
        let persisted = workspace
            .kanban_service()
            .unwrap()
            .get_card(&created.id)
            .await
            .unwrap();
        assert_eq!(persisted.id, created.id);
    }

    // ---- W2 equivalence tests for the characterized workspace store ------

    async fn standalone_workspace() -> (CompanyWorkspace, String) {
        let workspace = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
        let company = workspace.provision(provision_request()).await.unwrap();
        (workspace, company.company_id)
    }

    fn new_card(title: &str, status: &str) -> NewCard {
        NewCard {
            title: title.to_string(),
            description: None,
            project_id: None,
            assignee: None,
            status: status.to_string(),
            priority: "medium".to_string(),
        }
    }

    fn set_wip(workspace: &CompanyWorkspace, company_id: &str, limits: &[(&str, usize)]) {
        let mut state = workspace
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let target = state.wip.entry(company_id.to_string()).or_default();
        for (column, limit) in limits {
            target.insert((*column).to_string(), *limit);
        }
    }

    #[tokio::test]
    async fn wip_create_parity_is_strict_and_done_exempt() {
        let (workspace, company_id) = standalone_workspace().await;
        {
            let mut state = workspace
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            state.boards.get_mut(&company_id).unwrap().cards.clear();
        }
        set_wip(&workspace, &company_id, &[("backlog", 1), ("done", 0)]);

        assert!(workspace
            .create_card(&company_id, new_card("first", "backlog"))
            .await
            .is_ok());
        let rejected = workspace
            .create_card(&company_id, new_card("second", "backlog"))
            .await
            .unwrap_err();
        assert!(
            matches!(rejected, WorkspaceError::WipLimit { ref column, limit } if column.as_str() == "backlog" && limit == 1),
            "a full column refuses the next create: {rejected}"
        );
        assert!(
            workspace
                .create_card(&company_id, new_card("done", "done"))
                .await
                .is_ok(),
            "Done is exempt from the create WIP limit"
        );

        // The helper behind the future canonical store reproduces the same
        // admission rule for the workspace-compatible profile.
        let hooks = phoenix_kanban::StorePolicyHooks::workspace_compatible();
        assert!(hooks.check_wip_create);
        assert!(hooks.wip_done_exempt);
        assert!(!phoenix_kanban::wip_allows(1, 1, false, false));
        assert!(phoenix_kanban::wip_allows(
            1,
            0,
            hooks.wip_done_exempt,
            false
        ));
    }

    #[tokio::test]
    async fn wip_move_parity_exempts_done_and_excludes_the_moving_card() {
        let (workspace, company_id) = standalone_workspace().await;
        {
            let mut state = workspace
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            state.boards.get_mut(&company_id).unwrap().cards.clear();
        }
        set_wip(
            &workspace,
            &company_id,
            &[("backlog", 10), ("in_progress", 1), ("done", 0)],
        );
        let first = workspace
            .create_card(&company_id, new_card("first", "backlog"))
            .await
            .unwrap();
        let second = workspace
            .create_card(&company_id, new_card("second", "backlog"))
            .await
            .unwrap();

        assert!(workspace
            .move_card(&company_id, &first.id, CardStatus::InProgress)
            .await
            .is_ok());
        let rejected = workspace
            .move_card(&company_id, &second.id, CardStatus::InProgress)
            .await
            .unwrap_err();
        assert!(matches!(rejected, WorkspaceError::WipLimit { .. }));
        assert!(
            workspace
                .move_card(&company_id, &first.id, CardStatus::InProgress)
                .await
                .is_ok(),
            "a same-column move does not consume a second slot"
        );
        assert!(
            workspace
                .move_card(&company_id, &second.id, CardStatus::Done)
                .await
                .is_ok(),
            "Done is exempt even with a zero limit"
        );

        let hooks = phoenix_kanban::StorePolicyHooks::workspace_compatible();
        assert!(!phoenix_kanban::wip_allows(1, 1, false, false));
        assert!(phoenix_kanban::wip_allows(
            1,
            1,
            false,
            hooks.wip_exclude_self
        ));
        assert!(phoenix_kanban::wip_allows(
            9,
            1,
            hooks.wip_done_exempt,
            false
        ));
    }

    #[tokio::test]
    async fn dependency_gate_parity_workspace_checks_every_status() {
        let (workspace, company_id) = standalone_workspace().await;
        let (_, target) = {
            let mut state = workspace
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let board = state.boards.get_mut(&company_id).unwrap();
            let blocker = board.cards[0].id.clone();
            let target = board.cards[1].id.clone();
            board.cards[0].status = CardStatus::Todo;
            board.cards[1].dependencies = vec![blocker.clone()];
            (blocker, target)
        };

        assert!(!phoenix_kanban::dependency_blocks(
            phoenix_kanban::DependencyGateSets::ReviewTestingApprovalDone,
            "backlog"
        ));
        assert!(phoenix_kanban::dependency_blocks(
            phoenix_kanban::DependencyGateSets::AllStatuses,
            "backlog"
        ));
        let blocked = workspace
            .move_card(&company_id, &target, CardStatus::Backlog)
            .await
            .unwrap_err();
        assert!(
            matches!(blocked, WorkspaceError::Blocked { ref card, .. } if card.as_str() == target),
            "the workspace gate blocks even a move into backlog: {blocked}"
        );

        {
            let mut state = workspace
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let board = state.boards.get_mut(&company_id).unwrap();
            board.cards[0].status = CardStatus::Done;
        }
        assert!(
            workspace
                .move_card(&company_id, &target, CardStatus::Backlog)
                .await
                .is_ok(),
            "a Done dependency unblocks the move"
        );
    }

    #[test]
    fn event_kind_and_id_adapter_parity_keeps_payloads_intact() {
        let mut event = phoenix_kanban::BoardEvent::new("card.created", "system", "created");
        event.payload = json!({"source": "workspace", "attempt": 2});
        let payload = event.payload.clone();
        let actor = event.actor.clone();
        event.event_type = phoenix_kanban::event_kind(
            &event.event_type,
            phoenix_kanban::EventKindAdapter::DottedToSnake,
        );
        assert_eq!(event.event_type, "card_created");
        assert_eq!(event.payload, payload, "only the kind is adapted");
        assert_eq!(event.actor, actor);

        assert_eq!(
            phoenix_kanban::StorePolicyHooks::default().event_kind_adapter,
            phoenix_kanban::EventKindAdapter::Verbatim
        );
        assert_eq!(
            phoenix_kanban::StorePolicyHooks::workspace_compatible().event_kind_adapter,
            phoenix_kanban::EventKindAdapter::DottedToSnake
        );
    }

    #[tokio::test]
    async fn legacy_card_ids_are_the_workspace_sequence_ids() {
        let (workspace, company_id) = standalone_workspace().await;
        let created = workspace
            .create_card(&company_id, new_card("legacy", "backlog"))
            .await
            .unwrap();
        let sequence = created
            .id
            .strip_prefix("card-")
            .and_then(|suffix| suffix.parse::<u64>().ok())
            .expect("the standalone workspace generates card-{seq} ids");
        assert!(sequence >= 1);
        assert!(!phoenix_kanban::StorePolicyHooks::default().legacy_card_id_reads);
        assert!(phoenix_kanban::StorePolicyHooks::workspace_compatible().legacy_card_id_reads);
    }

    #[test]
    fn workspace_plugin_id_service_tool_and_route_are_unchanged() {
        let plugin = WorkspacePlugin::new();
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, "phoenix.company.workspace");
        assert_eq!(WorkspacePlugin::ID, "phoenix.company.workspace");
        assert_eq!(WORKSPACE_SERVICE, "company.workspace");
        assert_eq!(WORKSPACE_TOOL, "workspace_ops");
        assert!(manifest.requested_permissions.contains("services.register"));
        assert!(manifest.requested_permissions.contains("tools.register"));
        assert!(manifest.requested_permissions.contains("routes.register"));

        let namespace = format!("/api/plugins/{}/v1", WorkspacePlugin::ID);
        assert_eq!(namespace, "/api/plugins/phoenix.company.workspace/v1");
        let contribution = phoenix_plugin_sdk::ApiRouteContribution::new_required(
            WorkspacePlugin::ID,
            namespace.clone(),
            (),
        )
        .expect("the workspace surface stays a valid required route");
        assert_eq!(contribution.plugin_id(), WorkspacePlugin::ID);
        assert_eq!(contribution.namespace(), namespace);
        assert!(contribution.required());
    }

    /// Behaves like the in-memory repository but refuses every employment
    /// write, so an import cannot silently claim it persisted the roster.
    struct RefusingEmploymentRepository {
        inner: InMemoryCompanyRepository,
    }

    #[async_trait::async_trait]
    impl CompanyPluginRepository for RefusingEmploymentRepository {
        async fn list_companies(&self) -> phoenix_core::Result<Vec<CompanySpec>> {
            self.inner.list_companies().await
        }
        async fn get_company(&self, id_or_slug: &str) -> phoenix_core::Result<Option<CompanySpec>> {
            self.inner.get_company(id_or_slug).await
        }
        async fn save_company(&self, company: &CompanySpec) -> phoenix_core::Result<()> {
            self.inner.save_company(company).await
        }
        async fn delete_company(&self, id_or_slug: &str) -> phoenix_core::Result<bool> {
            self.inner.delete_company(id_or_slug).await
        }
        async fn list_employees(&self, company_id: &str) -> phoenix_core::Result<Vec<Employment>> {
            self.inner.list_employees(company_id).await
        }
        async fn hire_employee(&self, _employment: &Employment) -> phoenix_core::Result<()> {
            Err(phoenix_core::PhoenixError::Storage(
                "the employment write was refused".into(),
            ))
        }
        async fn list_directives(
            &self,
            company_id: &str,
        ) -> phoenix_core::Result<Vec<ApexDirective>> {
            self.inner.list_directives(company_id).await
        }
        async fn save_directive(&self, directive: &ApexDirective) -> phoenix_core::Result<()> {
            self.inner.save_directive(directive).await
        }
        async fn list_releases(
            &self,
            company_id: &str,
        ) -> phoenix_core::Result<Vec<ReleaseTracker>> {
            self.inner.list_releases(company_id).await
        }
        async fn save_release(&self, release: &ReleaseTracker) -> phoenix_core::Result<()> {
            self.inner.save_release(release).await
        }
    }

    #[tokio::test]
    async fn an_import_that_cannot_persist_employments_reports_failure() {
        let source = CompanyWorkspace::new(Arc::new(InMemoryCompanyRepository::new()));
        let company = source.provision(provision_request()).await.unwrap();
        let bundle = source.export(&company.company_id).await.unwrap();

        let target = CompanyWorkspace::new(Arc::new(RefusingEmploymentRepository {
            inner: InMemoryCompanyRepository::new(),
        }));
        let error = target
            .import(bundle)
            .await
            .expect_err("the import must not claim success for employments it did not persist");
        assert!(
            error.to_string().contains("employment write was refused"),
            "the storage failure reaches the caller: {error}"
        );
    }
}
