//! Knowledge memory — kind `Knowledge`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Knowledge, KnowledgeKind };
pub use plugin::KnowledgePlugin;
pub use store::KnowledgeStore;
