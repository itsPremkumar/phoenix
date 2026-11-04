//! Exact keyed lookup — deterministic ID/key fetch, no model involved.
mod plugin;
mod retriever;

pub use plugin::ExactKeyedPlugin;
pub use retriever::ExactKeyedRetriever;
