//! Goal memory — kind `Goal`, tier `Prospective`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Goal, GoalKind };
pub use plugin::GoalPlugin;
pub use store::GoalStore;
