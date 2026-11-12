//! What a bot owns of the world it works in: its memory, its skills, its model
//! and its tools.
//!
//! Each of the four is a *rule* the bot owns — which partition the memories
//! live in, which skills the bot may use, which model it runs on, which
//! toolsets it may reach — and each of the four is answered by an engine that
//! already exists: the memory service, the skill library, the model catalog
//! and the tool registry.
//!
//! So this module does not reimplement them. It says which one the bot uses.

pub mod memory;
pub mod models;
pub mod skills;
pub mod tools;

pub use memory::BotMemoryScope;
pub use models::ResolvedBotModel;
pub use skills::BotSkillBinding;
pub use tools::BotToolBinding;
