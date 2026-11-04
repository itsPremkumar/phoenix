//! Shared memory — kind `Shared`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Shared, SharedKind };
pub use plugin::SharedPlugin;
pub use store::SharedStore;
