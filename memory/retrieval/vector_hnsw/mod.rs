//! Vector (dense embedding) retrieval via HNSW-backed KNN.
mod plugin;
mod retriever;

pub use plugin::VectorHnswPlugin;
pub use retriever::VectorHnswRetriever;
