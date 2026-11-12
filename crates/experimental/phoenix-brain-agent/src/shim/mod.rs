//! Shims standing in for the sibling modules the OpenCrabs brain expects.
//!
//! `utils`, `config`, `services`, `memory`, `decisions` and `tui::plan` are
//! verbatim ports of the upstream OpenCrabs modules (paths rewritten to this
//! crate). `db` is NOT a port: the SQLite layer is re-implemented on Phoenix's
//! SurrealDB engine, per the house rule that SurrealDB is the only database.
//! `channels` is a minimal shim for the outbound-notification surfaces the
//! brain calls.

pub mod channels;
pub mod cli;
pub mod config;
pub mod cron;
pub mod db;
pub mod decisions;
pub mod memory;
pub mod services;
pub mod tui;
pub mod usage;
pub mod utils;
