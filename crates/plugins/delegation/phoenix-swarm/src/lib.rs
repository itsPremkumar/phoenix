#![forbid(unsafe_code)]
#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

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
