use std::path::PathBuf;

use crate::config::opencrabs_home;

pub struct OnboardingState;

impl OnboardingState {
    fn state_path() -> PathBuf {
        opencrabs_home().join("onboarding.json")
    }

    pub fn mark_completed() -> std::io::Result<()> {
        let path = Self::state_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, "{\"completed\": true}\n")
    }

    pub fn is_completed() -> bool {
        std::fs::read_to_string(Self::state_path())
            .map(|text| text.contains("\"completed\""))
            .unwrap_or(false)
    }
}
