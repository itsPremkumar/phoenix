//! `phoenix-utils` — shared Phoenix utilities, consolidated from the former
//! `phoenix-utils-absolute-path`, `phoenix-utils-critical-path`,
//! `phoenix-utils-home-dir`, `phoenix-utils-rustls-provider`,
//! `phoenix-async-utils` and `phoenix-concurrency` crates (see
//! `docs/CRATE_CONSOLIDATION_PLAN.md`, Merge Group 12 / Tier 1 #1). The old
//! crate names remain as compatibility shims re-exporting these modules.
//!
//! Modules:
//! - [`absolute_path`] — `AbsolutePathBuf`, guaranteed-absolute normalized
//!   paths with guarded deserialization and platform aliases.
//! - [`async_utils`] — cancellation-aware async helpers and backoff.
//! - [`concurrency`] — the concurrency & scheduling engine (`concurrency.*`):
//!   priority intake, DAG scheduling, worker pools, leases, locks,
//!   backpressure, plugin.
//! - [`critical_path`] — persistent dependency paths and exclusive attribution
//!   over the observed turn interval.
//! - [`home_dir`] — home-directory resolution built on `absolute_path`.
//! - [`rustls_provider`] — the shared rustls crypto provider installation.
//! - [`text`] — character-safe truncation helpers (the canonical
//!   `truncate_chars` variants).
//! - [`multipart`] — canonical `multipart/form-data` body framing.

pub mod absolute_path;
pub mod async_utils;
pub mod concurrency;
pub mod critical_path;
pub mod home_dir;
pub mod multipart;
pub mod rustls_provider;
pub mod text;
