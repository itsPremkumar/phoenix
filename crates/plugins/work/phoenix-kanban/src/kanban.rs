//! The kanban board, as agent-callable tools.
//!
//! Hermes exposes the board to the agent itself: a worker marks its card done, asks for a
//! review, blocks for input, comments on the thread, attaches what it produced, and an
//! orchestrator lists and fans out the cards. Phoenix's board is the task table, so these
//! tools are a thin coordination layer over goals and tasks.
//!
//! Two rules are preserved:
//!
//! 1. A card is never *declared* complete by the board. Completion is the verified worker
//!    path (`complete_task_claim`), and the board only records what happened.
//! 2. Every state change is written with a reason, so the card's history explains itself.

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::PhoenixTool;
use phoenix_storage_surrealdb::{Store, TaskAttachmentRow, TaskCommentRow, TaskRow};
use serde_json::{json, Value};

/// Which board operation one tool instance performs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KanbanAction {
    List,
    Show,
    Create,
    Comment,
    Heartbeat,
    RequestReview,
    RequestChanges,
    Block,
    Unblock,
    Link,
    Attach,
    AttachUrl,
    Attachments,
}

impl KanbanAction {
    /// The tool name the model calls.
    pub fn name(self) -> &'static str {
        match self {
            KanbanAction::List => "kanban_list",
            KanbanAction::Show => "kanban_show",
            KanbanAction::Create => "kanban_create",
            KanbanAction::Comment => "kanban_comment",
            KanbanAction::Heartbeat => "kanban_heartbeat",
            KanbanAction::RequestReview => "kanban_request_review",
            KanbanAction::RequestChanges => "kanban_request_changes",
            KanbanAction::Block => "kanban_block",
            KanbanAction::Unblock => "kanban_unblock",
            KanbanAction::Link => "kanban_link",
            KanbanAction::Attach => "kanban_attach",
            KanbanAction::AttachUrl => "kanban_attach_url",
            KanbanAction::Attachments => "kanban_attachments",
        }
    }

    fn description(self) -> &'static str {
        match self {
            KanbanAction::List => {
                "List the cards on the board, optionally filtered by goal or state. A card is a task row."
            }
            KanbanAction::Show => {
                "Show one card with its description, acceptance, owner and history."
            }
            KanbanAction::Create => {
                "Create a card on a goal. The card starts pending and waits for a worker."
            }
            KanbanAction::Comment => "Add a comment to the thread of a card.",
            KanbanAction::Heartbeat => {
                "Record that work on a card is still in progress. Heartbeats are progress notes, \
                 not a completion."
            }
            KanbanAction::RequestReview => {
                "Hand a finished card to review with its result. The card moves to verifying; only \
                 the verifier decides whether it completes."
            }
            KanbanAction::RequestChanges => {
                "Send a reviewed card back for changes. The card returns to the worker."
            }
            KanbanAction::Block => "Block a card that cannot proceed, with the reason.",
            KanbanAction::Unblock => "Release a blocked card so it can be worked again.",
            KanbanAction::Link => "Record that one card depends on another.",
            KanbanAction::Attach => "Attach a workspace file to a card.",
            KanbanAction::AttachUrl => "Attach a URL to a card.",
            KanbanAction::Attachments => "List the attachments on a card.",
        }
    }

    /// The risk of the operation. Reading is safe; changing a card is a mutation.
    fn risk(self) -> RiskLevel {
        match self {
            KanbanAction::List | KanbanAction::Show | KanbanAction::Attachments => {
                RiskLevel::ReadOnly
            }
            _ => RiskLevel::Mutating,
        }
    }
}

/// The board, exposed to the agent as a set of tools.
pub struct KanbanTool {
    store: Store,
    action: KanbanAction,
}

impl KanbanTool {
    pub const ID: &'static str = "phoenix.kanban";

    /// One tool instance for one board operation.
    pub fn new(store: Store, action: KanbanAction) -> Self {
        Self { store, action }
    }

    /// Every board tool, in the order the model should see them.
    pub fn all(store: Store) -> Vec<Self> {
        [
            KanbanAction::List,
            KanbanAction::Show,
            KanbanAction::Create,
            KanbanAction::Comment,
            KanbanAction::Heartbeat,
            KanbanAction::RequestReview,
            KanbanAction::RequestChanges,
            KanbanAction::Block,
            KanbanAction::Unblock,
            KanbanAction::Link,
            KanbanAction::Attach,
            KanbanAction::AttachUrl,
            KanbanAction::Attachments,
        ]
        .into_iter()
        .map(|action| Self::new(store.clone(), action))
        .collect()
    }
}

fn spec(action: KanbanAction) -> ToolSpec {
    let (properties, required) = match action {
        KanbanAction::List => (
            json!({
                "goal": {"type": "string", "description": "Only cards on this goal"},
                "state": {"type": "string", "description": "Only cards in this state"},
                "limit": {"type": "integer", "description": "Maximum cards; defaults to 50"}
            }),
            vec![],
        ),
        KanbanAction::Show => (
            json!({
                "task_id": {"type": "string", "description": "The card to show"}
            }),
            vec!["task_id"],
        ),
        KanbanAction::Create => (
            json!({
                "goal_id": {"type": "string", "description": "The goal that owns the card"},
                "title": {"type": "string", "description": "What the card is for"},
                "description": {"type": "string", "description": "The card body"},
                "role": {"type": "string", "description": "The kind of worker the card needs"},
                "priority": {"type": "integer", "description": "Higher values are claimed first"},
                "acceptance": {"type": "string", "description": "The criterion the worker must measure"}
            }),
            vec!["goal_id", "title"],
        ),
        KanbanAction::Comment | KanbanAction::Heartbeat => (
            json!({
                "task_id": {"type": "string", "description": "The card"},
                "body": {"type": "string", "description": "What to record"},
                "author": {"type": "string", "description": "Who is writing; defaults to the agent"}
            }),
            vec!["task_id", "body"],
        ),
        KanbanAction::RequestReview => (
            json!({
                "task_id": {"type": "string", "description": "The finished card"},
                "result": {"type": "string", "description": "What the work produced"},
                "author": {"type": "string", "description": "Who is handing it over"}
            }),
            vec!["task_id", "result"],
        ),
        KanbanAction::RequestChanges => (
            json!({
                "task_id": {"type": "string", "description": "The card to send back"},
                "body": {"type": "string", "description": "What has to change"},
                "author": {"type": "string", "description": "Who is asking"}
            }),
            vec!["task_id", "body"],
        ),
        KanbanAction::Block => (
            json!({
                "task_id": {"type": "string", "description": "The card to block"},
                "body": {"type": "string", "description": "Why it cannot proceed"},
                "author": {"type": "string", "description": "Who is blocking it"}
            }),
            vec!["task_id", "body"],
        ),
        KanbanAction::Unblock => (
            json!({
                "task_id": {"type": "string", "description": "The blocked card"},
                "body": {"type": "string", "description": "What unblocked it"},
                "author": {"type": "string", "description": "Who is releasing it"}
            }),
            vec!["task_id", "body"],
        ),
        KanbanAction::Link => (
            json!({
                "task_id": {"type": "string", "description": "The card that waits"},
                "depends_on": {"type": "string", "description": "The card that must finish first"}
            }),
            vec!["task_id", "depends_on"],
        ),
        KanbanAction::Attach => (
            json!({
                "task_id": {"type": "string", "description": "The card"},
                "path": {"type": "string", "description": "The workspace-relative file to attach"},
                "note": {"type": "string", "description": "What the file is"}
            }),
            vec!["task_id", "path"],
        ),
        KanbanAction::AttachUrl => (
            json!({
                "task_id": {"type": "string", "description": "The card"},
                "url": {"type": "string", "description": "The URL to attach"},
                "note": {"type": "string", "description": "What the URL is"}
            }),
            vec!["task_id", "url"],
        ),
        KanbanAction::Attachments => (
            json!({
                "task_id": {"type": "string", "description": "The card"}
            }),
            vec!["task_id"],
        ),
    };
    ToolSpec::new(
        action.name(),
        action.description(),
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        }),
        action.risk(),
    )
    .with_timeout_ms(15_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["orchestration", "kanban"])
}

fn card_json(task: &TaskRow) -> Value {
    json!({
        "id": task.id,
        "goal_id": task.goal_id,
        "parent_id": task.parent_id,
        "title": task.title,
        "description": task.description,
        "role": task.role,
        "state": task.state,
        "priority": task.priority,
        "acceptance": task.acceptance,
        "result": task.result,
        "error": task.error,
        "attempts": task.attempts,
        "owner": task.owner_agent,
        "created_at": task.created_at,
        "updated_at": task.updated_at,
    })
}

fn comment_json(comment: &TaskCommentRow) -> Value {
    json!({
        "id": comment.id,
        "author": comment.author,
        "kind": comment.kind,
        "body": comment.body,
        "created_at": comment.created_at,
    })
}

fn attachment_json(attachment: &TaskAttachmentRow) -> Value {
    json!({
        "id": attachment.id,
        "kind": attachment.kind,
        "reference": attachment.reference,
        "note": attachment.note,
        "created_at": attachment.created_at,
    })
}

fn required_str<'a>(object: &'a Value, key: &str) -> Result<&'a str, ToolOutput> {
    match object.get(key).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ToolOutput::error(format!(
            "`{key}` must be a non-empty string"
        ))),
    }
}

fn optional_str<'a>(object: &'a Value, key: &str) -> Option<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

#[async_trait]
impl PhoenixTool for KanbanTool {
    fn plugin_id(&self) -> &str {
        Self::ID
    }

    fn spec(&self) -> ToolSpec {
        spec(self.action)
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        match self.action {
            KanbanAction::List => self.list(arguments).await,
            KanbanAction::Show => self.show(arguments).await,
            KanbanAction::Create => self.create(arguments).await,
            KanbanAction::Comment => self.comment(arguments, "comment").await,
            KanbanAction::Heartbeat => self.comment(arguments, "heartbeat").await,
            KanbanAction::RequestReview => self.request_review(arguments).await,
            KanbanAction::RequestChanges => self.request_changes(arguments).await,
            KanbanAction::Block => self.block(arguments).await,
            KanbanAction::Unblock => self.unblock(arguments).await,
            KanbanAction::Link => self.link(arguments).await,
            KanbanAction::Attach => self.attach(arguments, "file").await,
            KanbanAction::AttachUrl => self.attach(arguments, "url").await,
            KanbanAction::Attachments => self.attachments(arguments).await,
        }
    }
}

impl KanbanTool {
    async fn add_comment_value(
        &self,
        id: phoenix_core::TaskId,
        author: &str,
        kind: &str,
        body: &str,
    ) -> phoenix_core::Result<Value> {
        if let Ok(comment) = self.store.add_task_comment(id, author, kind, body).await {
            return Ok(comment_json(&comment));
        }
        let key = format!("plugin.kanban.task_comments.{id}");
        let mut comments: Vec<Value> = self
            .store
            .kv_get(&key)
            .await?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let entry = json!({
            "id": format!("cmt-{}", comments.len() + 1),
            "author": author,
            "kind": kind,
            "body": body,
            "created_at": chrono::Utc::now().to_rfc3339(),
        });
        comments.push(entry.clone());
        let serialized = serde_json::to_string(&comments)
            .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
        self.store.kv_set(&key, &serialized).await?;
        Ok(entry)
    }

    async fn list_comment_values(&self, id: phoenix_core::TaskId) -> Vec<Value> {
        if let Ok(comments) = self.store.list_task_comments(id).await {
            return comments.iter().map(comment_json).collect();
        }
        let key = format!("plugin.kanban.task_comments.{id}");
        self.store
            .kv_get(&key)
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    async fn add_attachment_value(
        &self,
        id: phoenix_core::TaskId,
        kind: &str,
        reference: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<Value> {
        if let Ok(att) = self
            .store
            .add_task_attachment(id, kind, reference, note)
            .await
        {
            return Ok(attachment_json(&att));
        }
        let key = format!("plugin.kanban.task_attachments.{id}");
        let mut attachments: Vec<Value> = self
            .store
            .kv_get(&key)
            .await?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let entry = json!({
            "id": format!("att-{}", attachments.len() + 1),
            "kind": kind,
            "reference": reference,
            "note": note,
            "created_at": chrono::Utc::now().to_rfc3339(),
        });
        attachments.push(entry.clone());
        let serialized = serde_json::to_string(&attachments)
            .map_err(|e| phoenix_core::PhoenixError::Internal(e.to_string()))?;
        self.store.kv_set(&key, &serialized).await?;
        Ok(entry)
    }

    async fn list_attachment_values(
        &self,
        id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Vec<Value>> {
        if let Ok(atts) = self.store.list_task_attachments(id).await {
            return Ok(atts.iter().map(attachment_json).collect());
        }
        let key = format!("plugin.kanban.task_attachments.{id}");
        Ok(self
            .store
            .kv_get(&key)
            .await?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    }

    async fn list(&self, arguments: &Value) -> ToolOutput {
        let limit = arguments
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 200) as usize;
        let tasks = match optional_str(arguments, "goal") {
            Some(goal) => match goal.parse::<phoenix_core::GoalId>() {
                Ok(id) => match self.store.list_tasks_by_goal(id).await {
                    Ok(tasks) => tasks,
                    Err(error) => {
                        return ToolOutput::error(format!("kanban list failed: {error}"));
                    }
                },
                Err(_) => return ToolOutput::error(format!("`{goal}` is not a goal id")),
            },
            None => match self.store.list_tasks(limit).await {
                Ok(tasks) => tasks,
                Err(error) => return ToolOutput::error(format!("kanban list failed: {error}")),
            },
        };
        let tasks = match optional_str(arguments, "state") {
            Some(state) => tasks
                .into_iter()
                .filter(|task| task.state == state)
                .take(limit)
                .collect::<Vec<_>>(),
            None => tasks.into_iter().take(limit).collect::<Vec<_>>(),
        };
        let cards: Vec<Value> = tasks.iter().map(card_json).collect();
        ToolOutput::ok(format!("{} card(s) on the board", cards.len()))
            .with_structured(json!({"cards": cards, "count": cards.len()}))
    }

    async fn show(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let task = match self.store.get_task(id).await {
            Ok(Some(task)) => task,
            Ok(None) => return ToolOutput::error(format!("card `{task_id}` was not found")),
            Err(error) => return ToolOutput::error(format!("kanban show failed: {error}")),
        };
        let comments = self.list_comment_values(id).await;
        let dependencies = self
            .store
            .list_task_dependencies(id)
            .await
            .unwrap_or_default()
            .iter()
            .map(|dependency| dependency.to_string())
            .collect::<Vec<_>>();
        let mut card = card_json(&task);
        if let Value::Object(map) = &mut card {
            map.insert("comments".into(), Value::Array(comments));
            map.insert(
                "depends_on".into(),
                Value::Array(dependencies.into_iter().map(Value::String).collect()),
            );
        }
        ToolOutput::ok(format!("card `{}` — {}", task.id, task.title))
            .with_structured(json!({"card": card}))
    }

    async fn create(&self, arguments: &Value) -> ToolOutput {
        let goal_id = match required_str(arguments, "goal_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let title = match required_str(arguments, "title") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let goal = match goal_id.parse::<phoenix_core::GoalId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{goal_id}` is not a goal id")),
        };
        if let Ok(None) = self.store.get_goal(goal).await {
            return ToolOutput::error(format!("goal `{goal_id}` was not found"));
        }
        let id = phoenix_core::TaskId::new();
        let task = TaskRow {
            id: id.to_string(),
            goal_id: goal.to_string(),
            parent_id: None,
            title: title.to_string(),
            description: optional_str(arguments, "description").map(str::to_string),
            role: optional_str(arguments, "role").map(str::to_string),
            state: phoenix_core::TaskState::Pending.as_str().to_string(),
            priority: arguments
                .get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            acceptance: optional_str(arguments, "acceptance").map(str::to_string),
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 1,
            model: None,
            created_at: chrono::Utc::now().to_rfc3339(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            board_id: optional_str(arguments, "board")
                .map(str::to_string)
                .unwrap_or_else(|| "default".to_string()),
            column_id: "todo".to_string(),
            project_id: optional_str(arguments, "project").map(str::to_string),
            project_name: None,
            company_id: None,
            blocked_reason: None,
            evidence: None,
            deadline: optional_str(arguments, "deadline").map(str::to_string),
            progress: None,
            payload: None,
        };
        match self.store.insert_task(&task).await {
            Ok(()) => ToolOutput::ok(format!("created card `{id}`"))
                .with_structured(json!({"card": card_json(&task)})),
            Err(error) => ToolOutput::error(format!("kanban create failed: {error}")),
        }
    }

    async fn comment(&self, arguments: &Value, kind: &str) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let body = match required_str(arguments, "body") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let author = optional_str(arguments, "author").unwrap_or("agent");
        match self.add_comment_value(id, author, kind, body).await {
            Ok(comment) => ToolOutput::ok(format!("recorded a {kind} on card `{id}`"))
                .with_structured(json!({"comment": comment})),
            Err(error) => ToolOutput::error(format!("kanban comment failed: {error}")),
        }
    }

    async fn request_review(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let result = match required_str(arguments, "result") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let author = optional_str(arguments, "author").unwrap_or("agent");
        // The card's result is recorded as a comment, and the card moves to `verifying`
        // only through the worker path that owns the lease. The board never declares a
        // card complete on its own.
        let comment = self.add_comment_value(id, author, "review", result).await;
        let task = match self.store.get_task(id).await {
            Ok(Some(task)) => task,
            Ok(None) => return ToolOutput::error(format!("card `{task_id}` was not found")),
            Err(error) => return ToolOutput::error(format!("kanban review failed: {error}")),
        };
        let moved = match task.state.as_str() {
            "verifying" => true,
            "running" => match self
                .store
                .complete_task_claim(
                    id,
                    author,
                    result,
                    json!({"source": "kanban_request_review"}),
                )
                .await
            {
                Ok(()) => true,
                Err(error) => {
                    return ToolOutput::error(format!(
                        "the card could not be handed to review: {error}"
                    ));
                }
            },
            other => {
                return ToolOutput::error(format!(
                    "only a running card can be handed to review; `{id}` is {other}"
                ));
            }
        };
        let comment = comment.ok();
        ToolOutput::ok(format!("card `{id}` is awaiting review")).with_structured(json!({
            "task_id": id,
            "awaiting_review": moved,
            "comment": comment,
        }))
    }

    async fn request_changes(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let body = match required_str(arguments, "body") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let author = optional_str(arguments, "author").unwrap_or("agent");
        let comment = self
            .add_comment_value(id, author, "change_request", body)
            .await;
        // A reviewed card goes back to the worker; the verifier never completes it.
        match self
            .store
            .update_task_state(id, phoenix_core::TaskState::Running)
            .await
        {
            Ok(()) => ToolOutput::ok(format!("card `{id}` was sent back for changes"))
                .with_structured(json!({
                    "task_id": id,
                    "state": phoenix_core::TaskState::Running.as_str(),
                    "comment": comment.ok(),
                })),
            Err(error) => ToolOutput::error(format!("the card could not be sent back: {error}")),
        }
    }

    async fn block(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let body = match required_str(arguments, "body") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let author = optional_str(arguments, "author").unwrap_or("agent");
        if let Err(error) = self
            .store
            .update_task_state(id, phoenix_core::TaskState::Blocked)
            .await
        {
            return ToolOutput::error(format!("the card could not be blocked: {error}"));
        }
        let comment = self.add_comment_value(id, author, "comment", body).await;
        ToolOutput::ok(format!("card `{id}` is blocked")).with_structured(json!({
            "task_id": id,
            "state": phoenix_core::TaskState::Blocked.as_str(),
            "comment": comment.ok(),
        }))
    }

    async fn unblock(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let body = match required_str(arguments, "body") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let author = optional_str(arguments, "author").unwrap_or("agent");
        let unblocked = if self.store.unblock_task(id, body, author).await.is_ok() {
            Ok(())
        } else {
            match self.store.get_task(id).await {
                Ok(Some(mut task)) => {
                    task.state = phoenix_core::TaskState::Ready.as_str().to_string();
                    task.updated_at = Some(chrono::Utc::now().to_rfc3339());
                    match self.store.insert_task(&task).await {
                        Ok(()) => self
                            .add_comment_value(id, author, "unblock", body)
                            .await
                            .map(|_| ()),
                        Err(error) => Err(error),
                    }
                }
                Ok(None) => Err(phoenix_core::PhoenixError::NotFound {
                    entity: "task",
                    id: id.to_string(),
                }),
                Err(error) => Err(error),
            }
        };
        match unblocked {
            Ok(()) => ToolOutput::ok(format!("card `{id}` was released")).with_structured(json!({
                "task_id": id,
                "state": phoenix_core::TaskState::Ready.as_str(),
            })),
            Err(error) => ToolOutput::error(format!("the card could not be released: {error}")),
        }
    }

    async fn link(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let depends_on = match required_str(arguments, "depends_on") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let dependency = match depends_on.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => {
                return ToolOutput::error(format!("`{depends_on}` is not a task id"));
            }
        };
        if id == dependency {
            return ToolOutput::error("a card cannot depend on itself");
        }
        let mut dependencies = self
            .store
            .list_task_dependencies(id)
            .await
            .unwrap_or_default();
        if !dependencies.contains(&dependency) {
            dependencies.push(dependency);
        }
        match self
            .store
            .set_task_dependencies(id, dependencies.clone())
            .await
        {
            Ok(()) => ToolOutput::ok(format!("card `{id}` now waits for `{dependency}`"))
                .with_structured(json!({
                    "task_id": id,
                    "depends_on": dependencies.iter().map(|d| d.to_string()).collect::<Vec<_>>(),
                })),
            Err(error) => ToolOutput::error(format!("the cards could not be linked: {error}")),
        }
    }

    async fn attach(&self, arguments: &Value, kind: &str) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let reference = match required_str(arguments, if kind == "url" { "url" } else { "path" }) {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        let note = optional_str(arguments, "note");
        match self.add_attachment_value(id, kind, reference, note).await {
            Ok(attachment) => {
                ToolOutput::ok(format!("attached {kind} `{reference}` to card `{id}`"))
                    .with_structured(json!({"attachment": attachment}))
            }
            Err(error) => ToolOutput::error(format!("kanban attach failed: {error}")),
        }
    }

    async fn attachments(&self, arguments: &Value) -> ToolOutput {
        let task_id = match required_str(arguments, "task_id") {
            Ok(value) => value,
            Err(error) => return error,
        };
        let id = match task_id.parse::<phoenix_core::TaskId>() {
            Ok(id) => id,
            Err(_) => return ToolOutput::error(format!("`{task_id}` is not a task id")),
        };
        match self.list_attachment_values(id).await {
            Ok(payload) => {
                ToolOutput::ok(format!("{} attachment(s) on card `{id}`", payload.len()))
                    .with_structured(json!({"attachments": payload, "count": payload.len()}))
            }
            Err(error) => ToolOutput::error(format!("kanban attachments failed: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{GoalId, GoalState, TaskId, TaskState};
    use phoenix_storage_surrealdb::{GoalRow, TaskRow};

    fn structured(output: &ToolOutput) -> &Value {
        output
            .structured
            .as_ref()
            .expect("the tool output should carry structured data")
    }

    async fn board() -> (phoenix_storage_surrealdb::Store, GoalId) {
        let store =
            phoenix_storage_surrealdb::Store::new(std::path::Path::new(":memory:")).unwrap();
        let goal = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal.to_string(),
                title: "Board".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        (store, goal)
    }

    fn tool(store: &phoenix_storage_surrealdb::Store, action: KanbanAction) -> KanbanTool {
        KanbanTool::new(store.clone(), action)
    }

    async fn card(store: &phoenix_storage_surrealdb::Store, goal: GoalId, title: &str) -> TaskId {
        let id = TaskId::new();
        store
            .insert_task(&TaskRow {
                id: id.to_string(),
                goal_id: goal.to_string(),
                parent_id: None,
                title: title.into(),
                description: None,
                role: None,
                state: TaskState::Pending.as_str().into(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
                board_id: "default".into(),
                column_id: "todo".into(),
                project_id: None,
                project_name: None,
                company_id: None,
                blocked_reason: None,
                evidence: None,
                deadline: None,
                progress: None,
            })
            .await
            .unwrap();
        id
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_card_is_created_listed_and_shown() {
        let (store, goal) = board().await;
        let created = tool(&store, KanbanAction::Create)
            .execute(&json!({"goal_id": goal.to_string(), "title": "Write the report"}))
            .await;
        assert!(!created.is_error, "{}", created.content);
        let id = structured(&created)["card"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let listed = tool(&store, KanbanAction::List).execute(&json!({})).await;
        assert!(!listed.is_error);
        assert_eq!(structured(&listed)["count"], 1);

        let shown = tool(&store, KanbanAction::Show)
            .execute(&json!({"task_id": id}))
            .await;
        assert!(!shown.is_error, "{}", shown.content);
        assert_eq!(structured(&shown)["card"]["title"], "Write the report");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_blocked_card_is_released_with_its_reason() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Blocked work").await;
        let blocked = tool(&store, KanbanAction::Block)
            .execute(&json!({"task_id": id.to_string(), "body": "waiting on the vendor"}))
            .await;
        assert!(!blocked.is_error, "{}", blocked.content);
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Blocked.as_str()
        );

        let released = tool(&store, KanbanAction::Unblock)
            .execute(&json!({"task_id": id.to_string(), "body": "the vendor answered"}))
            .await;
        assert!(!released.is_error, "{}", released.content);
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Ready.as_str()
        );
        let comments = tool(&store, KanbanAction::Show)
            .list_comment_values(id)
            .await;
        assert!(
            comments.iter().any(|comment| comment["kind"] == "unblock"),
            "the release reason must be recorded"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_comment_and_an_attachment_are_recorded() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Deliver the build").await;
        let commented = tool(&store, KanbanAction::Comment)
            .execute(&json!({"task_id": id.to_string(), "body": "the build is green"}))
            .await;
        assert!(!commented.is_error, "{}", commented.content);

        let attached = tool(&store, KanbanAction::Attach)
            .execute(&json!({"task_id": id.to_string(), "path": "target/phoenix.exe"}))
            .await;
        assert!(!attached.is_error, "{}", attached.content);

        let attachments = tool(&store, KanbanAction::Attachments)
            .execute(&json!({"task_id": id.to_string()}))
            .await;
        assert!(!attachments.is_error);
        assert_eq!(structured(&attachments)["count"], 1);
        assert_eq!(
            structured(&attachments)["attachments"][0]["reference"],
            "target/phoenix.exe"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_board_never_declares_a_card_complete() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Unverified work").await;
        // A card that is not running cannot be handed to review.
        let review = tool(&store, KanbanAction::RequestReview)
            .execute(&json!({"task_id": id.to_string(), "result": "done"}))
            .await;
        assert!(review.is_error, "a pending card must not reach review");
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Pending.as_str()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn every_board_tool_has_a_spec() {
        let (store, _goal) = board().await;
        let tools = KanbanTool::all(store);
        assert_eq!(tools.len(), 13);
        let names: std::collections::BTreeSet<String> =
            tools.iter().map(|tool| tool.spec().name.clone()).collect();
        assert_eq!(names.len(), tools.len(), "a board tool name is used twice");
        assert!(names.contains("kanban_list"));
        assert!(names.contains("kanban_request_review"));
        assert!(names.contains("kanban_unblock"));
    }
}
