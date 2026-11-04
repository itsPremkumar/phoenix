//! Workforce bot profile and kill switch state machines, backed by `phoenix-bot`.

pub use phoenix_bot::domain::bot::{BotPatch, BotProfile, BotState, BotTransitionRequest};
pub use phoenix_bot::domain::kill_switch::KillSwitchState;
