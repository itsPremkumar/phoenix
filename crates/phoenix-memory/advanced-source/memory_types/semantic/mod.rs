//! Semantic memory — kind `Semantic`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Semantic, SemanticKind };
pub use plugin::SemanticPlugin;
pub use store::SemanticStore;
