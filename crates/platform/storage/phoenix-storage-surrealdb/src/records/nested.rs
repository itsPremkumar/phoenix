//! Nested-group parent links and relayed-message provenance records.

pub const KIND_VISIBILITY: &str = "visibility";

pub const KIND_AUTHORITY: &str = "authority";

pub const DEFAULT_MAX_HOPS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupParentRow {
    pub group_id: String,
    pub parent_id: String,
    pub kind: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct GroupRelayRow {
    pub id: String,
    pub message_id: String,
    pub from_group_id: String,
    pub to_group_id: String,
    pub forwarded_from: Option<String>,
    pub hops: i64,
    pub created_at: String,
}
