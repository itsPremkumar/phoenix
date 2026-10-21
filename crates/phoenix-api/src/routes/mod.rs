//! HTTP route modules.
//!
//! Each module owns one domain. The shared [`crate::AppState`] carries the services every
//! route needs, and [`crate::Principal`] is the resolved identity of the caller.

pub mod auth;
pub mod brain;
pub mod capability_mesh;
pub mod channels;
pub mod checkpoints;
pub mod commands;
pub mod cron;
pub mod effects;
pub mod evolution;
pub mod groups;
pub mod inventory;
pub mod learning;
pub mod memory;
pub mod operations;
pub mod projects;
pub mod skills;
pub mod threads;
pub mod usage;
pub mod webhooks;
pub mod workflows;
pub mod workforce;
