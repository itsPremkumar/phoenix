#![forbid(unsafe_code)]
pub mod attachment_store;
pub mod bucket_store;

pub use phoenix_storage_artifacts::*;
pub use phoenix_surreal_engine::{config, engine, error};
pub use phoenix_surreal_engine::{
    optional, record_id, value, Db, Param, SurrealEngine, SurrealError, SurrealResult,
};
