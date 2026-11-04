//! Negative memory — kind `Negative`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Negative, NegativeKind };
pub use plugin::NegativePlugin;
pub use store::NegativeStore;
