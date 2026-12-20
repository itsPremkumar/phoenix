//! Sized plugin-service handle for the native HUD.
//!
//! The control session resolves the HUD through the plugin context rather
//! than depending on this crate: the composition registers a [`HudService`]
//! under [`HUD_SERVICE`], and consumers look it up with [`HUD_SERVICE_KEY`].
//! [`phoenix_desktop_types::Hud`] is a trait object, so the `Arc<dyn Hud>`
//! travels inside this sized newtype - the same shape as the other
//! trait-object services in the plugin SDK.

use std::sync::Arc;

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
use phoenix_desktop_types::hud::Hud;
use phoenix_plugin_sdk::ServiceKey;

use crate::surface::HudSurface;

/// Service name under which the native HUD is registered.
pub const HUD_SERVICE: &str = "phoenix.desktop.hud";

/// Typed key of the native HUD service.
pub const HUD_SERVICE_KEY: ServiceKey<HudService> = ServiceKey::new(HUD_SERVICE);

/// Liveness probe carried by a service with a window backend.
type HealthProbe = Arc<dyn Fn() -> bool + Send + Sync>;

/// Sized handle carrying `Arc<dyn Hud>` as a plugin service.
#[derive(Clone)]
pub struct HudService {
    hud: Arc<dyn Hud>,
    health: Option<HealthProbe>,
}

impl HudService {
    /// Wrap one HUD implementation.
    ///
    /// The service reports itself healthy while it is registered: an
    /// implementation without a window backend has no liveness to probe.
    #[must_use]
    pub fn new(hud: Arc<dyn Hud>) -> Self {
        Self { hud, health: None }
    }

    /// Wrap one HUD implementation with a liveness probe.
    pub(crate) fn with_health(hud: Arc<dyn Hud>, health: HealthProbe) -> Self {
        Self {
            hud,
            health: Some(health),
        }
    }

    /// Open the native overlay surface covering `bounds`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] when the platform has no overlay backend or
    /// the window cannot be opened; see [`HudSurface::open`].
    pub fn open(bounds: Rect) -> Result<Self, OverlayError> {
        let surface = Arc::new(HudSurface::open(bounds)?);
        let window = Arc::clone(&surface);
        let health: HealthProbe = Arc::new(move || window.is_running());
        let hud: Arc<dyn Hud> = surface;
        Ok(Self::with_health(hud, health))
    }

    /// Whether the wrapped HUD backend is still alive.
    ///
    /// A service without a probe reports healthy while it is registered.
    #[must_use]
    pub(crate) fn is_healthy(&self) -> bool {
        self.health.as_ref().is_none_or(|probe| probe())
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use phoenix_desktop_types::testing::FakeHud;

    use super::{HudService, HUD_SERVICE, HUD_SERVICE_KEY};

    #[test]
    fn the_service_exposes_the_hud_it_was_built_with() {
        let hud = Arc::new(FakeHud::new());
        let service = HudService::new(hud);
        assert!(Arc::strong_count(&service.hud()) >= 2);
        assert_eq!(HUD_SERVICE_KEY.name(), HUD_SERVICE);
        assert!(format!("{service:?}").contains("HudService"));
    }

    #[test]
    fn the_service_reports_the_health_of_its_backend() {
        let alive = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&alive);
        let service = HudService::with_health(
            Arc::new(FakeHud::new()),
            Arc::new(move || flag.load(Ordering::Relaxed)),
        );
        assert!(service.is_healthy());
        alive.store(false, Ordering::Relaxed);
        assert!(!service.is_healthy());
        assert!(HudService::new(Arc::new(FakeHud::new())).is_healthy());
    }
}
