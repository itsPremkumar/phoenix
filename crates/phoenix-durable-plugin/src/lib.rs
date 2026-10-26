//! The Phoenix plugin bridge: the whole durable harness activates as one
//! linked `PhoenixPlugin` (id `phoenix.durable`), reading its settings from
//! `[plugins."phoenix.durable".settings]` in the Phoenix config.

pub mod plugin;

pub use plugin::{DurablePlugin, DurablePluginSettings};
