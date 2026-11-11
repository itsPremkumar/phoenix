//! Local shim for the tiny slice of the upstream config/paths crates that
//! this port needs: resolving the product home directory (the single call
//! site is [`crate::palette::user_theme::user_themes_dir`]).
//!
//! The resolution logic is the workspace-canonical
//! [`phoenix_agent_types::platform::dirs::codewhale_home`] — the byte-identical
//! copy that used to live here (and in `phoenix-lane`) moved there so the
//! rules and messages cannot drift apart. This shim keeps the crate's
//! `Result<_, String>` surface.

use std::path::PathBuf;

/// Resolve the canonical product home directory. Errors carry the reason as
/// a plain message, matching this crate's `Result<_, String>` surface.
pub fn codewhale_home() -> Result<PathBuf, String> {
    phoenix_agent_types::platform::dirs::codewhale_home()
}
