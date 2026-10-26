//! Affective memory — kind `Affective`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Affective, AffectiveKind };
pub use plugin::AffectivePlugin;
pub use store::AffectiveStore;
