//! Group directory, membership, claims, goals, messages, and event record types.

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupRow {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub project_id: Option<String>,
    pub description: Option<String>,
    pub state: String,
    pub policy: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupMemberRow {
    pub group_id: String,
    pub bot_name: String,
    pub role: Option<String>,
    pub state: String,
    pub joined_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupMessageRow {
    pub id: String,
    pub group_id: String,
    pub from_bot: String,
    pub to_bot: Option<String>,
    pub kind: String,
    pub content: String,
    pub payload: String,
    pub correlation_id: Option<String>,
    pub reply_to: Option<String>,
    pub status: String,
    pub pinned: bool,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupPresenceRow {
    pub group_id: String,
    pub bot_name: String,
    pub status: String,
    pub note: Option<String>,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupActivityRow {
    pub id: String,
    pub group_id: String,
    pub bot_name: String,
    pub kind: String,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupClaimRow {
    pub id: String,
    pub group_id: String,
    pub bot_name: String,
    pub resource: String,
    pub detail: Option<String>,
    pub state: String,
    pub claimed_at: String,
    pub released_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupRuleRow {
    pub id: String,
    pub group_id: String,
    pub kind: String,
    pub pattern: String,
    pub action: String,
    pub enabled: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupLinkRow {
    pub id: String,
    pub group_id: String,
    pub target_group_id: String,
    pub kind: String,
    pub position: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupGoalRow {
    pub id: String,
    pub group_id: String,
    pub title: String,
    pub description: Option<String>,
    pub state: String,
    pub owner_bot: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupEventRow {
    pub id: String,
    pub group_id: String,
    pub seq: i64,
    pub kind: String,
    pub actor: Option<String>,
    pub message: Option<String>,
    pub payload: String,
    pub created_at: String,
}
