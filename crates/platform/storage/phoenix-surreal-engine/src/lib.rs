#![forbid(unsafe_code)]
pub mod config;
mod contracts;
pub mod error;
pub mod connection;

pub use contracts::{StorageHealthRepository, LOCAL_OWNER_SCOPE};
pub use config::{ConnectionTuning, SurrealConfig, SurrealEndpoint};
pub use connection as engine;
pub use connection::*;
pub use error::{SurrealError, SurrealResult};
pub use phoenix_storage_schema::schema;
pub use phoenix_storage_schema::execution_schema;
