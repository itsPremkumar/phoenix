//! HTTP route modules.
//!
//! Each module owns one domain. The shared [`crate::AppState`] carries the services every
//! route needs, and [`crate::Principal`] is the resolved identity of the caller.

pub mod assistants;
pub mod agent_memory;
pub mod audit;
pub mod adaptive;
pub mod apex;
pub mod company;
pub mod operator;
pub mod peers;
pub mod arena;
pub mod auth;
pub mod batches;
pub mod automations;
pub mod capability_mesh;
pub mod captures;
pub mod checkpoints;
pub mod contracts;
pub mod context_windows;
pub mod effects;
pub mod experience;
pub mod experts;
pub mod engines;
pub mod estop;
pub mod evolution;
pub mod evolution_adaptive;
pub mod groups;
pub mod groups_nested;
pub mod hashline;
pub mod harness;
pub mod inventory;
pub mod invariants;
pub mod letta;
pub mod lifecycle;
pub mod memory;
pub mod mods;
pub mod operations;
pub mod project_instructions;
pub mod projects;
pub mod recipes;
pub mod quality;
pub mod repair;
pub mod repo_map;
pub mod repo_twin;
pub mod sessions;
pub mod skills;
pub mod threads;
pub mod tool_permissions;
pub mod webhooks;
pub mod war_rooms;
pub mod workflows;
pub mod workforce;
pub mod world;
