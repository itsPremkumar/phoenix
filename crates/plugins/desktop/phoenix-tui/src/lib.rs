//! `phoenix-tui` — the consolidated terminal-UI layer, merged from the former
//! `phoenix-tui-style`, `phoenix-tui-render`, `phoenix-tui-permissions`,
//! `phoenix-tui-session-picker`, `phoenix-tui-usage-overlay`,
//! `phoenix-tui-visual-debug`, `phoenix-terminal-detection`,
//! `phoenix-terminal-tool-display`, `phoenix-terminal-workspace`,
//! `phoenix-ansi-escape` and `phoenix-palette` crates (see
//! `docs/CRATE_CONSOLIDATION_PLAN.md`, Tier 3 #12). The old crate names remain
//! as compatibility shims re-exporting these modules.
//!
//! Modules:
//! - [`style`] — TUI styling primitives (theme-aware colors and widgets).
//! - [`render`] — the TUI renderer: chrome, layout, memory and swarm tiles.
//! - [`permissions`] — permission prompts and approval UI.
//! - [`session_picker`] — interactive session selection.
//! - [`usage_overlay`] — the usage/telemetry overlay.
//! - [`visual_debug`] — TUI visual-debug capture and replay.
//! - [`terminal_detection`] — terminal capability detection.
//! - [`terminal_tool_display`] — terminal rendering of tool activity.
//! - [`terminal_workspace`] — the terminal workspace map.
//! - [`ansi_escape`] — ANSI escape-sequence helpers.
//! - [`palette`] — colour tokens, themes and contrast math.
//! - [`transcript`] — the interactive transcript surface (rows, composer,
//!   themes, keymap) a terminal driver renders.

pub mod ansi_escape;
pub mod palette;
pub mod permissions;
pub mod render;
pub mod session_picker;
pub mod style;
pub mod terminal_detection;
pub mod terminal_tool_display;
pub mod terminal_workspace;
pub mod transcript;
pub mod usage_overlay;
pub mod visual_debug;
