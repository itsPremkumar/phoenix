//! Notification preferences, benchmark results, and credential request records.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRow {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: Option<String>,
    pub subject: String,
    pub state: String,
    pub read_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationPreferenceRow {
    pub kind: String,
    pub enabled: bool,
    pub channel: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkResultRow {
    pub id: String,
    pub suite: String,
    pub score: f64,
    pub cases: String,
    pub passed: i64,
    pub failed: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialRequestRow {
    pub id: String,
    pub provider: String,
    pub name: String,
    pub reason: Option<String>,
    pub state: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
}
