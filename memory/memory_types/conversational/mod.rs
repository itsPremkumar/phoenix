//! Conversational memory — kind `Conversational`, tier `Episodic`.
mod model;
mod plugin;
mod store;
#[cfg(test)]
mod tests;

pub use model::{ Conversational, ConversationalKind };
pub use plugin::ConversationalPlugin;
pub use store::ConversationalStore;
