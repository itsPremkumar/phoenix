//! Ingress for project-room system events.
//!
//! The project and kanban services own real domain events (a card moved, a
//! conversation started, the crew changed). This module is the one documented
//! way for them to mirror such an event into the project's room as a system
//! entry, without inventing a second event source: it reads and writes only
//! the existing group graph (rooms, events and messages).
//!
//! Idempotency is structural, not just a check: the event id and the system
//! message id are derived from `(project id, event key)`, and the group graph
//! upserts by id. A replay therefore lands on the same rows even if the
//! dedupe scan raced or the room outgrew the scan window. The scan below is
//! the fast path that reports [`ProjectRoomEventOutcome::Duplicate`].
//!
//! Callers in other crates are intentionally not wired here; see the module's
//! call-site notes in the task handoff.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{GroupEventRow, GroupGraphRepository, GroupMessageRow, GroupRow};
use serde_json::{json, Value};

/// How many recent events the duplicate scan reads. The structural id
/// dedupe above still holds beyond this window.
pub const PROJECT_ROOM_EVENT_SCAN_LIMIT: usize = 10_000;

/// Actor recorded for an entry the caller did not attribute.
pub const SYSTEM_ACTOR: &str = "system";

/// Longest system entry content, in characters.
pub const MAX_SYSTEM_ENTRY_CHARS: usize = 2_000;

/// One project-room event to mirror.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRoomEvent {
    /// Owner of the room; a room owned by someone else is never touched.
    pub owner: String,
    /// Project the room belongs to.
    pub project_id: String,
    /// Stable key of the logical event. A replay carries the same key.
    pub event_key: String,
    /// Machine kind, e.g. `card.moved` or `conversation.started`.
    pub kind: String,
    /// One human-readable line for the room.
    pub summary: String,
    /// Who caused it. `None` records [`SYSTEM_ACTOR`].
    pub actor: Option<String>,
    /// Extra structured detail stored on the event.
    pub payload: Value,
}

impl ProjectRoomEvent {
    pub fn new(
        owner: impl Into<String>,
        project_id: impl Into<String>,
        event_key: impl Into<String>,
        kind: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            owner: owner.into(),
            project_id: project_id.into(),
            event_key: event_key.into(),
            kind: kind.into(),
            summary: summary.into(),
            actor: None,
            payload: Value::Null,
        }
    }

    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }

    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = payload;
        self
    }

    fn actor_name(&self) -> &str {
        self.actor
            .as_deref()
            .map(str::trim)
            .filter(|actor| !actor.is_empty())
            .unwrap_or(SYSTEM_ACTOR)
    }

    fn validate(&self) -> Result<()> {
        for (field, value) in [
            ("owner", self.owner.as_str()),
            ("project_id", self.project_id.as_str()),
            ("event_key", self.event_key.as_str()),
            ("kind", self.kind.as_str()),
            ("summary", self.summary.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(PhoenixError::Invalid(format!(
                    "project room event is missing `{field}`"
                )));
            }
        }
        Ok(())
    }
}

/// What one ingress attempt did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectRoomEventOutcome {
    Appended {
        room_id: String,
        event_id: String,
        message_id: String,
    },
    /// The event key was already mirrored in this room.
    Duplicate { room_id: String, event_id: String },
    /// The project has no room yet; the caller may log it and move on.
    NoRoom,
}

/// The narrow slice of the group graph the ingress needs.
///
/// Implemented for every [`GroupGraphRepository`], so a caller with an
/// owner-scoped group repository needs no adapter:
/// `ingress_project_room_event(state.groups().as_ref(), &event)`.
#[async_trait]
pub trait ProjectRoomEventStore: Send + Sync {
    async fn project_rooms(&self, project_id: &str) -> Result<Vec<GroupRow>>;
    async fn recent_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>>;
    async fn append_event(&self, event: &GroupEventRow) -> Result<i64>;
    async fn insert_message(&self, message: &GroupMessageRow) -> Result<()>;
}

#[async_trait]
impl<T: GroupGraphRepository + ?Sized> ProjectRoomEventStore for T {
    async fn project_rooms(&self, project_id: &str) -> Result<Vec<GroupRow>> {
        self.list_groups_by_project(project_id).await
    }

    async fn recent_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>> {
        self.list_group_events(group_id, limit).await
    }

    async fn append_event(&self, event: &GroupEventRow) -> Result<i64> {
        self.append_group_event(event).await
    }

    async fn insert_message(&self, message: &GroupMessageRow) -> Result<()> {
        self.insert_group_message(message).await
    }
}

/// Deterministic event id for `(project, event key)`.
pub fn project_room_event_id(event: &ProjectRoomEvent) -> String {
    deterministic_id(
        "gevt_",
        &format!(
            "project_room_event:{}:{}",
            event.project_id.trim(),
            event.event_key.trim()
        ),
    )
}

/// Deterministic system message id for `(project, event key)`.
pub fn project_room_message_id(event: &ProjectRoomEvent) -> String {
    deterministic_id(
        "gmsg_",
        &format!(
            "project_room_entry:{}:{}",
            event.project_id.trim(),
            event.event_key.trim()
        ),
    )
}

fn deterministic_id(prefix: &str, seed: &str) -> String {
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, seed.as_bytes());
    format!("{prefix}{}", id.simple())
}

/// Mirror one project event into the project room as a system entry.
///
/// The entry is a system message (`from_bot = "system"`, `kind =
/// "system_event"`) plus a group event carrying `event_key` in its payload.
/// The message is written before the event: a failure in between leaves the
/// deterministic message row behind, and a replay upserts it before appending
/// the event - never two entries.
pub async fn ingress_project_room_event(
    store: &dyn ProjectRoomEventStore,
    event: &ProjectRoomEvent,
) -> Result<ProjectRoomEventOutcome> {
    event.validate()?;
    let Some(room) = project_room(store, event).await? else {
        return Ok(ProjectRoomEventOutcome::NoRoom);
    };
    let event_id = project_room_event_id(event);
    if already_ingested(store, &room.id, &event_id, &event.event_key).await? {
        return Ok(ProjectRoomEventOutcome::Duplicate {
            room_id: room.id,
            event_id,
        });
    }
    let message = system_message(event, &room);
    store.insert_message(&message).await?;
    store
        .append_event(&event_row(event, &room, &event_id))
        .await?;
    crate::live_events::publish_group_message(&room, &message);
    Ok(ProjectRoomEventOutcome::Appended {
        room_id: room.id,
        event_id,
        message_id: message.id,
    })
}

/// The project's room: an active, owner-matching room linked to the project,
/// preferring the root room and then the oldest one.
async fn project_room(
    store: &dyn ProjectRoomEventStore,
    event: &ProjectRoomEvent,
) -> Result<Option<GroupRow>> {
    let mut rooms = store.project_rooms(&event.project_id).await?;
    rooms.retain(|room| room.project_id.as_deref() == Some(event.project_id.as_str()));
    rooms.retain(|room| room.archived_at.is_none() && room.state != "archived");
    rooms.retain(|room| {
        room.owner_id
            .as_deref()
            .is_none_or(|owner| owner == event.owner)
    });
    rooms.sort_by(|left, right| {
        (left.parent_id.is_some(), &left.created_at, &left.id).cmp(&(
            right.parent_id.is_some(),
            &right.created_at,
            &right.id,
        ))
    });
    Ok(rooms.into_iter().next())
}

async fn already_ingested(
    store: &dyn ProjectRoomEventStore,
    room_id: &str,
    event_id: &str,
    event_key: &str,
) -> Result<bool> {
    let events = store
        .recent_events(room_id, PROJECT_ROOM_EVENT_SCAN_LIMIT)
        .await?;
    Ok(events.iter().any(|existing| {
        existing.id == event_id
            || serde_json::from_str::<Value>(&existing.payload)
                .ok()
                .and_then(|payload| {
                    payload
                        .get("event_key")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .is_some_and(|key| key == event_key)
    }))
}

fn system_message(event: &ProjectRoomEvent, room: &GroupRow) -> GroupMessageRow {
    let content = format!(
        "[{}] {}",
        event.kind.trim(),
        clip(event.summary.trim(), MAX_SYSTEM_ENTRY_CHARS)
    );
    GroupMessageRow {
        id: project_room_message_id(event),
        group_id: room.id.clone(),
        from_bot: SYSTEM_ACTOR.into(),
        to_bot: None,
        kind: "system_event".into(),
        content,
        payload: json!({
            "system": true,
            "event_key": event.event_key,
            "event_kind": event.kind,
            "project_id": event.project_id,
            "actor": event.actor_name(),
            "detail": event.payload,
        })
        .to_string(),
        correlation_id: None,
        reply_to: None,
        status: "unread".into(),
        pinned: false,
        read_at: None,
        acked_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn event_row(event: &ProjectRoomEvent, room: &GroupRow, event_id: &str) -> GroupEventRow {
    GroupEventRow {
        id: event_id.to_owned(),
        group_id: room.id.clone(),
        seq: 0,
        kind: event.kind.clone(),
        actor: Some(event.actor_name().to_owned()),
        message: Some(clip(event.summary.trim(), MAX_SYSTEM_ENTRY_CHARS)),
        payload: json!({
            "event_key": event.event_key,
            "project_id": event.project_id,
            "source": "project_room_ingress",
            "detail": event.payload,
        })
        .to_string(),
        created_at: chrono::Utc::now().to_rfc3339(),
    }
}

fn clip(value: &str, max_chars: usize) -> String {
    value.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeStore {
        rooms: Vec<GroupRow>,
        events: Mutex<Vec<GroupEventRow>>,
        messages: Mutex<Vec<GroupMessageRow>>,
    }

    fn room(id: &str, project_id: Option<&str>, owner: Option<&str>) -> GroupRow {
        GroupRow {
            id: id.into(),
            name: format!("room-{id}"),
            parent_id: None,
            project_id: project_id.map(str::to_owned),
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: owner.map(str::to_owned),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    #[async_trait]
    impl ProjectRoomEventStore for FakeStore {
        async fn project_rooms(&self, _project_id: &str) -> Result<Vec<GroupRow>> {
            Ok(self.rooms.clone())
        }

        async fn recent_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>> {
            let events = self.events.lock().expect("events lock");
            Ok(events
                .iter()
                .filter(|event| event.group_id == group_id)
                .take(limit)
                .cloned()
                .collect())
        }

        async fn append_event(&self, event: &GroupEventRow) -> Result<i64> {
            let mut events = self.events.lock().expect("events lock");
            if let Some(existing) = events.iter_mut().find(|row| row.id == event.id) {
                *existing = event.clone();
            } else {
                events.push(event.clone());
            }
            Ok(0)
        }

        async fn insert_message(&self, message: &GroupMessageRow) -> Result<()> {
            let mut messages = self.messages.lock().expect("messages lock");
            if let Some(existing) = messages.iter_mut().find(|row| row.id == message.id) {
                *existing = message.clone();
            } else {
                messages.push(message.clone());
            }
            Ok(())
        }
    }

    fn event() -> ProjectRoomEvent {
        ProjectRoomEvent::new(
            "owner-1",
            "prj_1",
            "card:T-1:moved:ready->running",
            "card.moved",
            "Card T-1 moved from ready to running",
        )
        .with_actor("operator")
        .with_payload(json!({"card_id": "T-1"}))
    }

    #[tokio::test]
    async fn an_event_is_mirrored_once_and_replays_are_duplicates() {
        let store = FakeStore {
            rooms: vec![room("grp_project", Some("prj_1"), Some("owner-1"))],
            ..FakeStore::default()
        };
        let first = ingress_project_room_event(&store, &event())
            .await
            .expect("first ingress");
        assert!(matches!(first, ProjectRoomEventOutcome::Appended { .. }));
        let replay = ingress_project_room_event(&store, &event())
            .await
            .expect("replayed ingress");
        assert!(matches!(replay, ProjectRoomEventOutcome::Duplicate { .. }));
        assert_eq!(store.events.lock().expect("events lock").len(), 1);
        assert_eq!(store.messages.lock().expect("messages lock").len(), 1);
        let message = store.messages.lock().expect("messages lock")[0].clone();
        assert_eq!(message.from_bot, "system");
        assert_eq!(message.kind, "system_event");
        assert!(message.content.contains("Card T-1 moved"));
    }

    #[tokio::test]
    async fn a_different_event_key_appends_a_second_entry() {
        let store = FakeStore {
            rooms: vec![room("grp_project", Some("prj_1"), Some("owner-1"))],
            ..FakeStore::default()
        };
        ingress_project_room_event(&store, &event())
            .await
            .expect("first ingress");
        let other = ProjectRoomEvent::new(
            "owner-1",
            "prj_1",
            "conversation:thread_1:started",
            "conversation.started",
            "A project conversation started",
        );
        let outcome = ingress_project_room_event(&store, &other)
            .await
            .expect("second ingress");
        assert!(matches!(outcome, ProjectRoomEventOutcome::Appended { .. }));
        assert_eq!(store.events.lock().expect("events lock").len(), 2);
        assert_eq!(store.messages.lock().expect("messages lock").len(), 2);
    }

    #[tokio::test]
    async fn a_project_without_a_room_reports_no_room() {
        let store = FakeStore::default();
        let outcome = ingress_project_room_event(&store, &event())
            .await
            .expect("ingress");
        assert_eq!(outcome, ProjectRoomEventOutcome::NoRoom);
    }

    #[tokio::test]
    async fn a_room_of_another_owner_or_project_is_never_used() {
        let store = FakeStore {
            rooms: vec![
                room("grp_foreign", Some("prj_1"), Some("owner-2")),
                room("grp_other_project", Some("prj_2"), Some("owner-1")),
            ],
            ..FakeStore::default()
        };
        let outcome = ingress_project_room_event(&store, &event())
            .await
            .expect("ingress");
        assert_eq!(outcome, ProjectRoomEventOutcome::NoRoom);
    }

    #[tokio::test]
    async fn the_root_and_oldest_room_wins() {
        let mut child = room("grp_child", Some("prj_1"), Some("owner-1"));
        child.parent_id = Some("grp_root".into());
        child.created_at = "2025-01-01T00:00:00Z".into();
        let store = FakeStore {
            rooms: vec![child, room("grp_root", Some("prj_1"), Some("owner-1"))],
            ..FakeStore::default()
        };
        let outcome = ingress_project_room_event(&store, &event())
            .await
            .expect("ingress");
        match outcome {
            ProjectRoomEventOutcome::Appended { room_id, .. } => assert_eq!(room_id, "grp_root"),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_incomplete_event_is_rejected() {
        let store = FakeStore::default();
        let error = ingress_project_room_event(
            &store,
            &ProjectRoomEvent::new("owner-1", "prj_1", "", "card.moved", "moved"),
        )
        .await
        .expect_err("an empty event key must be rejected");
        assert!(matches!(error, PhoenixError::Invalid(_)), "{error}");
    }

    #[tokio::test]
    async fn an_ingested_entry_is_published_to_the_room_stream() {
        let store = FakeStore {
            rooms: vec![room("grp_project", Some("prj_1"), Some("owner-1"))],
            ..FakeStore::default()
        };
        let mut rx = crate::live_events::hub().subscribe();
        let outcome = ingress_project_room_event(&store, &event())
            .await
            .expect("ingress");
        let ProjectRoomEventOutcome::Appended { message_id, .. } = outcome else {
            panic!("expected an appended entry");
        };
        // Other tests publish on the same process hub; scan for this message.
        loop {
            match rx.try_recv() {
                Ok(value) if value["data"]["id"] == message_id.as_str() => {
                    assert_eq!(value["type"], "message");
                    assert_eq!(value["actor"], SYSTEM_ACTOR);
                    return;
                }
                Ok(_) => continue,
                Err(error) => panic!("the ingress entry was not published: {error}"),
            }
        }
    }

    #[test]
    fn ids_are_deterministic_and_distinct_per_event() {
        let first = event();
        assert_eq!(
            project_room_event_id(&first),
            project_room_event_id(&first.clone())
        );
        assert_eq!(
            project_room_message_id(&first),
            project_room_message_id(&first.clone())
        );
        assert_ne!(
            project_room_event_id(&first),
            project_room_event_id(&ProjectRoomEvent::new(
                "owner-1",
                "prj_1",
                "other",
                "card.moved",
                "moved"
            ))
        );
        assert_ne!(
            project_room_event_id(&first),
            project_room_message_id(&first)
        );
    }
}
