#![forbid(unsafe_code)]
//! Peer-to-peer parity HTTP routes extracted from phoenix-api.
//!
//! These modules are re-exported by `phoenix-api`'s `routes::parity` module so
//! the original public paths remain unchanged.

#[path = "peer/peer_delivery.rs"]
pub mod peer_delivery;
#[path = "peer/peer_github.rs"]
pub mod peer_github;
#[path = "peer/peer_invite.rs"]
pub mod peer_invite;
#[path = "peer/peer_pairing_throttle.rs"]
pub mod peer_pairing_throttle;

#[path = "peer/peer_discovery_support.rs"]
pub mod peer_discovery_support;
