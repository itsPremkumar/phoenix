//! The messaging gateway.
//!
//! The gateway is where the agent meets a platform. It owns two things:
//!
//! - the **platform adapter interface**, which is what a platform implements; and
//! - **direct-message pairing**, which decides who is allowed through the door.
//!
//! The platforms themselves are not here. The interface is the product: a platform is a
//! plugin, and the reference moved its own twenty-eight adapters into plugins for the same
//! reason.

pub mod adapter;
pub mod pairing;

pub use adapter::{
    ChatInfo, Interaction, OutboundMessage, PlatformAdapter, PlatformError, SendResult,
};
pub use pairing::{
    generate_code, PairedUser, PairingOutcome, PairingPolicy, PairingStore, PendingPairing,
    CODE_ALPHABET,
};
