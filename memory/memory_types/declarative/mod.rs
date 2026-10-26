//! Declarative memory — kind `Declarative`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Declarative, DeclarativeKind };
pub use plugin::DeclarativePlugin;
pub use store::DeclarativeStore;
