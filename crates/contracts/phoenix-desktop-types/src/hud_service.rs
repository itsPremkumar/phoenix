//! The shared service handle a HUD plugin registers for the control
//! session.

use std::sync::Arc;

use crate::hud::Hud;

/// Service name under which the native HUD is registered.
pub const HUD_SERVICE: &str = "phoenix.desktop.hud";

/// HUD handle registered by the native HUD plugin.
///
/// The control session resolves this service from the plugin context and
/// presents scenes and review prompts through it. It lives in the contracts
/// crate so the registering and the consuming plugin share one type without
/// depending on each other, the same shape as
/// [`DriverService`](crate::DriverService).
#[derive(Clone)]
pub struct HudService {
    hud: Arc<dyn Hud>,
}

impl HudService {
    /// Wrap one HUD implementation.
    #[must_use]
    pub fn new(hud: Arc<dyn Hud>) -> Self {
        Self { hud }
    }

    /// The wrapped HUD.
    #[must_use]
    pub fn hud(&self) -> Arc<dyn Hud> {
        Arc::clone(&self.hud)
    }
}

impl std::fmt::Debug for HudService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("HudService").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::hud::Hud;
    use crate::testing::FakeHud;

    use super::{HudService, HUD_SERVICE};

    #[test]
    fn the_service_exposes_the_hud_it_was_built_with() {
        let hud: Arc<dyn Hud> = Arc::new(FakeHud::new());
        let service = HudService::new(Arc::clone(&hud));

        assert!(Arc::ptr_eq(&service.hud(), &hud));
        assert_eq!(HUD_SERVICE, "phoenix.desktop.hud");
        assert!(format!("{service:?}").contains("HudService"));
    }
}
