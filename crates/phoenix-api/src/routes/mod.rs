//! HTTP route modules.
//!
//! Each module owns one domain. The shared [`crate::AppState`] carries the services every
//! route needs, and [`crate::Principal`] is the resolved identity of the caller.

pub mod audit;
pub mod auth;
pub mod automations;
pub mod capability_mesh;
pub mod captures;
pub mod checkpoints;
pub mod evolution;
pub mod groups;
pub mod memory;
pub mod operations;
pub mod projects;
pub mod skills;
pub mod threads;
pub mod workflows;
pub mod workforce;
