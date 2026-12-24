#![forbid(unsafe_code)]
pub mod changefeed;
pub mod live_hub;

pub use phoenix_surreal_engine::{config, error};
// The engine crate exposes this module as `connection`; the moved files use the
// old crate's `crate::engine` path, so re-export it under that name.
pub use phoenix_surreal_engine::connection as engine;
pub use phoenix_surreal_engine::{
    optional, record_id, value, Db, Param, SurrealEngine, SurrealError, SurrealResult,
};
