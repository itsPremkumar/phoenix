//! The `phoenix.desktop.hud` plugin: the native HUD service lifecycle.
//!
//! Activation opens the platform HUD - the native
//! [`HudSurface`](crate::surface::HudSurface) window on Windows, the
//! documented [`UnsupportedHud`](crate::surface::UnsupportedHud) elsewhere -
//! wraps it in a
//! [`HudService`] and registers that under [`HUD_SERVICE`]. The control
//! session resolves the HUD through the plugin context with
//! [`HUD_SERVICE_KEY`] instead of linking this crate.
//!
//! # The HUD is a process-wide singleton
//!
//! The native overlay is backed by a winit event loop, and winit allows one
//! event loop per process. Activation therefore claims a process-wide slot:
//! while a HUD surface is live, a second activation in the same process fails
//! with [`SURFACE_ALREADY_LIVE`] instead of starting a competing window.
//! Deactivation drops the plugin's service handle; the window thread closes
//! when the last handle is dropped. winit never resets its own event-loop
//! flag, so after a surface has been opened once, opening another one in the
//! same process fails at the platform layer even after deactivation - a
//! process restart is required for a new HUD.
//!
//! # Settings
//!
//! Activation reads optional [`HudSettings`] from the context settings
//! object. The bounds only size the hidden window before the first frame:
//! every presented [`phoenix_desktop_types::hud::HudScene`] repositions the
//! overlay to the scene's own bounds.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
#[cfg(not(windows))]
use phoenix_desktop_types::hud::Hud;
use phoenix_plugin_sdk::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginError, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::service::{HudService, HUD_SERVICE, HUD_SERVICE_KEY};
#[cfg(not(windows))]
use crate::surface::UnsupportedHud;

/// Plugin id of the desktop HUD.
///
/// The plugin and the service it registers share one stable name, so the id
/// is the service name from [`crate::service`].
pub const PLUGIN_ID: &str = HUD_SERVICE;

/// Capability the HUD declares in its manifest.
const CAPABILITY: &str = "desktop.hud";

/// Permission activation needs to register the HUD service.
const REGISTER_PERMISSION: &str = "services.register";

/// Message returned when a second HUD surface is activated in one process.
///
/// The HUD is a process-wide singleton because winit allows one event loop
/// per process; see the [module documentation](self).
pub const SURFACE_ALREADY_LIVE: &str =
    "the desktop HUD surface is a process-wide singleton and one is already live in this process: winit allows one event loop per process";

/// Initial overlay region used when the settings do not choose one.
///
/// The overlay starts hidden and every presented scene repositions it to the
/// scene's bounds, so this only sizes the window before the first frame.
pub const DEFAULT_HUD_BOUNDS: Rect = Rect {
    x: 0,
    y: 0,
    width: 1920,
    height: 1080,
};

/// Settings decoded from the plugin activation.
///
/// Missing fields keep their defaults, so an empty settings object opens the
/// overlay with [`DEFAULT_HUD_BOUNDS`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HudSettings {
    /// Initial overlay region in virtual-desktop pixels.
    pub bounds: Rect,
}

impl Default for HudSettings {
    fn default() -> Self {
        Self {
            bounds: DEFAULT_HUD_BOUNDS,
        }
    }
}

impl HudSettings {
    /// Decode settings JSON; missing fields keep their defaults.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the value is not a settings object or an
    /// unknown field is present.
    pub fn from_value(settings: &Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(settings.clone())
    }

    /// Check that the overlay bounds cover at least one pixel.
    ///
    /// # Errors
    ///
    /// Returns [`HudPluginError::Settings`] when the bounds are empty.
    pub fn validate(&self) -> Result<(), HudPluginError> {
        if self.bounds.is_valid() {
            return Ok(());
        }
        Err(HudPluginError::Settings(format!(
            "the overlay bounds must cover at least one pixel, got {:?}",
            self.bounds
        )))
    }
}

/// Failures of the HUD plugin lifecycle.
///
/// [`PhoenixPlugin`] reports failures as messages; this typed error is the
/// source of those messages and of the stable
/// [`SURFACE_ALREADY_LIVE`] singleton text.
#[derive(Debug, thiserror::Error)]
pub enum HudPluginError {
    /// Another HUD surface is live in this process.
    #[error("{}", SURFACE_ALREADY_LIVE)]
    SurfaceAlreadyLive,
    /// This plugin instance is already activated.
    #[error("the desktop HUD plugin is already activated")]
    AlreadyActivated,
    /// The plugin has not been activated.
    #[error("the desktop HUD plugin is not activated")]
    NotActivated,
    /// The window thread of the surface has stopped.
    #[error("the desktop HUD window thread has stopped")]
    SurfaceStopped,
    /// The context did not grant the registration permission.
    #[error("the desktop HUD plugin needs the `services.register` permission")]
    PermissionDenied,
    /// The settings are invalid.
    #[error("invalid desktop HUD settings: {0}")]
    Settings(String),
    /// The platform could not open the overlay.
    #[error("the desktop HUD surface could not be opened: {0}")]
    Open(OverlayError),
    /// The service registration was refused.
    #[error("the desktop HUD service could not be registered: {0}")]
    Register(PluginError),
}

impl From<HudPluginError> for String {
    /// The plugin SDK reports lifecycle failures as messages; this keeps the
    /// typed error as their single source.
    fn from(error: HudPluginError) -> Self {
        error.to_string()
    }
}

/// Process-wide claim of the single HUD surface.
///
/// winit allows one event loop per process, so at most one HUD surface may be
/// live. The claim is taken before the surface is opened and released when
/// the activated plugin drops it, which turns a concurrent second activation
/// into the clear typed [`HudPluginError::SurfaceAlreadyLive`] instead of a
/// half-created second window. See the [module documentation](self) for why a
/// later activation can still fail at the platform layer.
#[derive(Debug)]
struct SurfaceClaim;

impl SurfaceClaim {
    /// Claim the process-wide HUD slot.
    ///
    /// # Errors
    ///
    /// Returns [`HudPluginError::SurfaceAlreadyLive`] when another surface is
    /// live in this process.
    fn acquire() -> Result<Self, HudPluginError> {
        if SURFACE_LIVE.swap(true, Ordering::AcqRel) {
            return Err(HudPluginError::SurfaceAlreadyLive);
        }
        Ok(Self)
    }
}

impl Drop for SurfaceClaim {
    fn drop(&mut self) {
        SURFACE_LIVE.store(false, Ordering::Release);
    }
}

/// Whether a HUD surface is live in this process.
static SURFACE_LIVE: AtomicBool = AtomicBool::new(false);

/// One activated HUD, kept for the plugin lifetime.
#[derive(Debug)]
struct ActiveHud {
    /// Registered service handle; owns the surface through the HUD and its
    /// liveness probe.
    service: Arc<HudService>,
    /// Process-wide claim; dropped last, after the service handle.
    _claim: SurfaceClaim,
}

/// The desktop HUD plugin.
///
/// Activation registers a [`HudService`] under [`HUD_SERVICE`]; deactivation
/// drops it. One plugin instance holds at most one activated HUD, and one
/// process holds at most one HUD surface.
#[derive(Debug, Default)]
pub struct DesktopHudPlugin {
    /// Activated HUD, present from a successful activation to deactivation.
    state: Mutex<Option<ActiveHud>>,
}

impl DesktopHudPlugin {
    /// Create an inactive plugin.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lock the activation slot, recovering it if a holder panicked.
    fn state(&self) -> MutexGuard<'_, Option<ActiveHud>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Validate the context and register the HUD service.
    ///
    /// The permission is checked before the surface opens, so a refused
    /// activation never creates a window or claims the process singleton.
    fn install(&self, context: &PluginContext) -> Result<(), HudPluginError> {
        if !context.has_permission(REGISTER_PERMISSION) {
            return Err(HudPluginError::PermissionDenied);
        }
        let settings = HudSettings::from_value(context.settings())
            .map_err(|error| HudPluginError::Settings(error.to_string()))?;
        settings.validate()?;

        let mut state = self.state();
        if state.is_some() {
            return Err(HudPluginError::AlreadyActivated);
        }
        let claim = SurfaceClaim::acquire()?;
        let service = Arc::new(open_platform_hud(settings.bounds).map_err(HudPluginError::Open)?);
        context
            .register_service_key(&HUD_SERVICE_KEY, Arc::clone(&service))
            .map_err(HudPluginError::Register)?;
        *state = Some(ActiveHud {
            service,
            _claim: claim,
        });
        drop(state);
        tracing::info!(
            plugin = PLUGIN_ID,
            service = HUD_SERVICE,
            "desktop HUD service registered"
        );
        Ok(())
    }
}

#[async_trait]
impl PhoenixPlugin for DesktopHudPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("desktop", "hud"));
        manifest.capabilities.push(CAPABILITY.to_string());
        manifest
            .requested_permissions
            .insert(REGISTER_PERMISSION.to_string());
        manifest
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        let settings = HudSettings::from_value(settings)
            .map_err(|error| HudPluginError::Settings(error.to_string()))?;
        settings.validate().map_err(String::from)
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        self.install(&context).map_err(String::from)
    }

    async fn health_check(&self) -> Result<(), String> {
        let state = self.state();
        let Some(active) = state.as_ref() else {
            return Err(HudPluginError::NotActivated.to_string());
        };
        if active.service.is_healthy() {
            Ok(())
        } else {
            Err(HudPluginError::SurfaceStopped.to_string())
        }
    }

    async fn deactivate(&self) -> Result<(), String> {
        let released = self.state().take().is_some();
        tracing::info!(plugin = PLUGIN_ID, released, "desktop HUD service released");
        Ok(())
    }
}

/// Open the platform HUD: the native window on Windows, the documented
/// unsupported placeholder elsewhere.
///
/// # Errors
///
/// Returns [`OverlayError`] when the platform cannot create the overlay
/// window; the unsupported placeholder never fails.
#[cfg(windows)]
fn open_platform_hud(bounds: Rect) -> Result<HudService, OverlayError> {
    HudService::open(bounds)
}

/// Open the platform HUD: the native window on Windows, the documented
/// unsupported placeholder elsewhere.
///
/// # Errors
///
/// Returns [`OverlayError`] when the platform cannot create the overlay
/// window; the unsupported placeholder never fails.
#[cfg(not(windows))]
fn open_platform_hud(_bounds: Rect) -> Result<HudService, OverlayError> {
    let hud: Arc<dyn Hud> = Arc::new(UnsupportedHud::new());
    Ok(HudService::new(hud))
}

#[cfg(test)]
mod tests {
    use std::any::{Any, TypeId};
    use std::collections::{BTreeSet, HashMap};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use phoenix_plugin_sdk::{
        validate_manifest, ContextBackend, ErasedService, PhoenixPlugin, PhoenixTool,
        PluginActivation, PluginCategory, PluginContext, PluginError, PLUGIN_API_VERSION,
    };
    use tokio_util::sync::CancellationToken;

    use super::{
        DesktopHudPlugin, HudSettings, PLUGIN_ID, REGISTER_PERMISSION, SURFACE_ALREADY_LIVE,
    };
    use crate::service::{HudService, HUD_SERVICE, HUD_SERVICE_KEY};

    /// Lock `mutex`, recovering the guard if a test panicked while holding it.
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Minimal context backend: a service registry and a cancellation token.
    #[derive(Default)]
    struct TestBackend {
        services: Mutex<HashMap<(String, TypeId), ErasedService>>,
        cancellation: CancellationToken,
    }

    impl TestBackend {
        fn service<T: Any + Send + Sync>(&self, name: &str) -> Result<Arc<T>, PluginError> {
            let services = lock(&self.services);
            let value = services
                .get(&(name.to_owned(), TypeId::of::<T>()))
                .ok_or_else(|| PluginError::MissingService {
                    service: name.to_owned(),
                })?;
            Arc::downcast::<T>(Arc::clone(value)).map_err(|_| PluginError::ServiceTypeMismatch {
                service: name.to_owned(),
            })
        }
    }

    impl ContextBackend for TestBackend {
        fn register_service(
            &self,
            name: String,
            type_id: TypeId,
            value: ErasedService,
        ) -> Result<(), PluginError> {
            let mut services = lock(&self.services);
            let key = (name.clone(), type_id);
            if services.contains_key(&key) {
                return Err(PluginError::DuplicateService {
                    service: name,
                    owner: "test".into(),
                });
            }
            services.insert(key, value);
            Ok(())
        }

        fn register_tool(
            &self,
            _tool: Arc<dyn PhoenixTool>,
            _spec: phoenix_core::ToolSpec,
        ) -> Result<(), PluginError> {
            Err(PluginError::InvalidManifest(
                "the HUD registers no tools".into(),
            ))
        }

        fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
            let services = lock(&self.services);
            services
                .get(&(name.to_owned(), type_id))
                .cloned()
                .ok_or_else(|| PluginError::MissingService {
                    service: name.to_owned(),
                })
        }

        fn tool_names(&self) -> Vec<String> {
            Vec::new()
        }

        fn cancellation(&self) -> CancellationToken {
            self.cancellation.clone()
        }
    }

    /// Context with `grants` and the HUD service accessible.
    fn context(backend: &Arc<TestBackend>, grants: BTreeSet<String>) -> PluginContext {
        let backend: Arc<dyn ContextBackend> = backend.clone();
        PluginContext::from_backend(
            PLUGIN_ID,
            PluginActivation {
                grants,
                accessible_services: BTreeSet::from([HUD_SERVICE.to_string()]),
                ..PluginActivation::default()
            },
            backend,
        )
    }

    fn grants() -> BTreeSet<String> {
        BTreeSet::from([REGISTER_PERMISSION.to_string()])
    }

    #[test]
    fn the_manifest_declares_the_desktop_hud() -> Result<(), Box<dyn std::error::Error>> {
        let manifest = DesktopHudPlugin::new().manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.id, HUD_SERVICE);
        assert_eq!(manifest.api_version, PLUGIN_API_VERSION);
        assert_eq!(
            manifest.category,
            Some(PluginCategory::new("desktop", "hud"))
        );
        assert_eq!(manifest.capabilities, vec!["desktop.hud".to_string()]);
        assert_eq!(
            manifest.requested_permissions,
            BTreeSet::from([REGISTER_PERMISSION.to_string()]),
            "the HUD requests exactly the service registration permission"
        );
        validate_manifest(&manifest)?;
        Ok(())
    }

    #[test]
    fn settings_default_to_a_valid_overlay_region() -> Result<(), Box<dyn std::error::Error>> {
        let settings = HudSettings::from_value(&serde_json::json!({}))?;
        assert_eq!(settings, HudSettings::default());
        settings.validate()?;
        let empty = HudSettings::from_value(&serde_json::json!({
            "bounds": { "x": 0, "y": 0, "width": 0, "height": 0 }
        }))?;
        assert!(empty.validate().is_err());
        assert!(HudSettings::from_value(&serde_json::json!({ "unknown": 1 })).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn activation_without_the_service_permission_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(TestBackend::default());
        let context = context(&backend, BTreeSet::new());
        let plugin = DesktopHudPlugin::new();
        let Err(message) = plugin.activate(context).await else {
            return Err("activation without services.register must fail".into());
        };
        assert!(message.contains(REGISTER_PERMISSION), "{message}");
        assert!(plugin.health_check().await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn activation_registers_the_service_and_deactivation_releases_it(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(TestBackend::default());
        let context = context(&backend, grants());
        let plugin = DesktopHudPlugin::new();
        // Strict: the integration test proves this host opens the overlay, so
        // a failed activation is a real failure, never a skipped pass.
        plugin.activate(context.clone()).await?;
        plugin.health_check().await?;
        let resolved = context.service_key(&HUD_SERVICE_KEY)?;
        let registered = backend.service::<HudService>(HUD_SERVICE)?;
        assert!(Arc::ptr_eq(&resolved, &registered));

        let second = DesktopHudPlugin::new().activate(context.clone()).await;
        let Err(message) = second else {
            return Err("a second activation in one process must fail".into());
        };
        assert!(message.contains(SURFACE_ALREADY_LIVE), "{message}");

        plugin.deactivate().await?;
        assert!(plugin.health_check().await.is_err());
        // Deactivation is idempotent.
        plugin.deactivate().await?;
        Ok(())
    }
}
