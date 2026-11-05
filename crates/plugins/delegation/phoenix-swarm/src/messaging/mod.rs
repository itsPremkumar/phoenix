//! Peer messaging plane for the swarm.
//!
//! Six typed message kinds travel over this plane — direct, topic, task-handoff, blocker,
//! artifact, and verification (see [`crate::types::PeerMessageKind`]). Every message is
//! idempotent (deduped by `id`), size-bounded, optionally TTL-scoped, and can carry a
//! correlation id for request/response pairing. See [`messages`] for the service and
//! [`delivery`] for signature/TTL machinery and the typed builders.

pub mod delivery;
pub mod messages;

pub use delivery::{
    artifact, blocker, direct, is_alive, sign_message, task_handoff, topic, verification,
    verify_message,
};
pub use messages::MessagingService;
