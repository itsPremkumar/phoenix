//! Parametric memory — kind `Parametric`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Parametric, ParametricKind };
pub use plugin::ParametricPlugin;
pub use store::ParametricStore;
