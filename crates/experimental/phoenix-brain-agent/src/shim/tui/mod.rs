//! TUI shim — the plan-mode documents and the small TUI-side helpers the
//! ported services still reference.
//!
//! The upstream OpenCrabs TUI is an interactive surface; the port keeps the
//! pure logic (plan documents, ledger scanning, onboarding state) because
//! services and tools consume it, and defers the interactive parts.

pub mod app;
pub mod onboarding;
pub mod plan;
