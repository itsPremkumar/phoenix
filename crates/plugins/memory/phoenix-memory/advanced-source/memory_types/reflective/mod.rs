//! Reflective memory — kind `Reflective`, tier `Episodic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Reflective, ReflectiveKind };
pub use plugin::ReflectivePlugin;
pub use store::ReflectiveStore;
