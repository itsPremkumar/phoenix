//! SurrealDB backend — the ONLY storage engine implemented in this project.
//!
//! Provides the `PluginBackend` contract over an embedded SurrealDB (RocksDB /
//! Mem / File engine), plus graph relations, vector embeddings, tri-temporal
//! validity, lexical (FULLTEXT/BM25), and recall/decision/response traces.
//! Retrieval plugins (`retrieval/*`) are built on the public query helpers here.

mod backend;
mod graph;
mod plugin;
mod schema;
mod temporal;
mod vector;

pub use backend::SurrealDbBackend;
pub use plugin::SurrealDbPlugin;

use std::sync::Arc;

use crate::core::Embedder;

/// Construct the default SurrealDB backend (in-memory engine, no embedder).
pub fn in_memory(embedder: Option<Arc<dyn Embedder>>) -> SurrealDbBackend {
    SurrealDbBackend::in_memory(embedder)
}

/// Construct a SurrealDB backend on a local RocksDB directory.
pub fn rocksdb(path: &str, embedder: Option<Arc<dyn Embedder>>) -> SurrealDbBackend {
    SurrealDbBackend::rocksdb(path, embedder)
}
