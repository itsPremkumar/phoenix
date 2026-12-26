#![forbid(unsafe_code)]
pub mod config;
pub mod connection;
mod contracts;
pub mod error;

pub use config::{ConnectionTuning, SurrealConfig, SurrealEndpoint};
pub use connection as engine;
pub use connection::*;
pub use contracts::{StorageHealthRepository, LOCAL_OWNER_SCOPE};
pub use error::{SurrealError, SurrealResult};
pub use phoenix_storage_schema::execution_schema;
pub use phoenix_storage_schema::schema;
