//! Session-target resolution helpers for Telegram delivery.
//!
//! Telegram's wire grammar is `telegram:<chat>` for ordinary groups and
//! `telegram:<chat>:<topic>` for forum topics. The General topic is topic
//! id 1 on the wire — baking it explicitly would address a thread that is
//! really the chat's main stream, so General bakes WITHOUT the suffix.

/// The topic id Telegram assigns to a forum's General topic.
pub const GENERAL_TOPIC_ID: i64 = 1;
