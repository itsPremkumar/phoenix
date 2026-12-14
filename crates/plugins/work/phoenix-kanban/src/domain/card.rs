use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    Backlog,
    Todo,
    Ready,
    InProgress,
    Blocked,
    Review,
    Testing,
    Approval,
    Done,
}

impl CardStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "todo",
            Self::Ready => "ready",
            Self::InProgress => "in_progress",
            Self::Blocked => "blocked",
            Self::Review => "review",
            Self::Testing => "testing",
            Self::Approval => "approval",
            Self::Done => "done",
        }
    }

    pub fn of_column(column: &str) -> Self {
        match column
            .trim()
            .to_lowercase()
            .replace(['-', ' '], "_")
            .as_str()
        {
            "backlog" | "cancelled" | "skipped" => Self::Backlog,
            "todo" | "pending" => Self::Todo,
            "ready" => Self::Ready,
            "in_progress" | "running" | "retrying" => Self::InProgress,
            "blocked" | "waiting_dependency" | "failed" => Self::Blocked,
            "review" => Self::Review,
            "testing" | "verifying" => Self::Testing,
            "approval" => Self::Approval,
            "done" | "completed" => Self::Done,
            other => Self::parse(other),
        }
    }

    pub fn to_state(&self) -> &'static str {
        match self {
            Self::Backlog | Self::Todo => "pending",
            Self::Ready => "ready",
            Self::InProgress => "running",
            Self::Blocked => "blocked",
            Self::Review | Self::Testing | Self::Approval => "verifying",
            Self::Done => "completed",
        }
    }
    pub fn parse(s: &str) -> Self {
        let v = s.trim().to_lowercase().replace(['-', ' '], "_");
        match v.as_str() {
            "ready" => Self::Ready,
            "todo" => Self::Todo,
            "in_progress" | "doing" | "working" => Self::InProgress,
            "blocked" => Self::Blocked,
            "review" | "in_review" => Self::Review,
            "testing" | "test" | "verifying" => Self::Testing,
            "approval" | "approv" => Self::Approval,
            "done" | "completed" | "finished" => Self::Done,
            _ => Self::Backlog,
        }
    }
}

impl std::fmt::Display for CardStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardPriority {
    Low,
    #[default]
    Medium,
    High,
    Urgent,
}

impl CardPriority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "low" => Self::Low,
            "high" => Self::High,
            "urgent" | "critical" => Self::Urgent,
            _ => Self::Medium,
        }
    }

    pub fn of_score(score: i64) -> Self {
        match score {
            3.. => Self::Urgent,
            2 => Self::High,
            1 => Self::Medium,
            _ => Self::Low,
        }
    }

    pub fn score(&self) -> i64 {
        match self {
            Self::Low => 0,
            Self::Medium => 1,
            Self::High => 2,
            Self::Urgent => 3,
        }
    }
}

impl std::fmt::Display for CardPriority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub at: DateTime<Utc>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkSession {
    pub id: String,
    pub who: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub seconds: u64,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardAttachment {
    pub id: String,
    pub name: String,
    pub path_or_url: String,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KanbanCard {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub status: CardStatus,
    pub column_id: String,
    pub priority: CardPriority,
    pub assignee: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub dependencies: Vec<String>,
    pub files: Vec<String>,
    pub progress: Option<f64>,
    pub deadline: Option<String>,
    pub blocked_reason: Option<String>,
    pub evidence: Option<String>,
    pub tests: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub attachments: Vec<CardAttachment>,
    #[serde(default)]
    pub estimate_hours: Option<f64>,
    #[serde(default)]
    pub time_spent_seconds: u64,
    #[serde(default)]
    pub work_sessions: Vec<WorkSession>,
    pub server_id: Option<String>,
    pub company_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Acceptance criteria carried on the task record (Definition of Done).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// Extra metadata carried verbatim in the task payload. Domain fields the
    /// card type does not model (for example a company work link's objective
    /// and Definition of Done) survive a card round-trip here instead of being
    /// dropped by the store projection.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
}

impl KanbanCard {
    pub fn new(id: impl Into<String>, title: impl Into<String>, status: CardStatus) -> Self {
        let now = Utc::now();
        let column_id = status.as_str().to_string();
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            status,
            column_id,
            priority: CardPriority::Medium,
            assignee: None,
            project_id: None,
            project_name: None,
            dependencies: Vec::new(),
            files: Vec::new(),
            progress: None,
            deadline: None,
            blocked_reason: None,
            evidence: None,
            tests: None,
            history: vec![HistoryEntry {
                at: now,
                text: "Card created.".to_string(),
            }],
            attachments: Vec::new(),
            estimate_hours: None,
            time_spent_seconds: 0,
            work_sessions: Vec::new(),
            server_id: None,
            company_id: None,
            created_at: now,
            updated_at: now,
            acceptance: None,
            metadata: Value::Null,
        }
    }

    pub fn with_assignee(mut self, assignee: impl Into<String>) -> Self {
        self.assignee = Some(assignee.into());
        self
    }

    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn with_priority(mut self, priority: CardPriority) -> Self {
        self.priority = priority;
        self
    }

    pub fn move_to(&mut self, new_status: CardStatus, note: Option<String>) {
        self.status = new_status;
        self.column_id = self.status.as_str().to_string();
        self.updated_at = Utc::now();
        let text = note.unwrap_or_else(|| format!("Moved to {}", self.status));
        self.history.push(HistoryEntry {
            at: self.updated_at,
            text,
        });
    }

    pub fn block(&mut self, reason: impl Into<String>) {
        let r = reason.into();
        self.status = CardStatus::Blocked;
        self.column_id = "blocked".to_string();
        self.blocked_reason = Some(r.clone());
        self.updated_at = Utc::now();
        self.history.push(HistoryEntry {
            at: self.updated_at,
            text: format!("Blocked: {r}"),
        });
    }

    pub fn unblock(&mut self, target_status: CardStatus) {
        self.status = target_status;
        self.column_id = self.status.as_str().to_string();
        self.blocked_reason = None;
        self.updated_at = Utc::now();
        self.history.push(HistoryEntry {
            at: self.updated_at,
            text: format!("Unblocked, moved to {}", self.status),
        });
    }

    pub fn start_work(&mut self, who: impl Into<String>) {
        self.close_open_sessions();
        let now = Utc::now();
        self.work_sessions.push(WorkSession {
            id: format!("ws-{}", uuid::Uuid::new_v4()),
            who: who.into(),
            started_at: now,
            ended_at: None,
            seconds: 0,
            note: None,
        });
        self.updated_at = now;
        self.history.push(HistoryEntry {
            at: now,
            text: "Work started.".to_string(),
        });
    }

    pub fn stop_work(&mut self) -> usize {
        let closed = self.close_open_sessions();
        if closed > 0 {
            self.updated_at = Utc::now();
            self.history.push(HistoryEntry {
                at: self.updated_at,
                text: format!("Work stopped after {closed} session(s)."),
            });
        }
        closed
    }

    pub fn log_time(&mut self, who: impl Into<String>, seconds: u64, note: Option<String>) {
        let now = Utc::now();
        self.work_sessions.push(WorkSession {
            id: format!("ws-{}", uuid::Uuid::new_v4()),
            who: who.into(),
            started_at: now - chrono::Duration::seconds(seconds.min(i64::MAX as u64) as i64),
            ended_at: Some(now),
            seconds,
            note,
        });
        self.time_spent_seconds += seconds;
        self.updated_at = now;
    }

    fn close_open_sessions(&mut self) -> usize {
        let now = Utc::now();
        let mut closed = 0usize;
        for session in &mut self.work_sessions {
            if session.ended_at.is_none() {
                let seconds = now
                    .signed_duration_since(session.started_at)
                    .num_seconds()
                    .max(0) as u64;
                session.ended_at = Some(now);
                session.seconds = seconds;
                self.time_spent_seconds += seconds;
                closed += 1;
            }
        }
        closed
    }

    pub fn blocked_by_open_dependencies(
        &self,
        dependency_done: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        self.dependencies
            .iter()
            .filter(|id| !dependency_done(id))
            .cloned()
            .collect()
    }
}
