//! The Phoenix network proxy: default-deny HTTP CONNECT and absolute-form filtering with a host
//! allowlist, plus the proxy environment a sandboxed child is started with.
//!
//! Scope: this is the slice the sandbox integration needs today — an allowlisting forward proxy
//! for HTTP and TLS tunnels, with Codex-shaped denial responses (`403` plus an `x-proxy-error`
//! reason header and a JSON or text body). SOCKS5, MITM interception and UDP are not implemented
//! yet and are recorded as divergences in the parity program.

pub mod env;
pub mod matcher;
pub mod server;

pub use matcher::{normalize_host, HostMatcher, NetworkHosts};
pub use server::{start_proxy, ProxyConfig, ProxyHandle, ProxyServer};
