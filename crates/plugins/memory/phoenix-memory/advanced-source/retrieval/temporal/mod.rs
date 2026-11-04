//! Temporal retrieval: "what was true at time T" via tri-temporal validity.
mod plugin;
mod retriever;

pub use plugin::TemporalPlugin;
pub use retriever::TemporalRetriever;
