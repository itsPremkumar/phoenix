//! Outbox Delivery Subsystem.

pub mod delivery;
pub mod queue;

pub use delivery::{ChannelSender, LoggingChannelSender, OutboxDeliveryWorker};
pub use queue::OutboxQueue;
