//! Long-term memory — kind `LongTerm`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ LongTerm, LongTermKind };
pub use plugin::LongTermPlugin;
pub use store::LongTermStore;
