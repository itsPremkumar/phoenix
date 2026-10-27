//! Spatial memory — kind `Spatial`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Spatial, SpatialKind };
pub use plugin::SpatialPlugin;
pub use store::SpatialStore;
