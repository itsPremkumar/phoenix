//! Confidence memory — kind `Confidence`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Confidence, ConfidenceKind };
pub use plugin::ConfidencePlugin;
pub use store::ConfidenceStore;
