#![forbid(unsafe_code)]
pub mod attachment_store;
pub mod bucket_store;

pub use phoenix_surreal_engine::{config, engine, error};
pub use phoenix_surreal_engine::{SurrealEngine, SurrealError, SurrealResult, Db, Param, value, optional, record_id};
pub use phoenix_storage_artifacts::*;
