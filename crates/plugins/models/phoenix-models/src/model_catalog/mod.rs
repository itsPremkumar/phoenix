pub mod bundled;
pub mod cache;
pub mod compat;
pub mod fetch;
pub mod offline;
pub mod pinning;
pub mod phoenix_inference;
pub mod schema;
pub mod transports;

mod chain;

pub use chain::{ModelCatalog, PhoenixCredentials, RefreshTrigger};
pub use phoenix_agent_types::ai::Model;

pub const CATALOG_REFRESH_INTERVAL_MS: u64 = 60 * 60_000;
