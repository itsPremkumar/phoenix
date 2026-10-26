//! Event memory — kind `Event`, tier `Episodic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Event, EventKind };
pub use plugin::EventPlugin;
pub use store::EventStore;
