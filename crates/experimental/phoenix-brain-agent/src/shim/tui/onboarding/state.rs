//! Onboarding state — the persisted first-run flag.
//!
//! The interactive TUI runs provisioning on first launch; every other
//! surface (tools, installers) needs to mark it complete so a later TUI
//! launch goes straight to chat instead of provisioning twice.

use std::path::PathBuf;

use crate::config::opencrabs_home;

/// The persisted onboarding flag.
pub struct OnboardingState;

impl OnboardingState {
    fn state_path() -> PathBuf {
        opencrabs_home().join("onboarding.json")
    }

    /// Persist `{"completed": true}` so provisioning never re-runs.
    pub fn mark_completed() -> std::io::Result<()> {
        let path = Self::state_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, "{\"completed\": true}\n")
    }

    /// Whether onboarding has been completed.
    pub fn is_completed() -> bool {
        std::fs::read_to_string(Self::state_path())
            .map(|text| text.contains("\"completed\""))
            .unwrap_or(false)
    }
}
