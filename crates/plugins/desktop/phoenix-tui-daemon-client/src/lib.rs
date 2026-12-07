#![forbid(unsafe_code)]
//! Daemon client extracted from `phoenix-agent-terminal-ui`.
//! `direct_transport` is included alongside it because the two modules are
//! mutually dependent. The parent re-exports both under their historical paths.

pub mod daemon_client;
pub mod direct_transport;
