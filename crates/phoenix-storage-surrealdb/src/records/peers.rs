//! Peer identity, invitation, pairing, and delivery receipt record types.

pub const TRANSPORT_STATE: &str = "unavailable";

pub const NETWORK_OWNER: &str = "__phoenix_network__";

pub const SCOPE_REPORTS: &str = "reports";

pub const SCOPE_TRANSCRIPT: &str = "transcript";

pub const SCOPE_FULL: &str = "full";

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct PeerIdentityRow {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub name: String,
    pub addresses: String,
    pub transport_state: String,
    pub created_at: String,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct PeerInviteRow {
    pub id: String,
    pub code: String,
    pub suggested_name: String,
    pub state: String,
    pub expires_at: String,
    pub created_by: Option<String>,
    pub created_at: String,
    pub accepted_by: Option<String>,
    pub accepted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct PeerPairingRow {
    pub peer_id: String,
    pub state: String,
    pub scope: String,
    pub hide_from_ui: bool,
    pub paired_at: String,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize)]
pub struct PeerReceiptRow {
    pub id: String,
    pub message_id: String,
    pub to_peer_id: String,
    pub state: String,
    pub detail: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
}

pub fn scope_valid(value: &str) -> bool {
    matches!(value, SCOPE_REPORTS | SCOPE_TRANSCRIPT | SCOPE_FULL)
}
