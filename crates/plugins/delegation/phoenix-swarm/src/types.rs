//! Shared domain types for the swarm subsystem.
//!
//! These types are the stable contract between every module. They are plain `serde`
//! structures (snake_case on the wire) so both the SQLite and SurrealDB backends can
//! persist them without transformation, and the operator API can return them directly.
//!
//! Identity is separated from trust: a [`WorkerId`] identifies a process, a [`Credential`]
//! proves it for a bounded window, and a [`WorkerSession`] tracks its liveness. A
//! [`FencingToken`] orders lease generations so a worker that lost its lease cannot
//! silently write results after reassignment.

use std::fmt;

use serde::{Deserialize, Serialize};
#[cfg(feature = "surrealdb")]
use surrealdb::types::SurrealValue;

// ---------------------------------------------------------------------------
// Identifier aliases
// ---------------------------------------------------------------------------

/// The owner (operator account) that provisions and pays for a swarm.
pub type OwnerId = String;
/// A registered worker process within a swarm.
pub type WorkerId = String;
/// A swarm bound to a goal's task graph.
pub type SwarmId = String;
/// A unit of work inside a swarm's plan.
pub type TaskId = String;
/// A single execution attempt of a task.
pub type RunId = String;
/// A bot/profile that a worker may impersonate, scoped by the host tool policy.
pub type BotId = String;
/// A self-organizing plan proposal id.
pub type PlanId = String;
/// A credential id.
pub type CredentialId = String;
/// A worker session id.
pub type SessionId = String;
/// A message id.
pub type MessageId = String;
/// A blackboard note id.
pub type NoteId = String;
/// A monotonically increasing event sequence number used for replay/streaming.
pub type EventSeq = u64;

// ---------------------------------------------------------------------------
// Fencing
// ---------------------------------------------------------------------------

/// A monotonic fencing token that orders lease generations.
///
/// A higher token always wins. Workers stamp every state-changing request with the
/// fencing token they hold; a write carrying a token lower than the current lease
/// generation is rejected, which is what stops a "zombie" worker from corrupting
/// state after its lease was reassigned.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(transparent)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct FencingToken(pub u64);

impl FencingToken {
    /// The next token in the sequence.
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

// ---------------------------------------------------------------------------
// Credentials (secure worker identity)
// ---------------------------------------------------------------------------

/// The scopes a credential may exercise. Kept narrow so a leaked credential is bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum CredentialScope {
    /// Claim and execute assigned task leases.
    Execute,
    /// Read shared blackboard notes and peer messages.
    ReadContext,
    /// Post to the shared blackboard.
    WriteContext,
    /// Propose and validate plan decompositions.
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

/// A short-lived, rotatable, revocable worker credential.
///
/// The token itself is never stored; only its HMAC is kept, so a database dump does not
/// leak usable credentials. A credential is bound to exactly one owner, worker, and
/// swarm, and is useless for any other combination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct Credential {
    /// Credential identifier.
    pub id: CredentialId,
    /// Owner that issued the credential.
    pub owner_id: OwnerId,
    /// Worker this credential authenticates.
    pub worker_id: WorkerId,
    /// Swarm this credential is restricted to.
    pub swarm_id: SwarmId,
    /// HMAC-SHA256 of the issued bearer token (hex). The raw token is returned once.
    pub token_hash: String,
    /// Scopes granted to this credential.
    pub scopes: Vec<CredentialScope>,
    /// RFC3339 issuance time.
    pub issued_at: String,
    /// RFC3339 expiry time.
    pub expires_at: String,
    /// Credential id this one was rotated from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotated_from: Option<CredentialId>,
    /// Set when revoked; RFC3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
    /// Human reason for revocation, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoke_reason: Option<String>,
}

impl Credential {
    /// Whether the credential can be used at `now` (RFC3339).
    pub fn is_usable(&self, now: &str) -> bool {
        self.revoked_at.is_none() && now < self.expires_at.as_str()
    }

    /// Whether the credential carries `scope`.
    pub fn allows(&self, scope: CredentialScope) -> bool {
        self.scopes.contains(&scope)
    }
}

// ---------------------------------------------------------------------------
// Sessions (registration, heartbeat, reconnect)
// ---------------------------------------------------------------------------

/// Liveness state of a worker session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum SessionStatus {
    /// Registered but has not completed its first heartbeat.
    Registered,
    /// Heartbeating normally.
    Active,
    /// Registered but idle beyond the idle threshold.
    Idle,
    /// Operator or policy requested a drain; no new leases assigned.
    Draining,
    /// Missed heartbeats beyond the timeout.
    Disconnected,
    /// Credential revoked or session forcibly closed.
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

    /// Whether this session may be assigned new leases.
    pub fn accepts_work(self) -> bool {
        matches!(
            self,
            SessionStatus::Registered | SessionStatus::Active | SessionStatus::Idle
        ) && self != SessionStatus::Draining
    }
}

/// A tracked worker session: registration, heartbeat liveness, and the fencing token
/// that orders its writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct WorkerSession {
    pub session_id: SessionId,
    pub worker_id: WorkerId,
    pub owner_id: OwnerId,
    pub swarm_id: SwarmId,
    /// Credential currently authenticating this session.
    pub credential_id: CredentialId,
    /// The fencing token this worker must stamp on writes.
    pub fence: FencingToken,
    pub status: SessionStatus,
    /// RFC3339 registration time.
    pub registered_at: String,
    /// RFC3339 of the last received heartbeat.
    pub last_heartbeat: String,
    /// Optional human/agent label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Opaque reconnect token issued to the worker for session resumption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconnect_token: Option<String>,
}

// ---------------------------------------------------------------------------
// Task leases (fenced, atomic, reclaimable)
// ---------------------------------------------------------------------------

/// Lifecycle state of a task lease.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum LeaseState {
    /// Allocated for a task, not yet claimed.
    Available,
    /// Claimed by a worker (compare-and-set won the race).
    Claimed,
    /// Work is in progress under the holding worker.
    Held,
    /// Completed; results persisted.
    Completed,
    /// TTL elapsed without completion; eligible for reassignment.
    Expired,
    /// Reclaimed from a failed/stale worker; partial results preserved.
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

/// A fenced, reclaimable task lease.
///
/// The [`FencingToken`] and `generation` together guarantee that only the worker that
/// currently holds the lease (and only while its fence is current) can write results.
/// When a lease expires and is reassigned, `generation` increments and a fresh fence is
/// minted, so any late write from the previous holder is rejected by the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct TaskLease {
    pub lease_id: String,
    pub task_id: TaskId,
    pub swarm_id: SwarmId,
    pub owner_id: OwnerId,
    /// Worker currently holding the lease, if claimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<WorkerId>,
    /// Fencing token required on every write for this lease generation.
    pub fence: FencingToken,
    /// Monotonic generation; bumped on every reassignment.
    pub generation: u64,
    pub state: LeaseState,
    /// RFC3339 claim time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_at: Option<String>,
    /// RFC3339 expiry (claim time + ttl).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Partial result captured when the lease was reclaimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_result: Option<serde_json::Value>,
    /// Why the lease was reclaimed, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reclaim_reason: Option<String>,
    /// Retry count for this task across generations.
    #[serde(default)]
    pub retries: u32,
}

// ---------------------------------------------------------------------------
// Peer messaging
// ---------------------------------------------------------------------------

/// The typed kinds of swarm peer messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum PeerMessageKind {
    /// Direct 1:1 message to a worker.
    Direct,
    /// Broadcast on a named topic.
    Topic,
    /// Hand a task and its context to another worker.
    TaskHandoff,
    /// Declare a blocking dependency.
    Blocker,
    /// Share a produced artifact (reference, not bytes).
    Artifact,
    /// Submit verification evidence for a claim.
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

/// The verdict attached to a verification message.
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

/// Where a message is delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "value")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum MessageTarget {
    /// A specific worker.
    Worker(WorkerId),
    /// A named topic subscribers read.
    Topic(String),
    /// An entire swarm (fan-out).
    Swarm(SwarmId),
}

/// The typed payload of a peer message.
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

/// A single typed peer message with delivery metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PeerMessage {
    pub id: MessageId,
    /// Correlation id for request/response pairing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    pub from_worker: WorkerId,
    pub target: MessageTarget,
    pub body: PeerMessageBody,
    /// Optional TTL in seconds from creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_secs: Option<u64>,
    /// RFC3339 creation time.
    pub created_at: String,
    /// RFC3339 expiry, derived from ttl.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    /// Whether the recipient acknowledged delivery.
    #[serde(default)]
    pub acked: bool,
    /// RFC3339 acknowledgement time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acked_at: Option<String>,
    /// Byte length of the canonical payload, used for limit enforcement.
    pub payload_size: usize,
    /// Optional HMAC over (id || from_worker || body) for integrity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

impl PeerMessage {
    /// Whether the message is still within its TTL at `now` (RFC3339).
    pub fn is_alive(&self, now: &str) -> bool {
        match &self.expires_at {
            Some(exp) => now < exp.as_str(),
            None => true,
        }
    }
}

// ---------------------------------------------------------------------------
// Shared context (blackboard)
// ---------------------------------------------------------------------------

/// Trust classification of a blackboard note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum TrustClass {
    /// No corroboration yet.
    Unverified,
    /// At least one independent worker agreed.
    Corroborated,
    /// Attested by an operator or trusted specialist.
    Attested,
    /// Contradicted by another note.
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

/// An append-only blackboard note with provenance.
///
/// Notes are never edited in place. A correction posts a *new* note that references the
/// one it supersedes, preserving the history and making conflicts detectable.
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
    /// Confidence in [0.0, 1.0].
    pub confidence: f32,
    pub trust: TrustClass,
    /// If this note revises an earlier draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_of: Option<NoteId>,
    /// Notes this one supersedes (conflicts resolved).
    #[serde(default)]
    pub supersedes: Vec<NoteId>,
    /// Free-form tags for scoped retrieval.
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Self-organizing planning
// ---------------------------------------------------------------------------

/// A single task in a proposed decomposition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PlanTask {
    pub id: String,
    pub title: String,
    pub description: String,
    /// Estimated token budget for the task.
    pub estimated_tokens: u64,
    /// Optional role required to execute the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_role: Option<String>,
    /// 1 = highest priority.
    #[serde(default = "default_priority")]
    pub priority: u32,
}

fn default_priority() -> u32 {
    5
}

/// The relationship between two plan tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub enum EdgeKind {
    /// `from` must finish before `to` may start.
    DependsOn,
    /// `from` blocks `to` until resolved.
    Blocks,
    /// `from` enables `to` (soft dependency).
    Enables,
}

/// A directed edge in a proposed plan graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct PlanEdge {
    pub from: String,
    pub to: String,
    pub kind: EdgeKind,
}

/// A request for a specialist role with a count and skill set.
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

/// Bounds attached to a proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct Budget {
    pub max_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_wall_secs: Option<u64>,
}

/// The criteria a proposal must satisfy to be considered done.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct AcceptanceCriteria {
    pub definition_of_done: String,
    #[serde(default)]
    pub required_evidence: Vec<String>,
    /// Minimum average confidence for acceptance in [0.0, 1.0].
    #[serde(default = "default_confidence")]
    pub min_confidence: f32,
}

fn default_confidence() -> f32 {
    0.6
}

/// Lifecycle of a plan proposal.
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

/// A bounded, self-organizing decomposition proposed by a worker.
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

// ---------------------------------------------------------------------------
// Event log (replay, streaming, telemetry source)
// ---------------------------------------------------------------------------

/// The kind of a swarm event, used for replay, streaming, and dead-letter routing.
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

/// A single durable swarm event with a monotonic sequence number.
///
/// Events are the source of truth for replay and for resumable operator streams. The
/// `seq` is assigned by the store and is strictly increasing, so a consumer can resume
/// from the last `seq` it saw without missing or duplicating entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "surrealdb", derive(surrealdb::types::SurrealValue))]
pub struct SwarmEvent {
    /// Monotonic sequence assigned by the store.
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
    /// RFC3339 timestamp.
    pub ts: String,
}

impl SwarmEvent {
    /// Build an event with `seq` left at 0; the store assigns the real sequence.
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
