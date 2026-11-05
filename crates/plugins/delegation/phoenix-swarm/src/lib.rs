//! Phoenix Swarm — secure, self-organizing multi-worker execution for Phoenix.
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]
//!
//! This crate implements the remaining swarm capabilities called out in the integration
//! plan: authenticated worker identity, fenced and reclaim-safe task leases, complete
//! SQLite/SurrealDB storage parity, typed peer messaging, a provenance-rich shared
//! blackboard, self-organizing plan proposals, operator telemetry, and an audited operator
//! API.
//!
//! Design center: every feature talks to one storage contract ([`storage::SwarmStore`]), so
//! the scheduler, lease reconciler, and operator API never learn which database is
//! underneath. A worker is never trusted by `worker_id` in a request body — it presents a
//! short-lived, scoped, rotatable credential, and every state-changing request is stamped
//! with a fencing token so a worker that lost its lease cannot silently corrupt state.
//!
//! ```rust,no_run
//! use std::sync::Arc;
//! use phoenix_swarm::{SwarmConfig, storage::{SwarmStore, MemorySwarmStore}, identity::IdentityService};
//! # async fn example() -> anyhow::Result<()> {
//! let store: Arc<dyn SwarmStore> = Arc::new(MemorySwarmStore::new());
//! store.migrate().await?;
//! let config = Arc::new(SwarmConfig::default());
//! let identity = IdentityService::new(store.clone(), config, "test-secret");
//! # Ok(()) }
//! ```

pub mod config;
pub mod context;
pub mod error;
pub mod identity;
pub mod lease;
pub mod messaging;
pub mod planning;
pub mod plugin;
pub mod recovery;
pub mod storage;
pub mod swarms;
#[cfg(feature = "server")]
pub mod swarms_plugin;
pub mod telemetry;
pub mod types;

#[cfg(feature = "server")]
pub mod api;

// --- Commonly used re-exports ---------------------------------------------
pub use config::SwarmConfig;
pub use error::{Result, SwarmError};
pub use storage::{MemorySwarmStore, SwarmStore};
pub use types::*;

pub use context::Blackboard;
pub use identity::IdentityService;
pub use lease::LeaseService;
pub use messaging::MessagingService;
pub use planning::PlanningService;
pub use plugin::{SwarmConfigService, SwarmPlugin, SwarmPluginSettings, SwarmStoreService};
#[cfg(feature = "server")]
pub use swarms_plugin::SwarmsApiPlugin;
pub use telemetry::{SwarmMetrics, Telemetry};

#[cfg(feature = "server")]
pub use api::{router, SwarmApiState};
