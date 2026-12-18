use chrono::Utc;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::domain::{BoardEvent, BoardMetrics, CardPriority, CardStatus, KanbanBoard, KanbanCard};
use crate::policy_hooks::{
    dependency_blocks, dependency_satisfied, event_kind, wip_allows, StorePolicyHooks,
};
use crate::storage::KanbanRepository;

/// Deserialize a three-state patch field from JSON.
///
/// Serde maps an explicit `null` on `Option<Option<T>>` to the outer `None`,
/// which would make "clear the value" indistinguishable from "leave
/// unchanged". Reading the raw value first keeps all three states distinct:
/// absent -> None (handled by `#[serde(default)]`), null -> Some(None),
/// value -> Some(Some(value)).
pub(crate) fn deserialize_three_state<'de, D, T>(
    deserializer: D,
) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(Some(None)),
        other => serde_json::from_value(other)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CardPatch {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<CardStatus>,
    pub priority: Option<CardPriority>,
    /// Three-state like the scope fields: `None` = unchanged, `Some(None)` =
    /// clear the assignee, `Some(Some(name))` = set it.
    #[serde(default, deserialize_with = "deserialize_three_state")]
    pub assignee: Option<Option<String>>,
    pub project_name: Option<String>,
    /// A note appended to the card's history trail (audit + discussion).
    pub comment: Option<String>,
    /// Scope fields use three-state semantics: `None` = leave unchanged,
    /// `Some(None)` = clear the link, `Some(Some(id))` = set it.
    #[serde(default, deserialize_with = "deserialize_three_state")]
    pub project_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "deserialize_three_state")]
    pub company_id: Option<Option<String>>,
    pub progress: Option<Option<f64>>,
    pub deadline: Option<String>,
    pub evidence: Option<String>,
    /// Three-state: `None` = unchanged, `Some(None)` = clear the estimate,
    /// `Some(Some(hours))` = set it.
    #[serde(default, deserialize_with = "deserialize_three_state")]
    pub estimate_hours: Option<Option<f64>>,
}

/// The content fields of a new Kanban card.
#[derive(Debug, Clone, Default)]
pub struct CardDraft {
    /// Explicit card identity. A caller that already owns the identity (for
    /// example a company work item whose id is its task id) supplies it here;
    /// otherwise the service generates `card-<uuid>`.
    pub id: Option<String>,
    pub description: Option<String>,
    pub status: Option<CardStatus>,
    pub assignee: Option<String>,
    pub priority: Option<CardPriority>,
    /// Acceptance criteria stored on the task record.
    pub acceptance: Option<String>,
    /// Extra metadata preserved verbatim in the task payload.
    pub metadata: Value,
}

/// Optional project/company scope for a new Kanban card.
///
/// The company is derived from the project when a project is supplied, so the
/// two cannot disagree on the stored card.
#[derive(Debug, Clone, Default)]
pub struct CardScope {
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub company_id: Option<String>,
}

pub type EventBroadcaster = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;

/// Resolves a project id to its owning company.
///
/// `None` means the project is unknown to the store; `Some(None)` means it is
/// a standalone project (no company); `Some(Some(id))` means it belongs to a
/// company. The service uses this to derive a card's company from its project
/// so the relationship cannot drift between UI and API clients.
pub type ProjectCompanyResolver =
    Arc<dyn Fn(&str) -> Pin<Box<dyn Future<Output = Option<Option<String>>> + Send>> + Send + Sync>;

pub struct KanbanService {
    repository: Arc<dyn KanbanRepository>,
    broadcaster: Option<EventBroadcaster>,
    events_tx: tokio::sync::broadcast::Sender<BoardEvent>,
    project_company_resolver: Option<ProjectCompanyResolver>,
    /// Additive policy holder. The default profile reproduces this service's
    /// current behavior exactly; the workspace-compatible profile is opt-in
    /// through [`KanbanService::with_policy_hooks`] and no current call site
    /// installs it.
    policy_hooks: StorePolicyHooks,
}

impl KanbanService {
    const EVENT_CHANNEL_CAPACITY: usize = 256;

    pub fn new(repository: Arc<dyn KanbanRepository>) -> Self {
        let (events_tx, _) = tokio::sync::broadcast::channel(Self::EVENT_CHANNEL_CAPACITY);
        Self {
            repository,
            broadcaster: None,
            events_tx,
            project_company_resolver: None,
            policy_hooks: StorePolicyHooks::default(),
        }
    }

    /// Install a card-store policy profile. Existing call sites keep the
    /// canonical default; a host may opt into the workspace profile when the
    /// two stores are consolidated.
    pub fn with_policy_hooks(mut self, hooks: StorePolicyHooks) -> Self {
        self.policy_hooks = hooks;
        self
    }

    pub fn policy_hooks(&self) -> &StorePolicyHooks {
        &self.policy_hooks
    }

    /// WIP admission for the configured profile. The canonical profile has
    /// both checks disabled, so this helper is never awaited on a current
    /// create/move path and adds no repository traffic there.
    async fn wip_allows_target(
        &self,
        board_id: &str,
        status: &CardStatus,
        moving_card_id: Option<&str>,
    ) -> Result<bool> {
        let limits = self.wip_limits(board_id).await?;
        let Some(limit) = limits.get(status.as_str()).copied() else {
            return Ok(true);
        };
        let board = self.repository.get_board(board_id).await?;
        let count = board
            .cards
            .iter()
            .filter(|card| card.status.as_str() == status.as_str())
            .count();
        let moving_is_self = match moving_card_id {
            Some(id) => {
                self.policy_hooks.wip_exclude_self
                    && board
                        .cards
                        .iter()
                        .any(|card| card.id == id && card.status.as_str() == status.as_str())
            }
            None => false,
        };
        Ok(wip_allows(
            count,
            limit,
            self.policy_hooks.wip_done_exempt && status == &CardStatus::Done,
            moving_is_self,
        ))
    }

    /// Inject the project -> company lookup used to keep card scope consistent.
    pub fn with_project_company_resolver(mut self, resolver: ProjectCompanyResolver) -> Self {
        self.project_company_resolver = Some(resolver);
        self
    }

    /// Derive a company from a project, falling back to the caller's explicit
    /// value when there is no project, no resolver, or the project is unknown.
    async fn derived_company(
        &self,
        project_id: Option<&str>,
        fallback: Option<String>,
    ) -> Option<String> {
        let Some(project_id) = project_id.filter(|id| !id.trim().is_empty()) else {
            return fallback;
        };
        let Some(resolver) = &self.project_company_resolver else {
            return fallback;
        };
        match resolver(project_id).await {
            Some(company) => company,
            None => {
                tracing::warn!(
                    project_id = %project_id,
                    "unknown project while resolving Kanban card company; keeping supplied company"
                );
                fallback
            }
        }
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<BoardEvent> {
        self.events_tx.subscribe()
    }

    fn publish(&self, event: &BoardEvent) {
        let _ = self.events_tx.send(event.clone());
    }

    pub fn with_broadcaster(mut self, broadcaster: EventBroadcaster) -> Self {
        self.broadcaster = Some(broadcaster);
        self
    }

    pub async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
        self.repository.get_board(board_id).await
    }

    pub async fn get_metrics(&self, board_id: &str) -> Result<BoardMetrics> {
        self.repository.get_metrics(board_id).await
    }

    pub async fn list_cards(
        &self,
        board_id: &str,
        status: Option<&str>,
        assignee: Option<&str>,
    ) -> Result<Vec<KanbanCard>> {
        let cards = self
            .repository
            .list_cards(board_id, status, assignee)
            .await?;
        let mut backfilled = 0usize;
        let mut out = Vec::with_capacity(cards.len());
        for mut card in cards {
            // One-time data repair: cards created before the scope feature can
            // carry a project but no company. Derive it once and persist it,
            // so filters and reports see a complete mapping afterwards.
            if card.company_id.is_none() {
                if let Some(project_id) = card.project_id.clone() {
                    if let Some(company) = self.derived_company(Some(&project_id), None).await {
                        card.company_id = Some(company);
                        match self.repository.save_card(board_id, &card).await {
                            Ok(()) => backfilled += 1,
                            Err(error) => tracing::warn!(
                                %error,
                                card_id = %card.id,
                                "could not backfill Kanban card company"
                            ),
                        }
                    }
                }
            }
            out.push(card);
        }
        if backfilled > 0 {
            tracing::info!(
                count = backfilled,
                board = board_id,
                "backfilled Kanban card companies from projects"
            );
        }
        Ok(out)
    }

    pub async fn get_card(&self, card_id: &str) -> Result<KanbanCard> {
        self.repository
            .get_card(card_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "KanbanCard",
                id: card_id.to_string(),
            })
    }

    pub async fn create_card(
        &self,
        board_id: &str,
        title: &str,
        description: Option<String>,
        status: Option<CardStatus>,
        assignee: Option<String>,
        priority: Option<CardPriority>,
        actor: &str,
    ) -> Result<KanbanCard> {
        self.create_card_scoped(
            board_id,
            title,
            CardDraft {
                description,
                status,
                assignee,
                priority,
                ..CardDraft::default()
            },
            CardScope::default(),
            actor,
        )
        .await
    }

    /// Create a card with an explicit scope. The company is derived from the
    /// project when one is supplied, so an API client cannot store a card whose
    /// project and company disagree.
    pub async fn create_card_scoped(
        &self,
        board_id: &str,
        title: &str,
        draft: CardDraft,
        scope: CardScope,
        actor: &str,
    ) -> Result<KanbanCard> {
        let card_id = draft
            .id
            .clone()
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| format!("card-{}", uuid::Uuid::new_v4()));
        let st = draft.status.unwrap_or(CardStatus::Backlog);
        let mut card = KanbanCard::new(&card_id, title, st.clone());
        card.description = draft.description;
        card.assignee = draft.assignee;
        card.acceptance = draft.acceptance;
        card.metadata = draft.metadata;
        if let Some(p) = draft.priority {
            card.priority = p;
        }
        card.project_id = scope.project_id.clone().filter(|id| !id.trim().is_empty());
        card.project_name = scope.project_name;
        card.company_id = self
            .derived_company(card.project_id.as_deref(), scope.company_id)
            .await;

        if self.policy_hooks.check_wip_create
            && !self.wip_allows_target(board_id, &st, None).await?
        {
            return Err(PhoenixError::Invalid(format!(
                "column '{}' is at its WIP limit",
                st.as_str()
            )));
        }

        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            event_kind("card_created", self.policy_hooks.event_kind_adapter),
            &card_id,
            actor,
            None,
            Some(card.status.as_str().to_string()),
            format!("Card '{title}' created in {}", card.status),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        self.record_snapshot(board_id).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                "kanban-system",
                &format!(
                    "📋 [Kanban] New card created: '{title}' in column {}",
                    card.status
                ),
            );
        }

        Ok(card)
    }

    pub async fn move_card(
        &self,
        board_id: &str,
        card_id: &str,
        new_status: CardStatus,
        note: Option<String>,
        actor: &str,
    ) -> Result<KanbanCard> {
        self.move_card_inner(board_id, card_id, new_status, note, actor, None)
            .await
    }

    /// Move a card only when the stored card still carries
    /// `expected_updated_at`. A concurrent move that already changed the card
    /// is reported as an explicit conflict instead of silently overwriting it.
    pub async fn move_card_checked(
        &self,
        board_id: &str,
        card_id: &str,
        new_status: CardStatus,
        expected_updated_at: chrono::DateTime<chrono::Utc>,
        note: Option<String>,
        actor: &str,
    ) -> Result<KanbanCard> {
        self.move_card_inner(
            board_id,
            card_id,
            new_status,
            note,
            actor,
            Some(expected_updated_at),
        )
        .await
    }

    async fn move_card_inner(
        &self,
        board_id: &str,
        card_id: &str,
        new_status: CardStatus,
        note: Option<String>,
        actor: &str,
        expected_updated_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        if dependency_blocks(self.policy_hooks.dependency_gate_sets, new_status.as_str()) {
            let mut dependency_done: std::collections::HashMap<String, bool> = Default::default();
            for dep_id in &card.dependencies {
                let is_done = match self.get_card(dep_id).await {
                    Ok(dep) => Some(dep.status == CardStatus::Done),
                    Err(_) => None,
                };
                dependency_done.insert(dep_id.clone(), dependency_satisfied(is_done));
            }
            let open = card.blocked_by_open_dependencies(&|dep_id: &str| {
                dependency_done.get(dep_id).copied().unwrap_or(true)
            });
            if !open.is_empty() {
                return Err(phoenix_core::PhoenixError::Invalid(format!(
                    "card '{}' is blocked by unfinished dependencies: {}",
                    card.title,
                    open.join(", ")
                )));
            }
        }
        if self.policy_hooks.check_wip_move
            && !self
                .wip_allows_target(board_id, &new_status, Some(card_id))
                .await?
        {
            return Err(PhoenixError::Invalid(format!(
                "column '{}' is at its WIP limit",
                new_status.as_str()
            )));
        }
        let old_status = card.status.as_str().to_string();
        card.move_to(new_status.clone(), note.clone());

        match expected_updated_at {
            Some(expected) => {
                if !self
                    .repository
                    .save_card_if_unchanged(board_id, &card, expected)
                    .await?
                {
                    return Err(PhoenixError::Conflict(format!(
                        "card '{card_id}' changed after the expected version; re-read it and retry"
                    )));
                }
            }
            None => self.repository.save_card(board_id, &card).await?,
        }

        let event = BoardEvent::for_card(
            event_kind("card_moved", self.policy_hooks.event_kind_adapter),
            card_id,
            actor,
            Some(old_status.clone()),
            Some(new_status.as_str().to_string()),
            note.unwrap_or_else(|| format!("Moved card to {new_status}")),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        self.record_snapshot(board_id).await;

        if let Some(broadcaster) = &self.broadcaster {
            broadcaster(
                "general",
                actor,
                &format!(
                    "🚀 [Kanban] Card '{}' moved: {} -> {}",
                    card.title, old_status, new_status
                ),
            );
        }

        Ok(card)
    }

    pub async fn update_card(
        &self,
        board_id: &str,
        card_id: &str,
        patch: CardPatch,
        actor: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let old_status = card.status.as_str().to_string();
        let old_scope = (card.project_id.clone(), card.company_id.clone());

        if let Some(title) = patch.title {
            card.title = title;
        }
        if let Some(description) = patch.description {
            card.description = Some(description);
        }
        if let Some(status) = patch.status {
            card.move_to(status, Some("Status updated via API".into()));
        }
        if let Some(priority) = patch.priority {
            card.priority = priority;
        }
        if let Some(assignee) = patch.assignee {
            card.assignee = assignee;
        }
        if let Some(project_name) = patch.project_name {
            card.project_name = Some(project_name);
        }

        // Scope: the project is the source of truth for the company. The
        // three-state patch fields distinguish "leave alone", "clear", and
        // "set", so an empty string is never mistaken for a missing value.
        let project_patch = patch.project_id.clone();
        let company_patch = patch.company_id.clone();
        let project_was_patched = project_patch.is_some();
        let company_was_patched = company_patch.is_some();

        if let Some(project_id) = project_patch {
            card.project_id = project_id.filter(|id| !id.trim().is_empty());
            if card.project_id.is_none() {
                card.project_name = None;
            }
        }

        if project_was_patched {
            // Derive the company from the project, overriding any conflicting
            // client value. The client value is only a fallback for an unknown
            // project (or when no resolver is installed).
            let fallback = company_patch.clone().and_then(|value| value);
            card.company_id = self
                .derived_company(card.project_id.as_deref(), fallback)
                .await;
        } else if let Some(company_id) = company_patch {
            card.company_id = company_id.clone();
            // Keep the current project only if it still fits the new company.
            // Clearing the company keeps standalone projects only.
            if let Some(project_id) = card.project_id.clone() {
                let project_company = self.derived_company(Some(&project_id), None).await;
                let compatible = match company_id.as_deref() {
                    Some(company) => project_company.as_deref() == Some(company),
                    None => project_company.is_none(),
                };
                if !compatible {
                    card.project_id = None;
                    card.project_name = None;
                }
            }
        }

        if project_was_patched || company_was_patched {
            let label = |value: &Option<String>| value.clone().unwrap_or_else(|| "none".into());
            card.history.push(crate::domain::HistoryEntry {
                at: Utc::now(),
                text: format!(
                    "Scope: project {} / company {} -> project {} / company {}",
                    label(&old_scope.0),
                    label(&old_scope.1),
                    label(&card.project_id),
                    label(&card.company_id),
                ),
            });
        }

        if let Some(comment) = patch.comment.filter(|text| !text.trim().is_empty()) {
            card.history.push(crate::domain::HistoryEntry {
                at: Utc::now(),
                text: format!("Comment: {}", comment.trim()),
            });
        }

        if let Some(progress) = patch.progress {
            card.progress = progress;
        }
        if let Some(deadline) = patch.deadline {
            card.deadline = Some(deadline);
        }
        if let Some(evidence) = patch.evidence {
            card.evidence = Some(evidence);
        }
        if let Some(estimate_hours) = patch.estimate_hours {
            card.estimate_hours = estimate_hours;
        }

        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "card_updated",
            card_id,
            actor,
            Some(old_status),
            Some(card.status.as_str().to_string()),
            "Card updated",
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        self.record_snapshot(board_id).await;

        Ok(card)
    }

    pub async fn delete_card(&self, card_id: &str, actor: &str) -> Result<()> {
        // Address only cards: a task row owned by another subsystem is not
        // deletable through the board, and a missing id is a 404, not a 204.
        self.get_card(card_id).await?;
        self.repository.delete_card(card_id).await?;
        let event = BoardEvent::new(
            "card_deleted",
            actor,
            format!("Card '{card_id}' deleted from board"),
        );
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(())
    }

    pub async fn list_events(&self, limit: usize) -> Result<Vec<BoardEvent>> {
        self.repository.list_events(limit).await
    }

    pub async fn sync_cards(&self, board_id: &str, cards: Vec<KanbanCard>) -> Result<usize> {
        let count = cards.len();
        for card in cards {
            self.repository.save_card(board_id, &card).await?;
        }
        Ok(count)
    }

    pub async fn start_work(&self, board_id: &str, card_id: &str, who: &str) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        card.start_work(who);
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "work_started",
            card_id,
            who,
            None,
            None,
            format!("Work started on '{}'", card.title),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    pub async fn stop_work(&self, board_id: &str, card_id: &str) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let closed = card.stop_work();
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "work_stopped",
            card_id,
            card.assignee.clone().unwrap_or_else(|| "human".into()),
            None,
            None,
            format!(
                "Work stopped on '{}' ({} session(s) closed, {}s total)",
                card.title, closed, card.time_spent_seconds
            ),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    pub async fn log_time(
        &self,
        board_id: &str,
        card_id: &str,
        who: &str,
        seconds: u64,
        note: Option<String>,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        card.log_time(who, seconds, note.clone());
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "time_logged",
            card_id,
            who,
            None,
            None,
            format!(
                "Logged {} on '{}' ({:.1}h total)",
                crate::humantime_word(seconds),
                card.title,
                card.time_spent_seconds as f64 / 3600.0
            ),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    pub async fn set_dependencies(
        &self,
        board_id: &str,
        card_id: &str,
        dependencies: Vec<String>,
        actor: &str,
    ) -> Result<KanbanCard> {
        let mut card = self.get_card(card_id).await?;
        let mut cleaned: Vec<String> = Vec::new();
        for dep in dependencies {
            let dep = dep.trim().to_string();
            if dep.is_empty() || dep == card.id || cleaned.iter().any(|existing| existing == &dep) {
                continue;
            }
            self.get_card(&dep).await?;
            cleaned.push(dep);
        }
        card.dependencies = cleaned.clone();
        card.history.push(crate::domain::HistoryEntry {
            at: Utc::now(),
            text: format!(
                "Dependencies set: {}",
                if cleaned.is_empty() {
                    "none".to_string()
                } else {
                    cleaned.join(", ")
                }
            ),
        });
        card.updated_at = Utc::now();
        self.repository.save_card(board_id, &card).await?;

        let event = BoardEvent::for_card(
            "dependencies_set",
            card_id,
            actor,
            None,
            None,
            format!(
                "Dependencies set on '{}': {}",
                card.title,
                if cleaned.is_empty() {
                    "none".to_string()
                } else {
                    cleaned.join(", ")
                }
            ),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(card)
    }

    pub async fn wip_limits(
        &self,
        board_id: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        self.repository.wip_limits(board_id).await
    }

    pub async fn set_wip_limits(
        &self,
        board_id: &str,
        limits: std::collections::BTreeMap<String, usize>,
        actor: &str,
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        self.repository.save_wip_limits(board_id, &limits).await?;
        let event = BoardEvent::new(
            "wip_limits_set",
            actor,
            format!(
                "WIP limits set for board '{board_id}': {}",
                limits
                    .iter()
                    .map(|(column, limit)| format!("{column}={limit}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(limits)
    }

    pub async fn metrics_history(
        &self,
        board_id: &str,
        limit: usize,
    ) -> Result<Vec<crate::domain::MetricsSnapshot>> {
        self.repository.metrics_history(board_id, limit).await
    }

    pub async fn recurring_definitions(
        &self,
        board_id: &str,
    ) -> Result<Vec<crate::domain::RecurringCardDef>> {
        self.repository.list_recurring(board_id).await
    }

    pub async fn set_recurring_definitions(
        &self,
        board_id: &str,
        defs: Vec<crate::domain::RecurringCardDef>,
        actor: &str,
    ) -> Result<Vec<crate::domain::RecurringCardDef>> {
        self.repository.save_recurring(board_id, &defs).await?;
        let event = BoardEvent::new(
            "recurring_set",
            actor,
            format!(
                "Recurring card definitions set for board '{board_id}': {}",
                defs.len()
            ),
        )
        .with_board(board_id);
        let _ = self.repository.log_event(&event).await;
        self.publish(&event);
        Ok(defs)
    }

    /// Delete one recurring definition, answering [`PhoenixError::NotFound`]
    /// for an unknown id so the route can answer 404 instead of a false 200.
    pub async fn delete_recurring_definition(
        &self,
        board_id: &str,
        def_id: &str,
        actor: &str,
    ) -> Result<crate::domain::RecurringCardDef> {
        let defs = self.repository.list_recurring(board_id).await?;
        let Some(removed) = defs.iter().find(|def| def.id == def_id).cloned() else {
            return Err(PhoenixError::NotFound {
                entity: "RecurringCardDef",
                id: def_id.to_string(),
            });
        };
        let remaining = defs
            .into_iter()
            .filter(|def| def.id != def_id)
            .collect::<Vec<_>>();
        self.set_recurring_definitions(board_id, remaining, actor)
            .await?;
        Ok(removed)
    }

    /// Whether a recurring definition is due, with a human-readable reason.
    ///
    /// `interval` compares elapsed seconds, `daily` compares the calendar day,
    /// and `cron` parses the expression and fires only once an occurrence
    /// after `last_instantiated` has actually passed. An unparseable cron
    /// expression is reported as not due: an always-due fallback would mint a
    /// card on every read.
    pub fn recurring_is_due(
        def: &crate::domain::RecurringCardDef,
        now: chrono::DateTime<chrono::Utc>,
    ) -> (bool, String) {
        let kind = trigger_text(&def.trigger, "schedule_type")
            .or_else(|| trigger_text(&def.trigger, "kind"))
            .unwrap_or("interval");
        let last = def
            .last_instantiated
            .clone()
            .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string());
        let last_stamp = chrono::DateTime::parse_from_rfc3339(&last)
            .map(|stamp| stamp.with_timezone(&chrono::Utc))
            .unwrap_or(now);
        match kind {
            "interval" => {
                let seconds = trigger_u64(&def.trigger, "every_seconds")
                    .or_else(|| trigger_u64(&def.trigger, "interval_seconds"))
                    .unwrap_or(0);
                if seconds == 0 {
                    return (false, "interval trigger has no every_seconds".into());
                }
                (
                    now.timestamp() - last_stamp.timestamp() >= seconds as i64,
                    format!("every {seconds}s, last card {last}"),
                )
            }
            "daily" => {
                let last_day = last_stamp.format("%Y-%m-%d").to_string();
                let today = now.format("%Y-%m-%d").to_string();
                (last_day != today, format!("daily, last card {last}"))
            }
            "cron" => {
                let Some(expression) = cron_expression(&def.trigger) else {
                    return (
                        false,
                        "cron trigger has no expression (expected `cron` or `spec.cron`)".into(),
                    );
                };
                match CronSpec::parse(&expression) {
                    Ok(spec) => match spec.next_after(last_stamp) {
                        Some(next) => (
                            next <= now,
                            format!("cron '{expression}', next {next}, last card {last}"),
                        ),
                        None => (
                            false,
                            format!("cron '{expression}' has no occurrence after {last}"),
                        ),
                    },
                    Err(error) => (
                        false,
                        format!("invalid cron expression '{expression}': {error}"),
                    ),
                }
            }
            other => (false, format!("unknown trigger kind '{other}'")),
        }
    }

    pub async fn instantiate_recurring(
        &self,
        board_id: &str,
        def_id: &str,
        actor: &str,
    ) -> Result<KanbanCard> {
        let defs = self.repository.list_recurring(board_id).await?;
        let def =
            defs.iter()
                .find(|def| def.id == def_id)
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "RecurringCardDef",
                    id: def_id.to_string(),
                })?;
        let (due, reason) = Self::recurring_is_due(def, chrono::Utc::now());
        if !due {
            return Err(PhoenixError::Invalid(format!(
                "recurring card '{}' is not due yet ({reason})",
                def.title
            )));
        }
        let status = CardStatus::parse(&def.status);
        let card = self
            .create_card(
                board_id,
                &def.title,
                def.description.clone(),
                Some(status),
                def.assignee.clone(),
                def.priority.as_deref().map(CardPriority::parse),
                actor,
            )
            .await?;

        let updated = defs
            .iter()
            .map(|def| {
                if def.id == def_id {
                    let mut stamped = def.clone();
                    stamped.last_instantiated = Some(chrono::Utc::now().to_rfc3339());
                    stamped
                } else {
                    def.clone()
                }
            })
            .collect::<Vec<_>>();
        if let Err(error) = self.repository.save_recurring(board_id, &updated).await {
            // The card exists but the definition was not stamped: keeping both
            // would mint a second card on the next instantiate, so the card is
            // rolled back and the storage error is still reported.
            if let Err(cleanup) = self.repository.delete_card(&card.id).await {
                tracing::warn!(%cleanup, card = %card.id, "kanban could not roll back an unstamped recurring card");
            }
            return Err(error);
        }
        Ok(card)
    }

    pub async fn record_snapshot(&self, board_id: &str) {
        let counts = match self.repository.get_board(board_id).await {
            Ok(board) => {
                let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
                for card in &board.cards {
                    *counts.entry(card.status.as_str().to_string()).or_default() += 1;
                }
                counts
            }
            Err(_) => return,
        };
        let snapshot = crate::domain::MetricsSnapshot {
            id: format!("snap-{}", uuid::Uuid::new_v4()),
            board_id: board_id.to_string(),
            taken_at: Utc::now(),
            counts,
        };
        if let Err(error) = self
            .repository
            .record_metrics_snapshot(board_id, &snapshot)
            .await
        {
            tracing::warn!(%error, board = board_id, "kanban metrics snapshot failed");
        }
    }
}

/// Read a trigger setting from the trigger object or its nested `spec`.
fn trigger_value<'a>(trigger: &'a Value, key: &str) -> Option<&'a Value> {
    trigger
        .get(key)
        .or_else(|| trigger.get("spec").and_then(|spec| spec.get(key)))
}

fn trigger_text<'a>(trigger: &'a Value, key: &str) -> Option<&'a str> {
    trigger_value(trigger, key).and_then(Value::as_str)
}

fn trigger_u64(trigger: &Value, key: &str) -> Option<u64> {
    trigger_value(trigger, key).and_then(Value::as_u64)
}

/// The cron expression of a trigger, accepting the flat and `spec` shapes.
fn cron_expression(trigger: &Value) -> Option<String> {
    ["cron", "expression", "schedule"]
        .iter()
        .find_map(|key| trigger_text(trigger, key))
        .map(str::to_string)
        .or_else(|| match trigger.get("spec") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        })
}

/// One cron field as a bit set over its values.
#[derive(Debug, Clone, Copy, Default)]
struct CronField {
    bits: u64,
    /// Whether the field restricts the schedule (`*` and `?` do not).
    restricted: bool,
}

impl CronField {
    fn contains(&self, value: u32) -> bool {
        value < u64::BITS && self.bits & (1u64 << value) != 0
    }
}

const MONTH_NAMES: &[&str] = &[
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAY_NAMES: &[&str] = &["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// A parsed five-field cron expression, evaluated in UTC.
///
/// Each field accepts `*`, `?` (an alias for `*`), comma lists, single values,
/// `a-b` ranges and a `/step` suffix (`*/15`, `0-30/10`, `5/20`); month and
/// weekday names are accepted. The fields are minute, hour, day-of-month,
/// month and day-of-week (0 or 7 is Sunday). Seconds and years are not
/// supported, and there is no timezone: the trigger carries none, so every
/// field is read in UTC.
#[derive(Debug, Clone)]
struct CronSpec {
    minutes: CronField,
    hours: CronField,
    days_of_month: CronField,
    months: CronField,
    days_of_week: CronField,
}

impl CronSpec {
    /// How many days the next-occurrence search may walk before giving up.
    /// A cron day pattern repeats within 28 years (Feb 29 on a given
    /// weekday), so 40 years cannot miss a reachable occurrence.
    const LOOKAHEAD_DAYS: u32 = 366 * 40;

    fn parse(expression: &str) -> std::result::Result<Self, String> {
        let fields: Vec<&str> = expression.split_whitespace().collect();
        let field_count = fields.len();
        let [minute, hour, day_of_month, month, day_of_week] = fields.as_slice() else {
            return Err(format!(
                "expected five fields (minute hour day month weekday), found {field_count}"
            ));
        };
        let mut days_of_week = Self::field(day_of_week, 0, 7, WEEKDAY_NAMES)?;
        // 7 is the other spelling of Sunday.
        if days_of_week.bits & (1u64 << 7) != 0 {
            days_of_week.bits |= 1;
            days_of_week.bits &= !(1u64 << 7);
        }
        Ok(Self {
            minutes: Self::field(minute, 0, 59, &[])?,
            hours: Self::field(hour, 0, 23, &[])?,
            days_of_month: Self::field(day_of_month, 1, 31, &[])?,
            months: Self::field(month, 1, 12, MONTH_NAMES)?,
            days_of_week,
        })
    }

    fn field(
        spec: &str,
        min: u32,
        max: u32,
        names: &[&str],
    ) -> std::result::Result<CronField, String> {
        if spec.is_empty() {
            return Err("an empty field".into());
        }
        let mut field = CronField {
            bits: 0,
            restricted: spec != "*" && spec != "?",
        };
        for item in spec.split(',') {
            let item = item.trim();
            if item.is_empty() {
                return Err(format!("empty list item in '{spec}'"));
            }
            let (range, step) = match item.split_once('/') {
                Some((range, step)) => {
                    let step: u32 = step
                        .trim()
                        .parse()
                        .map_err(|_| format!("'{step}' is not a step in '{item}'"))?;
                    if step == 0 {
                        return Err(format!("step 0 in '{item}'"));
                    }
                    (range, step)
                }
                None => (item, 1),
            };
            let (start, end) = if range == "*" || range == "?" {
                (min, max)
            } else if let Some((from, to)) = range.split_once('-') {
                let from = Self::value(from, min, max, names)?;
                let to = Self::value(to, min, max, names)?;
                if from > to {
                    return Err(format!("'{item}' is an inverted range"));
                }
                (from, to)
            } else {
                let value = Self::value(range, min, max, names)?;
                if step == 1 {
                    (value, value)
                } else {
                    (value, max)
                }
            };
            let mut current = start;
            while current <= end {
                field.bits |= 1u64 << current;
                current = current.saturating_add(step);
            }
        }
        if field.bits == 0 {
            return Err(format!("'{spec}' selects no value"));
        }
        Ok(field)
    }

    fn value(spec: &str, min: u32, max: u32, names: &[&str]) -> std::result::Result<u32, String> {
        let trimmed = spec.trim();
        if let Ok(value) = trimmed.parse::<u32>() {
            if value < min || value > max {
                return Err(format!("{value} is outside {min}-{max}"));
            }
            return Ok(value);
        }
        let lowered = trimmed.to_ascii_lowercase();
        for (offset, name) in names.iter().enumerate() {
            if lowered.starts_with(name) {
                if let Ok(offset) = u32::try_from(offset) {
                    return Ok(min + offset);
                }
            }
        }
        Err(format!(
            "'{trimmed}' is not a value between {min} and {max}"
        ))
    }

    fn day_matches(&self, day: chrono::NaiveDate) -> bool {
        use chrono::Datelike;
        if !self.months.contains(day.month()) {
            return false;
        }
        let day_of_month = self.days_of_month.contains(day.day());
        let day_of_week = self
            .days_of_week
            .contains(day.weekday().num_days_from_sunday());
        match (self.days_of_month.restricted, self.days_of_week.restricted) {
            (false, false) => true,
            (true, false) => day_of_month,
            (false, true) => day_of_week,
            // The classic cron rule: two restricted day fields are a union.
            (true, true) => day_of_month || day_of_week,
        }
    }

    /// The first occurrence strictly after `after`.
    fn next_after(
        &self,
        after: chrono::DateTime<chrono::Utc>,
    ) -> Option<chrono::DateTime<chrono::Utc>> {
        use chrono::Timelike;
        let start = after
            .with_second(0)?
            .with_nanosecond(0)?
            .checked_add_signed(chrono::Duration::minutes(1))?;
        let start_day = start.date_naive();
        let mut day = start_day;
        for _ in 0..Self::LOOKAHEAD_DAYS {
            if self.day_matches(day) {
                let first_hour = if day == start_day { start.hour() } else { 0 };
                for hour in first_hour..24 {
                    let first_minute = if day == start_day && hour == start.hour() {
                        start.minute()
                    } else {
                        0
                    };
                    for minute in first_minute..60 {
                        if self.hours.contains(hour) && self.minutes.contains(minute) {
                            return day
                                .and_hms_opt(hour, minute, 0)
                                .map(|naive| naive.and_utc());
                        }
                    }
                }
            }
            day = day.succ_opt()?;
        }
        None
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use crate::domain::KanbanBoard;
    use async_trait::async_trait;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeRepo {
        cards: Mutex<HashMap<String, KanbanCard>>,
        events: Mutex<Vec<BoardEvent>>,
        wip: Mutex<std::collections::BTreeMap<String, usize>>,
    }

    #[async_trait]
    impl KanbanRepository for FakeRepo {
        async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
            let mut board = KanbanBoard::new(board_id, board_id);
            board.cards = self.cards.lock().unwrap().values().cloned().collect();
            Ok(board)
        }
        async fn list_cards(
            &self,
            _board_id: &str,
            _status: Option<&str>,
            _assignee: Option<&str>,
        ) -> Result<Vec<KanbanCard>> {
            Ok(self.cards.lock().unwrap().values().cloned().collect())
        }
        async fn get_card(&self, card_id: &str) -> Result<Option<KanbanCard>> {
            Ok(self.cards.lock().unwrap().get(card_id).cloned())
        }
        async fn save_card(&self, _board_id: &str, card: &KanbanCard) -> Result<()> {
            self.cards
                .lock()
                .unwrap()
                .insert(card.id.clone(), card.clone());
            Ok(())
        }
        async fn save_card_if_unchanged(
            &self,
            _board_id: &str,
            card: &KanbanCard,
            expected_updated_at: chrono::DateTime<chrono::Utc>,
        ) -> Result<bool> {
            let mut cards = self.cards.lock().unwrap();
            match cards.get(&card.id) {
                Some(current) if current.updated_at == expected_updated_at => {
                    cards.insert(card.id.clone(), card.clone());
                    Ok(true)
                }
                _ => Ok(false),
            }
        }
        async fn delete_card(&self, card_id: &str) -> Result<()> {
            self.cards.lock().unwrap().remove(card_id);
            Ok(())
        }
        async fn log_event(&self, event: &BoardEvent) -> Result<()> {
            self.events.lock().unwrap().push(event.clone());
            Ok(())
        }
        async fn list_events(&self, _limit: usize) -> Result<Vec<BoardEvent>> {
            Ok(self.events.lock().unwrap().clone())
        }
        async fn wip_limits(
            &self,
            _board_id: &str,
        ) -> Result<std::collections::BTreeMap<String, usize>> {
            Ok(self.wip.lock().unwrap().clone())
        }
        async fn save_wip_limits(
            &self,
            _board_id: &str,
            limits: &std::collections::BTreeMap<String, usize>,
        ) -> Result<()> {
            *self.wip.lock().unwrap() = limits.clone();
            Ok(())
        }
    }

    /// Simulated `project_id -> company_id` lookup. A missing key means an
    /// unknown project, mirroring the real repository's `Ok(None)`.
    fn resolver(projects: &[(&str, Option<&str>)]) -> ProjectCompanyResolver {
        let owned: HashMap<String, Option<String>> = projects
            .iter()
            .map(|(project, company)| (project.to_string(), company.map(str::to_string)))
            .collect();
        Arc::new(move |id: &str| {
            let owned = owned.clone();
            let id = id.to_string();
            Box::pin(async move { owned.get(&id).cloned() })
        })
    }

    fn service(projects: &[(&str, Option<&str>)]) -> (KanbanService, Arc<FakeRepo>) {
        let repo = Arc::new(FakeRepo::default());
        let service =
            KanbanService::new(repo.clone()).with_project_company_resolver(resolver(projects));
        (service, repo)
    }

    #[tokio::test]
    async fn creating_with_company_project_auto_selects_company() {
        let (service, _) = service(&[("p1", Some("c1"))]);
        let card = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft::default(),
                CardScope {
                    project_id: Some("p1".into()),
                    project_name: Some("Project 1".into()),
                    company_id: None,
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(card.project_id.as_deref(), Some("p1"));
        assert_eq!(card.company_id.as_deref(), Some("c1"));
    }

    #[tokio::test]
    async fn creating_with_standalone_project_leaves_company_empty() {
        let (service, _) = service(&[("p2", None)]);
        let card = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft::default(),
                CardScope {
                    project_id: Some("p2".into()),
                    project_name: None,
                    company_id: None,
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(card.project_id.as_deref(), Some("p2"));
        assert_eq!(card.company_id, None);
    }

    #[tokio::test]
    async fn selecting_project_overrides_a_conflicting_client_company() {
        let (service, _) = service(&[("p1", Some("c1"))]);
        let created = service
            .create_card("default", "Task", None, None, None, None, "operator")
            .await
            .unwrap();
        let updated = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    project_id: Some(Some("p1".into())),
                    company_id: Some(Some("wrong-company".into())),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(updated.project_id.as_deref(), Some("p1"));
        assert_eq!(updated.company_id.as_deref(), Some("c1"), "project wins");
    }

    #[tokio::test]
    async fn clearing_project_also_clears_company() {
        let (service, _) = service(&[("p1", Some("c1"))]);
        let created = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft::default(),
                CardScope {
                    project_id: Some("p1".into()),
                    project_name: Some("Project 1".into()),
                    company_id: None,
                },
                "operator",
            )
            .await
            .unwrap();
        let updated = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    project_id: Some(None),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(updated.project_id, None);
        assert_eq!(updated.project_name, None);
        assert_eq!(updated.company_id, None);
    }

    #[tokio::test]
    async fn changing_company_clears_an_incompatible_project() {
        let (service, _) = service(&[("p1", Some("c1"))]);
        let created = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft::default(),
                CardScope {
                    project_id: Some("p1".into()),
                    project_name: None,
                    company_id: None,
                },
                "operator",
            )
            .await
            .unwrap();
        let updated = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    company_id: Some(Some("c2".into())),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(updated.company_id.as_deref(), Some("c2"));
        assert_eq!(updated.project_id, None, "p1 belongs to c1, not c2");
    }

    #[tokio::test]
    async fn clearing_company_keeps_a_standalone_project() {
        let (service, _) = service(&[("p2", None)]);
        let created = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft::default(),
                CardScope {
                    project_id: Some("p2".into()),
                    project_name: None,
                    company_id: None,
                },
                "operator",
            )
            .await
            .unwrap();
        let updated = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    company_id: Some(None),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(updated.company_id, None);
        assert_eq!(updated.project_id.as_deref(), Some("p2"));
    }

    #[test]
    fn patch_scope_fields_are_three_state() {
        let patch: CardPatch =
            serde_json::from_str(r#"{"project_id":null,"company_id":"c1"}"#).unwrap();
        assert_eq!(patch.project_id, Some(None));
        assert_eq!(patch.company_id, Some(Some("c1".into())));

        let patch: CardPatch = serde_json::from_str(r#"{"title":"T"}"#).unwrap();
        assert_eq!(patch.project_id, None);
        assert_eq!(patch.company_id, None);
    }

    #[test]
    fn patch_assignee_and_estimate_are_three_state() {
        let patch: CardPatch =
            serde_json::from_str(r#"{"assignee":null,"estimate_hours":null}"#).unwrap();
        assert_eq!(patch.assignee, Some(None));
        assert_eq!(patch.estimate_hours, Some(None));

        let patch: CardPatch =
            serde_json::from_str(r#"{"assignee":"agent-1","estimate_hours":2.5}"#).unwrap();
        assert_eq!(patch.assignee, Some(Some("agent-1".into())));
        assert_eq!(patch.estimate_hours, Some(Some(2.5)));

        let patch: CardPatch = serde_json::from_str(r#"{"title":"T"}"#).unwrap();
        assert_eq!(patch.assignee, None, "an absent field stays unchanged");
        assert_eq!(
            patch.estimate_hours, None,
            "an absent field stays unchanged"
        );
    }

    #[tokio::test]
    async fn clearing_assignee_and_estimate_persists() {
        let (service, _) = service(&[]);
        let created = service
            .create_card(
                "default",
                "Task",
                None,
                None,
                Some("agent-1".into()),
                None,
                "operator",
            )
            .await
            .unwrap();
        let estimated = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    estimate_hours: Some(Some(3.5)),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(estimated.assignee.as_deref(), Some("agent-1"));
        assert_eq!(estimated.estimate_hours, Some(3.5));

        let cleared = service
            .update_card(
                "default",
                &created.id,
                CardPatch {
                    assignee: Some(None),
                    estimate_hours: Some(None),
                    ..CardPatch::default()
                },
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(cleared.assignee, None);
        assert_eq!(cleared.estimate_hours, None);

        let reloaded = service.get_card(&created.id).await.unwrap();
        assert_eq!(
            reloaded.assignee, None,
            "the clear must be stored, not local"
        );
        assert_eq!(reloaded.estimate_hours, None);
    }

    #[tokio::test]
    async fn listing_cards_backfills_company_from_project() {
        let (service, repo) = service(&[("p1", Some("c1"))]);
        let created = service
            .create_card("default", "Legacy", None, None, None, None, "operator")
            .await
            .unwrap();
        // Simulate a card stored before the scope feature: project set,
        // company absent.
        let mut legacy = created.clone();
        legacy.project_id = Some("p1".into());
        legacy.company_id = None;
        repo.cards.lock().unwrap().insert(legacy.id.clone(), legacy);

        let cards = service.list_cards("default", None, None).await.unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].company_id.as_deref(), Some("c1"));
        assert_eq!(
            repo.cards
                .lock()
                .unwrap()
                .get(&created.id)
                .unwrap()
                .company_id
                .as_deref(),
            Some("c1"),
            "backfill must be persisted, not just returned"
        );
    }

    // ---- W2 equivalence tests: the default policy profile is a no-op -------

    #[tokio::test]
    async fn default_hooks_keep_canonical_create_without_wip_enforcement() {
        let repo = Arc::new(FakeRepo::default());
        repo.save_wip_limits(
            "default",
            &std::collections::BTreeMap::from([("backlog".to_string(), 0usize)]),
        )
        .await
        .unwrap();
        let service =
            KanbanService::new(repo.clone()).with_policy_hooks(StorePolicyHooks::default());
        assert_eq!(service.policy_hooks(), &StorePolicyHooks::default());

        service
            .create_card("default", "Task", None, None, None, None, "operator")
            .await
            .expect("the canonical profile never enforces WIP on create");
        let events = repo.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "card_created");
    }

    #[tokio::test]
    async fn default_hooks_keep_canonical_dependency_gate_and_missing_dep_satisfied() {
        let repo = Arc::new(FakeRepo::default());
        let mut card = KanbanCard::new("card-test", "Card", CardStatus::Backlog);
        card.dependencies = vec!["card-missing".to_string()];
        repo.cards
            .lock()
            .unwrap()
            .insert(card.id.clone(), card.clone());
        let service =
            KanbanService::new(repo.clone()).with_policy_hooks(StorePolicyHooks::default());

        let moved = service
            .move_card("default", "card-test", CardStatus::Review, None, "operator")
            .await
            .expect("a missing dependency is satisfied canonically");
        assert_eq!(moved.status, CardStatus::Review);
        let events = repo.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "card_moved");
    }

    #[tokio::test]
    async fn default_hooks_still_block_an_open_dependency_in_the_four_statuses() {
        let repo = Arc::new(FakeRepo::default());
        let mut blocker = KanbanCard::new("card-blocker", "Blocker", CardStatus::Todo);
        let mut card = KanbanCard::new("card-test", "Card", CardStatus::Backlog);
        card.dependencies = vec![blocker.id.clone()];
        {
            let mut cards = repo.cards.lock().unwrap();
            cards.insert(blocker.id.clone(), blocker.clone());
            cards.insert(card.id.clone(), card.clone());
        }
        let service =
            KanbanService::new(repo.clone()).with_policy_hooks(StorePolicyHooks::default());

        assert!(
            service
                .move_card("default", "card-test", CardStatus::Todo, None, "operator")
                .await
                .is_ok(),
            "Todo is outside the canonical four-status gate"
        );
        blocker.status = CardStatus::InProgress;
        repo.cards
            .lock()
            .unwrap()
            .insert(blocker.id.clone(), blocker.clone());
        assert!(
            service
                .move_card("default", "card-test", CardStatus::Review, None, "operator")
                .await
                .is_err(),
            "an open dependency still blocks Review"
        );
    }

    #[tokio::test]
    async fn default_hooks_read_legacy_card_ids_verbatim() {
        let repo = Arc::new(FakeRepo::default());
        repo.cards.lock().unwrap().insert(
            "card-7".to_string(),
            KanbanCard::new("card-7", "Legacy", CardStatus::Backlog),
        );
        let service = KanbanService::new(repo).with_policy_hooks(StorePolicyHooks::default());
        assert_eq!(service.get_card("card-7").await.unwrap().id, "card-7");
    }

    #[tokio::test]
    async fn workspace_compatible_hooks_are_opt_in_only() {
        let repo = Arc::new(FakeRepo::default());
        repo.save_wip_limits(
            "default",
            &std::collections::BTreeMap::from([("backlog".to_string(), 1usize)]),
        )
        .await
        .unwrap();
        let canonical = KanbanService::new(repo.clone());
        assert!(canonical
            .create_card("default", "First", None, None, None, None, "operator")
            .await
            .is_ok());
        let workspace =
            KanbanService::new(repo).with_policy_hooks(StorePolicyHooks::workspace_compatible());
        assert!(
            workspace
                .create_card("default", "Second", None, None, None, None, "operator")
                .await
                .is_err(),
            "the opt-in profile enforces the configured WIP limit"
        );
    }

    #[tokio::test]
    async fn a_checked_move_has_one_winner_and_an_explicit_conflict() {
        let (service, _) = service(&[]);
        let created = service
            .create_card("default", "Task", None, None, None, None, "operator")
            .await
            .unwrap();
        let version = created.updated_at;

        service
            .move_card_checked(
                "default",
                &created.id,
                CardStatus::InProgress,
                version,
                None,
                "operator",
            )
            .await
            .expect("the first move wins");

        let conflict = service
            .move_card_checked(
                "default",
                &created.id,
                CardStatus::Done,
                version,
                None,
                "operator",
            )
            .await
            .expect_err("the second move carries a stale version");
        assert!(matches!(conflict, PhoenixError::Conflict(_)), "{conflict}");

        let persisted = service.get_card(&created.id).await.unwrap();
        assert_eq!(persisted.status, CardStatus::InProgress);
    }

    #[tokio::test]
    async fn an_explicit_card_id_is_honoured_on_create() {
        let (service, _) = service(&[]);
        let card = service
            .create_card_scoped(
                "default",
                "Task",
                CardDraft {
                    id: Some("task-owned-id".into()),
                    ..CardDraft::default()
                },
                CardScope::default(),
                "operator",
            )
            .await
            .unwrap();
        assert_eq!(card.id, "task-owned-id");
        assert_eq!(service.get_card("task-owned-id").await.unwrap().id, card.id);
    }

    #[tokio::test]
    async fn deleting_a_missing_card_is_a_not_found() {
        let (service, _) = service(&[]);
        let error = service
            .delete_card("card-missing", "operator")
            .await
            .expect_err("a missing card is not a successful delete");
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");
    }
}

#[cfg(test)]
mod recurring_tests {
    use super::*;
    use crate::domain::RecurringCardDef;
    use serde_json::json;

    fn definition(trigger: Value, last: Option<&str>) -> RecurringCardDef {
        RecurringCardDef {
            id: "rec-1".into(),
            board_id: "default".into(),
            title: "Standup".into(),
            description: None,
            status: "todo".into(),
            priority: None,
            assignee: None,
            trigger,
            last_instantiated: last.map(str::to_string),
            created_by: "operator".into(),
        }
    }

    fn at(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .with_timezone(&chrono::Utc)
    }

    #[test]
    fn cron_due_waits_for_the_next_occurrence_not_the_next_day() {
        let def = definition(
            json!({"schedule_type": "cron", "cron": "0 9 * * *"}),
            Some("2026-12-17T12:00:00Z"),
        );
        // The calendar day changed, but today's 09:00 has not come yet.
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T08:00:00Z"));
        assert!(!due, "{reason}");
    }

    #[test]
    fn cron_due_fires_at_the_scheduled_minute() {
        let def = definition(
            json!({"schedule_type": "cron", "spec": {"cron": "0 9 * * *"}}),
            Some("2026-12-17T09:00:00Z"),
        );
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T09:00:00Z"));
        assert!(due, "{reason}");
    }

    #[test]
    fn cron_due_rejects_an_invalid_expression() {
        let def = definition(json!({"schedule_type": "cron", "cron": "not a cron"}), None);
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T09:00:00Z"));
        assert!(!due, "an unparseable expression is never due: {reason}");
        assert!(reason.contains("invalid cron"), "{reason}");
    }

    #[test]
    fn cron_due_supports_weekdays_and_steps() {
        // 2026-12-18 is a Friday.
        let def = definition(
            json!({"schedule_type": "cron", "cron": "*/15 * * * MON-FRI"}),
            Some("2026-12-18T10:00:00Z"),
        );
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T10:07:00Z"));
        assert!(!due, "{reason}");
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T10:15:00Z"));
        assert!(due, "{reason}");
    }

    #[test]
    fn interval_reads_the_nested_spec() {
        let def = definition(
            json!({"schedule_type": "interval", "spec": {"every_seconds": 60}}),
            Some("2026-12-18T10:00:00Z"),
        );
        let (due, reason) = KanbanService::recurring_is_due(&def, at("2026-12-18T10:01:00Z"));
        assert!(due, "{reason}");
    }

    #[derive(Default)]
    struct RecurringRepo {
        defs: std::sync::Mutex<Vec<RecurringCardDef>>,
    }

    #[async_trait::async_trait]
    impl KanbanRepository for RecurringRepo {
        async fn get_board(&self, board_id: &str) -> Result<KanbanBoard> {
            Ok(KanbanBoard::new(board_id, board_id))
        }
        async fn list_cards(
            &self,
            _board_id: &str,
            _status: Option<&str>,
            _assignee: Option<&str>,
        ) -> Result<Vec<KanbanCard>> {
            Ok(Vec::new())
        }
        async fn get_card(&self, _card_id: &str) -> Result<Option<KanbanCard>> {
            Ok(None)
        }
        async fn save_card(&self, _board_id: &str, _card: &KanbanCard) -> Result<()> {
            Ok(())
        }
        async fn delete_card(&self, _card_id: &str) -> Result<()> {
            Ok(())
        }
        async fn log_event(&self, _event: &BoardEvent) -> Result<()> {
            Ok(())
        }
        async fn list_events(&self, _limit: usize) -> Result<Vec<BoardEvent>> {
            Ok(Vec::new())
        }
        async fn list_recurring(&self, _board_id: &str) -> Result<Vec<RecurringCardDef>> {
            Ok(self.defs.lock().unwrap().clone())
        }
        async fn save_recurring(&self, _board_id: &str, defs: &[RecurringCardDef]) -> Result<()> {
            *self.defs.lock().unwrap() = defs.to_vec();
            Ok(())
        }
    }

    #[tokio::test]
    async fn deleting_a_missing_recurring_definition_is_a_not_found() {
        let service = KanbanService::new(Arc::new(RecurringRepo::default()));
        let error = service
            .delete_recurring_definition("default", "rec-missing", "operator")
            .await
            .expect_err("a missing recurring definition is not a successful delete");
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");
    }

    #[tokio::test]
    async fn deleting_an_existing_recurring_definition_removes_only_it() {
        let service = KanbanService::new(Arc::new(RecurringRepo::default()));
        let kept = definition(json!({"every_seconds": 60}), None);
        let doomed = RecurringCardDef {
            id: "rec-2".into(),
            ..definition(json!({"every_seconds": 60}), None)
        };
        service
            .set_recurring_definitions("default", vec![kept.clone(), doomed], "operator")
            .await
            .unwrap();
        let removed = service
            .delete_recurring_definition("default", "rec-2", "operator")
            .await
            .unwrap();
        assert_eq!(removed.id, "rec-2");
        let remaining = service.recurring_definitions("default").await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, kept.id);
    }
}
