//! Hybrid retrieval: reciprocal rank fusion (RRF, k=60) of lexical + vector.
mod plugin;
mod retriever;

pub use plugin::HybridRrfPlugin;
pub use retriever::HybridRrfRetriever;
