//! Project memory — kind `Project`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Project, ProjectKind };
pub use plugin::ProjectPlugin;
pub use store::ProjectStore;
