//! The native HUD service key and the platform assembly behind it.
//!
//! The sized service handle is the shared contract
//! [`phoenix_desktop_types::hud_service::HudService`]: the composition
//! registers it under [`HUD_SERVICE`], and consumers look it up with their own
//! [`phoenix_plugin_sdk::ServiceKey`] instead of depending on this crate. This
//! module keeps what only the surface owner knows: the typed key of this
//! plugin and the liveness probe of the opened overlay window.

use std::sync::Arc;

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
use phoenix_desktop_types::hud::Hud;
pub use phoenix_desktop_types::hud_service::{HudService, HUD_SERVICE};
use phoenix_plugin_sdk::ServiceKey;

#[cfg(windows)]
use crate::surface::HudSurface;

/// Typed key of the native HUD service.
pub const HUD_SERVICE_KEY: ServiceKey<HudService> = ServiceKey::new(HUD_SERVICE);

/// Liveness probe of the opened overlay window.
type HealthProbe = Arc<dyn Fn() -> bool + Send + Sync>;

/// The opened platform HUD: the registered service and its liveness probe.
pub struct PlatformHud {
    service: Arc<HudService>,
    health: Option<HealthProbe>,
}

impl PlatformHud {
    /// Combine one service handle with an optional liveness probe.
    fn with_health(service: Arc<HudService>, health: Option<HealthProbe>) -> Self {
        Self { service, health }
    }

    /// Open the platform HUD covering `bounds`.
    ///
    /// # Errors
    ///
    /// Returns [`OverlayError`] when the platform has no overlay backend or
    /// the window cannot be opened; see [`HudSurface::open`].
    #[cfg(windows)]
    pub fn open(bounds: Rect) -> Result<Self, OverlayError> {
        let surface = Arc::new(HudSurface::open(bounds)?);
        let window = Arc::clone(&surface);
        let health: HealthProbe = Arc::new(move || window.is_running());
        let hud: Arc<dyn Hud> = surface;
        Ok(Self::with_health(
            Arc::new(HudService::new(hud)),
            Some(health),
        ))
    }

    /// Open the platform HUD covering `bounds`.
    ///
    /// A platform without a native overlay window still registers the
    /// fail-closed [`UnsupportedHud`](crate::surface::UnsupportedHud), so
    /// consumers get one uniform lookup; it has no window, hence no liveness
    /// probe.
    ///
    /// # Errors
    ///
    /// This placeholder never fails.
    #[cfg(not(windows))]
    pub fn open(_bounds: Rect) -> Result<Self, OverlayError> {
        let hud: Arc<dyn Hud> = Arc::new(crate::surface::UnsupportedHud::new());
        Ok(Self::with_health(Arc::new(HudService::new(hud)), None))
    }

    /// The service handle to register.
    #[must_use]
    pub fn service(&self) -> Arc<HudService> {
        Arc::clone(&self.service)
    }

    /// Whether the overlay window is still alive.
    ///
    /// A HUD without a liveness probe reports healthy while it is registered.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.health.as_ref().is_none_or(|probe| probe())
    }
}

impl std::fmt::Debug for PlatformHud {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PlatformHud")
            .field("service", &self.service)
            .field("probed", &self.health.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use phoenix_desktop_types::hud::Hud;
    use phoenix_desktop_types::hud_service::{HudService, HUD_SERVICE};
    use phoenix_desktop_types::testing::FakeHud;

    use super::{PlatformHud, HUD_SERVICE_KEY};

    #[test]
    fn the_service_key_names_the_shared_contract() {
        assert_eq!(HUD_SERVICE_KEY.name(), HUD_SERVICE);
        assert_eq!(HUD_SERVICE, "phoenix.desktop.hud");
    }

    #[test]
    fn the_platform_hud_reports_the_health_of_its_backend() {
        let alive = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&alive);
        let hud: Arc<dyn Hud> = Arc::new(FakeHud::new());
        let service = Arc::new(HudService::new(hud));
        let platform = PlatformHud::with_health(
            Arc::clone(&service),
            Some(Arc::new(move || flag.load(Ordering::Relaxed))),
        );
        assert!(Arc::ptr_eq(&platform.service(), &service));
        assert!(platform.is_healthy());
        alive.store(false, Ordering::Relaxed);
        assert!(!platform.is_healthy());

        let unprobed = PlatformHud::with_health(service, None);
        assert!(unprobed.is_healthy());
    }
}
