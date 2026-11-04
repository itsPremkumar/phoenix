//! Persona / self memory — kind `Persona`, tier `Semantic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Persona, PersonaKind };
pub use plugin::PersonaPlugin;
pub use store::PersonaStore;
