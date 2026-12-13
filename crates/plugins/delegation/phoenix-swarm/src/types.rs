use std::fmt;

use serde::{Deserialize, Serialize};
#[cfg(feature = "surrealdb")]
use surrealdb::types::SurrealValue;

pub type OwnerId = String;
pub type WorkerId = String;
pub type SwarmId = String;
pub type TaskId = String;
pub type RunId = String;
pub type BotId = String;
pub type PlanId = String;
pub type CredentialId = String;
pub type SessionId = String;
pub type MessageId = String;
pub type NoteId = String;
pub type EventSeq = u64;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(transparent)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct FencingToken(pub u64);

impl FencingToken {
    pub fn next(self) -> FencingToken {
        FencingToken(self.0 + 1)
    }

    pub fn as_u64(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FencingToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum CredentialScope {
    Execute,
    ReadContext,
    WriteContext,
    Propose,
}

impl CredentialScope {
    pub fn as_str(self) -> &'static str {
        match self {
            CredentialScope::Execute => "execute",
            CredentialScope::ReadContext => "read_context",
            CredentialScope::WriteContext => "write_context",
            CredentialScope::Propose => "propose",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct Credential {
    pub id: CredentialId,
    pub owner_id: OwnerId,
    pub worker_id: WorkerId,
    pub swarm_id: SwarmId,
    pub token_hash: String,
    pub scopes: Vec<CredentialScope>,
    pub issued_at: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotated_from: Option<CredentialId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_reason: Option<String>,
}

impl Credential {
    pub fn is_usable(&self, now: &str) -> bool {
        self.revoked_at.is_none() && now < self.expires_at.as_str()
    }

    pub fn allows(&self, scope: CredentialScope) -> bool {
        self.scopes.contains(&scope)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum SessionStatus {
    Registered,
    Active,
    Idle,
    Draining,
    Disconnected,
    Revoked,
}

impl SessionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionStatus::Registered => "registered",
            SessionStatus::Active => "active",
            SessionStatus::Idle => "idle",
            SessionStatus::Draining => "draining",
            SessionStatus::Disconnected => "disconnected",
            SessionStatus::Revoked => "revoked",
        }
    }

    pub fn accepts_work(self) -> bool {
        matches!(
            self,
            SessionStatus::Registered | SessionStatus::Active | SessionStatus::Idle
        ) && self != SessionStatus::Draining
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct WorkerSession {
    pub session_id: SessionId,
    pub worker_id: WorkerId,
    pub owner_id: OwnerId,
    pub swarm_id: SwarmId,
    pub credential_id: CredentialId,
    pub fence: FencingToken,
    pub status: SessionStatus,
    pub registered_at: String,
    pub last_heartbeat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconnect_token: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum LeaseState {
    Available,
    Claimed,
    Held,
    Completed,
    Expired,
    Reclaimed,
}

impl LeaseState {
    pub fn as_str(self) -> &'static str {
        match self {
            LeaseState::Available => "available",
            LeaseState::Claimed => "claimed",
            LeaseState::Held => "held",
            LeaseState::Completed => "completed",
            LeaseState::Expired => "expired",
            LeaseState::Reclaimed => "reclaimed",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, LeaseState::Completed | LeaseState::Reclaimed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct TaskLease {
    pub lease_id: String,
    pub task_id: TaskId,
    pub swarm_id: SwarmId,
    pub owner_id: OwnerId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
    pub fence: FencingToken,
    pub generation: u64,
    pub state: LeaseState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_result: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_reason: Option<String>,
    #[serde(default)]
    pub retries: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum PeerMessageKind {
    Direct,
    Topic,
    TaskHandoff,
    Blocker,
    Artifact,
    Verification,
}

impl PeerMessageKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PeerMessageKind::Direct => "direct",
            PeerMessageKind::Topic => "topic",
            PeerMessageKind::TaskHandoff => "task_handoff",
            PeerMessageKind::Blocker => "blocker",
            PeerMessageKind::Artifact => "artifact",
            PeerMessageKind::Verification => "verification",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum Verdict {
    Supported,
    Refuted,
    Inconclusive,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Supported => "supported",
            Verdict::Refuted => "refuted",
            Verdict::Inconclusive => "inconclusive",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum MessageTarget {
    Worker(WorkerId),
    Topic(String),
    Swarm(SwarmId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum PeerMessageBody {
    Direct {
        text: String,
    },
    Topic {
        topic: String,
        text: String,
    },
    TaskHandoff {
        task_id: TaskId,
        payload: serde_json::Value,
        context: serde_json::Value,
    },
    Blocker {
        task_id: TaskId,
        blocking_on: Vec<TaskId>,
        detail: String,
    },
    Artifact {
        artifact_id: String,
        name: String,
        mime: String,
        size_bytes: u64,
        locator: String,
    },
    Verification {
        claim: String,
        evidence: serde_json::Value,
        verdict: Verdict,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PeerMessage {
    pub id: MessageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    pub from_worker: WorkerId,
    pub target: MessageTarget,
    pub body: PeerMessageBody,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_secs: Option<u64>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub acked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acked_at: Option<String>,
    pub payload_size: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

impl PeerMessage {
    pub fn is_alive(&self, now: &str) -> bool {
        match &self.expires_at {
            Some(exp) => now < exp.as_str(),
            None => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum TrustClass {
    Unverified,
    Corroborated,
    Attested,
    Contested,
}

impl TrustClass {
    pub fn as_str(self) -> &'static str {
        match self {
            TrustClass::Unverified => "unverified",
            TrustClass::Corroborated => "corroborated",
            TrustClass::Attested => "attested",
            TrustClass::Contested => "contested",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct BlackboardNote {
    pub id: NoteId,
    pub swarm_id: SwarmId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    pub author: WorkerId,
    pub body: String,
    pub evidence: serde_json::Value,
    pub confidence: f32,
    pub trust: TrustClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_of: Option<NoteId>,
    #[serde(default)]
    pub supersedes: Vec<NoteId>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PlanTask {
    pub id: String,
    pub title: String,
    pub description: String,
    pub estimated_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_role: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: u32,
}

fn default_priority() -> u32 {
    5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum EdgeKind {
    DependsOn,
    Blocks,
    Enables,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PlanEdge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct RoleRequest {
    pub role: String,
    #[serde(default = "one")]
    pub count: u32,
    #[serde(default)]
    pub skills: Vec<String>,
}

fn one() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct Budget {
    pub max_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_wall_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct AcceptanceCriteria {
    pub definition_of_done: String,
    #[serde(default)]
    pub required_evidence: Vec<String>,
    #[serde(default = "default_confidence")]
    pub min_confidence: f32,
}

fn default_confidence() -> f32 {
    0.6
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum ProposalStatus {
    Draft,
    Proposed,
    Validated,
    Activated,
    Rejected,
    Superseded,
}

impl ProposalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ProposalStatus::Draft => "draft",
            ProposalStatus::Proposed => "proposed",
            ProposalStatus::Validated => "validated",
            ProposalStatus::Activated => "activated",
            ProposalStatus::Rejected => "rejected",
            ProposalStatus::Superseded => "superseded",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PlanProposal {
    pub id: PlanId,
    pub swarm_id: SwarmId,
    pub owner_id: OwnerId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_plan_id: Option<PlanId>,
    #[serde(default)]
    pub tasks: Vec<PlanTask>,
    #[serde(default)]
    pub edges: Vec<PlanEdge>,
    #[serde(default)]
    pub requested_roles: Vec<RoleRequest>,
    pub budget: Budget,
    pub acceptance: AcceptanceCriteria,
    pub status: ProposalStatus,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reject_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum SwarmEventKind {
    CredentialIssued,
    CredentialRotated,
    CredentialRevoked,
    WorkerRegistered,
    Heartbeat,
    WorkerDisconnected,
    LeaseClaimed,
    LeaseExpired,
    LeaseReclaimed,
    TaskCompleted,
    MessageSent,
    MessageAcked,
    NotePosted,
    PlanProposed,
    PlanValidated,
    PlanActivated,
    CapacityChanged,
    DeadLetter,
    RecoveryAction,
}

impl SwarmEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SwarmEventKind::CredentialIssued => "credential_issued",
            SwarmEventKind::CredentialRotated => "credential_rotated",
            SwarmEventKind::CredentialRevoked => "credential_revoked",
            SwarmEventKind::WorkerRegistered => "worker_registered",
            SwarmEventKind::Heartbeat => "heartbeat",
            SwarmEventKind::WorkerDisconnected => "worker_disconnected",
            SwarmEventKind::LeaseClaimed => "lease_claimed",
            SwarmEventKind::LeaseExpired => "lease_expired",
            SwarmEventKind::LeaseReclaimed => "lease_reclaimed",
            SwarmEventKind::TaskCompleted => "task_completed",
            SwarmEventKind::MessageSent => "message_sent",
            SwarmEventKind::MessageAcked => "message_acked",
            SwarmEventKind::NotePosted => "note_posted",
            SwarmEventKind::PlanProposed => "plan_proposed",
            SwarmEventKind::PlanValidated => "plan_validated",
            SwarmEventKind::PlanActivated => "plan_activated",
            SwarmEventKind::CapacityChanged => "capacity_changed",
            SwarmEventKind::DeadLetter => "dead_letter",
            SwarmEventKind::RecoveryAction => "recovery_action",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct SwarmEvent {
    pub seq: EventSeq,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_id: Option<SwarmId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<TaskId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
    pub kind: SwarmEventKind,
    pub payload: serde_json::Value,
    pub ts: String,
}

impl SwarmEvent {
    pub fn new(
        id: impl Into<String>,
        swarm_id: Option<SwarmId>,
        task_id: Option<TaskId>,
        worker_id: Option<WorkerId>,
        kind: SwarmEventKind,
        payload: serde_json::Value,
        ts: impl Into<String>,
    ) -> Self {
        SwarmEvent {
            seq: 0,
            id: id.into(),
            swarm_id,
            task_id,
            worker_id,
            kind,
            payload,
            ts: ts.into(),
        }
    }
}

/// RFC3339 timestamp used across swarm messaging and API surfaces
/// (previously duplicated in api/routes.rs and messaging/messages.rs).
pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Add whole seconds to an RFC3339 timestamp, keeping the canonical `Z` form;
/// returns `now` unchanged when it cannot be parsed. Previously duplicated in
/// identity, messaging, and storage.
pub(crate) fn add_secs_rfc3339(now: &str, secs: u64) -> String {
    match chrono::DateTime::parse_from_rfc3339(now) {
        Ok(dt) => (dt + chrono::Duration::seconds(secs as i64))
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        Err(_) => now.to_string(),
    }
}
