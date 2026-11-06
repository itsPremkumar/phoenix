//! Phoenix CLI library exports.

pub mod cli;
pub mod commands;
pub mod cognitive;
pub mod config;
pub mod governance;
pub mod ops;
pub mod server;
pub mod workspace;

pub use self::cognitive::*;
pub use self::config::*;
pub use self::governance::*;
pub use self::ops::*;
pub use self::server::*;
pub use self::workspace::*;
