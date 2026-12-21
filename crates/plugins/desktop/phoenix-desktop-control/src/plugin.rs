//! The `phoenix.desktop.control` plugin: session owner, tools and services.
//!
//! Activation resolves the driver service registered by the native desktop
//! plugin, spawns the control session and the takeover listener, and registers
//! the `computer_observe`/`computer_act` tools plus a [`ControlService`] that
//! other plugins and host routes reach the session through.
//!
//! The HUD is optional: when the native HUD plugin registered its service the
//! owner presents review prompts through it, otherwise the session keeps the
//! fail-closed [`NoReviewHud`] and never confirms a destructive action.
//!
//! The host activation must grant the manifest's requested permissions and
//! list `phoenix.desktop.driver` in its accessible services; mounting a
//! plugin without them is rejected by the plugin host.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use phoenix_desktop_types::{
    Accessibility, DriverService, Hud, HudEvent, HudScene, HudService, OverlayError, SafetyPolicy,
    HUD_SERVICE,
};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginError, PluginManifest, ServiceKey,
};
use phoenix_storage_facade::{DESKTOP_REPOSITORY_SERVICE, DESKTOP_REPOSITORY_SERVICE_KEY};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::owner::{ControlHandle, Owner};
use crate::records::RecordsHealth;
use crate::takeover::Takeover;
use crate::tools::{
    ComputerActTool, ComputerObserveTool, ComputerSessionResumeTool, ComputerSessionStatusTool,
    ComputerSessionStopTool, DesktopAnnotateTool,
};

/// Plugin id of the desktop control session.
pub const PLUGIN_ID: &str = "phoenix.desktop.control";

/// Service name under which [`ControlService`] is registered.
pub const CONTROL_SERVICE: &str = "phoenix.desktop.control";

/// Service name under which the native plugin registers [`DriverService`].
const DRIVER_SERVICE: &str = "phoenix.desktop.driver";

/// Typed key of the driver service.
const DRIVER_SERVICE_KEY: ServiceKey<DriverService> = ServiceKey::new(DRIVER_SERVICE);

/// Typed key of the optional native HUD service.
const HUD_SERVICE_KEY: ServiceKey<HudService> = ServiceKey::new(HUD_SERVICE);

/// Settings decoded from the plugin activation.
///
/// Missing fields keep their defaults, so an empty settings object runs the
/// session with [`SafetyPolicy::default`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ControlSettings {
    /// Safety policy applied to every action of the session.
    pub safety: SafetyPolicy,
}

impl ControlSettings {
    /// Decode settings JSON; missing fields keep their defaults.
    ///
    /// # Errors
    ///
    /// Returns the serde error when the value is not a settings object.
    pub fn from_value(settings: &Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(settings.clone())
    }

    /// Check the policy's limit values.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`](phoenix_desktop_types::ControlError::InvalidRequest)
    /// when the rate limit is zero, the deadband is negative or an allowed
    /// window entry is blank.
    pub fn validate(&self) -> Result<(), phoenix_desktop_types::ControlError> {
        self.safety.validate()
    }
}

/// Fail-closed HUD used when no native overlay service is available.
///
/// It presents nothing and yields no events, so a destructive action can
/// never be confirmed: the owner refuses it instead of auto-confirming. This
/// is the Phase 1 state until the native HUD plugin registers an overlay
/// service.
#[derive(Debug, Default)]
pub struct NoReviewHud;

impl NoReviewHud {
    /// Create the HUD.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Hud for NoReviewHud {
    fn present(&self, _scene: HudScene) -> Result<(), OverlayError> {
        Err(OverlayError::Unsupported(
            "no desktop HUD is registered".into(),
        ))
    }

    fn events(&self) -> mpsc::Receiver<HudEvent> {
        let (sender, receiver) = mpsc::channel(1);
        // Dropping the sender closes the stream: the owner sees no events.
        drop(sender);
        receiver
    }

    fn hide_for_capture(&self) -> Result<(), OverlayError> {
        // Nothing is drawn, so nothing needs excluding from a capture.
        Ok(())
    }

    fn restore_after_capture(&self) -> Result<(), OverlayError> {
        Ok(())
    }
}

/// Resolve the optional native HUD service.
///
/// A missing or not-accessible HUD service is the documented fallback: the
/// session runs with the fail-closed [`NoReviewHud`], which presents nothing
/// and yields no events, so a destructive action can never be confirmed. A
/// service registered under the HUD name with the wrong type is a real
/// configuration error and fails activation instead of silently degrading.
///
/// # Errors
///
/// Returns a message when the service exists but cannot be resolved for a
/// reason other than being absent or inaccessible.
fn resolve_hud(context: &PluginContext) -> Result<Arc<dyn Hud>, String> {
    match context.service_key(&HUD_SERVICE_KEY) {
        Ok(service) => Ok(service.hud()),
        Err(PluginError::ServiceAccessDenied { .. } | PluginError::MissingService { .. }) => {
            tracing::info!(
                plugin = PLUGIN_ID,
                service = HUD_SERVICE,
                "the desktop HUD is not registered; the session runs without a review overlay"
            );
            Ok(Arc::new(NoReviewHud::new()))
        }
        Err(error) => Err(format!(
            "desktop control could not resolve the desktop HUD service `{HUD_SERVICE}`: {error}"
        )),
    }
}

/// Handle other plugins and host routes use to reach the control session.
#[derive(Debug, Clone)]
pub struct ControlService {
    control: ControlHandle,
}

impl ControlService {
    /// Wrap the owner's control handle.
    #[must_use]
    pub fn new(control: ControlHandle) -> Self {
        Self { control }
    }

    /// The shared control handle.
    #[must_use]
    pub fn control(&self) -> ControlHandle {
        self.control.clone()
    }
}

/// The desktop control plugin.
#[derive(Debug, Default)]
pub struct DesktopControlPlugin {
    session: Mutex<Option<ControlHandle>>,
}

impl DesktopControlPlugin {
    /// Create the plugin.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lock the session slot, recovering it if a holder panicked.
    fn session(&self) -> std::sync::MutexGuard<'_, Option<ControlHandle>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl PhoenixPlugin for DesktopControlPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("desktop", "control"));
        manifest.requested_permissions.extend([
            "tools.register".to_string(),
            "services.register".to_string(),
            "tasks.spawn".to_string(),
        ]);
        manifest
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        let parsed = ControlSettings::from_value(settings)
            .map_err(|error| format!("invalid desktop control settings: {error}"))?;
        parsed
            .validate()
            .map_err(|error| format!("invalid desktop control safety policy: {error}"))
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let settings = ControlSettings::from_value(context.settings())
            .map_err(|error| format!("invalid desktop control settings: {error}"))?;
        settings
            .validate()
            .map_err(|error| format!("invalid desktop control safety policy: {error}"))?;
        let driver_service = context.service_key(&DRIVER_SERVICE_KEY).map_err(|error| {
            format!(
                "desktop control requires the desktop driver service `{DRIVER_SERVICE}`: {error}"
            )
        })?;
        let driver = driver_service.driver();
        let accessibility = driver_service.accessibility();

        // Records are optional: without a registered repository the session
        // runs unchanged and records nothing, which the handle reports.
        let repository = match context.service_key(&DESKTOP_REPOSITORY_SERVICE_KEY) {
            Ok(handle) => Some(handle.repository()),
            Err(PluginError::ServiceAccessDenied { .. } | PluginError::MissingService { .. }) => {
                tracing::info!(
                    plugin = PLUGIN_ID,
                    service = DESKTOP_REPOSITORY_SERVICE,
                    "the desktop record repository is not registered; the session will not record"
                );
                None
            }
            Err(error) => {
                return Err(format!(
                    "desktop control could not resolve the record repository service \
                     `{DESKTOP_REPOSITORY_SERVICE}`: {error}"
                ));
            }
        };

        let hud = resolve_hud(&context)?;
        let mut owner = Owner::new(driver.clone(), hud, settings.safety)
            .with_accessibility(Arc::clone(&accessibility));
        if let Some(repository) = repository {
            owner = owner.with_records(repository);
        }
        let (control, owner_task) = owner.spawn();

        let takeover = Takeover::watch(driver, control.clone());
        context
            .spawn_task(async move {
                if let Err(error) = takeover.await {
                    tracing::warn!(%error, "desktop takeover listener ended");
                }
            })
            .map_err(|error| {
                format!("the desktop takeover listener could not be supervised: {error}")
            })?;
        context
            .spawn_task(async move {
                if let Err(error) = owner_task.await {
                    tracing::warn!(%error, "desktop control owner task ended abnormally");
                }
            })
            .map_err(|error| {
                format!("the desktop control owner task could not be supervised: {error}")
            })?;

        if let Err(error) = register(&context, &control, accessibility) {
            if let Err(stop_error) = control.stop().await {
                tracing::warn!(%stop_error, "the control session did not stop after a failed activation");
            }
            return Err(format!("desktop control registration failed: {error}"));
        }

        {
            let mut session = self.session();
            *session = Some(control.clone());
        }

        context
            .on_shutdown(async move {
                match control.stop().await {
                    Ok(()) => Ok(()),
                    Err(_) if control.status().state.is_terminal() => Ok(()),
                    Err(error) => Err(format!("the desktop control session did not stop: {error}")),
                }
            })
            .map_err(|error| {
                format!("the desktop control shutdown cleanup could not be registered: {error}")
            })?;

        tracing::info!(plugin = PLUGIN_ID, "desktop control session started");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let control = {
            let mut session = self.session();
            session.take()
        };
        let Some(control) = control else {
            return Ok(());
        };
        match control.stop().await {
            Ok(()) => Ok(()),
            Err(_) if control.status().state.is_terminal() => Ok(()),
            Err(error) => Err(format!("the desktop control session did not stop: {error}")),
        }
    }

    async fn health_check(&self) -> Result<(), String> {
        let session = self.session();
        match session.as_ref() {
            Some(control) if !control.status().state.is_terminal() => {
                match control.records_status() {
                    RecordsHealth::Failed { message } => {
                        Err(format!("the desktop record sink is failing: {message}"))
                    }
                    RecordsHealth::Disabled | RecordsHealth::Healthy => Ok(()),
                }
            }
            Some(_) => Err("the desktop control session is terminated".into()),
            None => Err("the desktop control plugin is not activated".into()),
        }
    }
}

/// Register the control service and the desktop tool family.
fn register(
    context: &PluginContext,
    control: &ControlHandle,
    accessibility: Arc<dyn Accessibility>,
) -> Result<(), PluginError> {
    context.register_service(
        CONTROL_SERVICE,
        Arc::new(ControlService::new(control.clone())),
    )?;
    context.register_tool(Arc::new(ComputerObserveTool::new(
        control.clone(),
        accessibility.clone(),
    )))?;
    context.register_tool(Arc::new(ComputerActTool::new(
        control.clone(),
        accessibility,
    )))?;
    context.register_tool(Arc::new(ComputerSessionStatusTool::new(control.clone())))?;
    context.register_tool(Arc::new(ComputerSessionStopTool::new(control.clone())))?;
    context.register_tool(Arc::new(ComputerSessionResumeTool::new(control.clone())))?;
    context.register_tool(Arc::new(DesktopAnnotateTool::new(control.clone())))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;
    use std::collections::{BTreeSet, HashMap};
    use std::sync::{Arc, Mutex, PoisonError};

    use phoenix_desktop_types::testing::{FakeAccessibility, FakeDriver, FakeHud};
    use phoenix_desktop_types::{
        DriverService, Hud, HudContext, HudScene, HudService, NormPoint, OverlayError,
        OverlayShape, Rect, SessionState, HUD_SERVICE,
    };
    use phoenix_plugin_sdk::{
        validate_manifest, Cleanup, ContextBackend, ErasedService, PhoenixPlugin, PhoenixTool,
        PluginActivation, PluginCategory, PluginContext, PluginError, PluginTask,
        PLUGIN_API_VERSION,
    };
    use phoenix_storage_facade::{DesktopRepositoryHandle, DESKTOP_REPOSITORY_SERVICE};
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::{
        resolve_hud, ControlService, DesktopControlPlugin, NoReviewHud, CONTROL_SERVICE,
        DRIVER_SERVICE, PLUGIN_ID,
    };
    use crate::records::RecordsHealth;
    use crate::support::RecordingRepository;

    /// Supervising context backend for activation tests.
    ///
    /// `PluginContext::for_test` grants permissions but its backend does not
    /// supervise spawned tasks or shutdown cleanup, so this backend implements
    /// the same public [`ContextBackend`] contract with both abilities.
    #[derive(Default)]
    struct SupervisingBackend {
        services: Mutex<HashMap<(String, TypeId), ErasedService>>,
        tools: Mutex<HashMap<String, Arc<dyn PhoenixTool>>>,
        tasks: Mutex<Vec<PluginTask>>,
        cleanups: Mutex<Vec<Cleanup>>,
        cancellation: CancellationToken,
    }

    impl SupervisingBackend {
        fn registered_tools(&self) -> Vec<String> {
            let mut names: Vec<String> = self
                .tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .keys()
                .cloned()
                .collect();
            names.sort();
            names
        }

        fn task_count(&self) -> usize {
            self.tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        }

        fn take_cleanups(&self) -> Vec<Cleanup> {
            std::mem::take(&mut *self.cleanups.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    impl ContextBackend for SupervisingBackend {
        fn register_service(
            &self,
            name: String,
            type_id: TypeId,
            value: ErasedService,
        ) -> Result<(), PluginError> {
            let mut services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
            if services.contains_key(&(name.clone(), type_id)) {
                return Err(PluginError::DuplicateService {
                    service: name,
                    owner: "test".into(),
                });
            }
            services.insert((name, type_id), value);
            Ok(())
        }

        fn register_tool(
            &self,
            tool: Arc<dyn PhoenixTool>,
            spec: phoenix_core::ToolSpec,
        ) -> Result<(), PluginError> {
            let mut tools = self.tools.lock().unwrap_or_else(PoisonError::into_inner);
            if tools.contains_key(&spec.name) {
                return Err(PluginError::DuplicateTool(spec.name));
            }
            tools.insert(spec.name, tool);
            Ok(())
        }

        fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
            let services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(value) = services.get(&(name.to_owned(), type_id)) {
                return Ok(value.clone());
            }
            Err(
                if services.keys().any(|(registered, _)| registered == name) {
                    PluginError::ServiceTypeMismatch {
                        service: name.to_owned(),
                    }
                } else {
                    PluginError::MissingService {
                        service: name.to_owned(),
                    }
                },
            )
        }

        fn tool_names(&self) -> Vec<String> {
            self.registered_tools()
        }

        fn cancellation(&self) -> CancellationToken {
            self.cancellation.clone()
        }

        fn on_shutdown(&self, cleanup: Cleanup) -> Result<(), PluginError> {
            self.cleanups
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(cleanup);
            Ok(())
        }

        fn spawn_task(&self, task: PluginTask) -> Result<(), PluginError> {
            self.tasks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(task);
            Ok(())
        }
    }

    fn grants() -> BTreeSet<String> {
        BTreeSet::from([
            "tools.register".to_string(),
            "services.register".to_string(),
            "tasks.spawn".to_string(),
        ])
    }

    fn context(backend: &Arc<SupervisingBackend>, settings: serde_json::Value) -> PluginContext {
        context_with_services(backend, settings, &[])
    }

    fn context_with_services(
        backend: &Arc<SupervisingBackend>,
        settings: serde_json::Value,
        services: &[&str],
    ) -> PluginContext {
        let backend: Arc<dyn ContextBackend> = backend.clone();
        let mut accessible_services = BTreeSet::from([DRIVER_SERVICE.to_string()]);
        accessible_services.extend(services.iter().map(|service| (*service).to_string()));
        PluginContext::from_backend(
            PLUGIN_ID,
            PluginActivation {
                grants: grants(),
                accessible_services,
                settings,
                ..PluginActivation::default()
            },
            backend,
        )
    }

    fn seed_driver(backend: &SupervisingBackend) -> Result<(), PluginError> {
        backend.register_service(
            DRIVER_SERVICE.to_owned(),
            TypeId::of::<DriverService>(),
            Arc::new(DriverService::new(
                Arc::new(FakeDriver::new()),
                Arc::new(FakeAccessibility::new()),
            )),
        )
    }

    fn seed_hud(backend: &SupervisingBackend, hud: Arc<FakeHud>) -> Result<(), PluginError> {
        backend.register_service(
            HUD_SERVICE.to_owned(),
            TypeId::of::<HudService>(),
            Arc::new(HudService::new(hud)),
        )
    }

    #[test]
    fn the_manifest_declares_the_desktop_control_surface() -> Result<(), Box<dyn std::error::Error>>
    {
        let manifest = DesktopControlPlugin::new().manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.api_version, PLUGIN_API_VERSION);
        assert_eq!(
            manifest.category,
            Some(PluginCategory::new("desktop", "control"))
        );
        let requested: BTreeSet<&str> = manifest
            .requested_permissions
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(
            requested,
            BTreeSet::from(["tools.register", "services.register", "tasks.spawn"])
        );
        validate_manifest(&manifest)?;
        Ok(())
    }

    #[tokio::test]
    async fn activation_without_the_driver_service_fails_clearly(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let context = PluginContext::for_test(PLUGIN_ID, grants());
        let result = DesktopControlPlugin::new().activate(context).await;
        let Err(message) = result else {
            return Err("activation without a driver service must fail".into());
        };
        assert!(message.contains(DRIVER_SERVICE), "{message}");
        Ok(())
    }

    #[tokio::test]
    async fn activation_registers_the_tools_and_the_control_service(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        seed_driver(&backend)?;
        let plugin = DesktopControlPlugin::new();
        plugin.activate(context(&backend, json!({}))).await?;

        assert_eq!(
            backend.registered_tools(),
            vec![
                "computer_act".to_string(),
                "computer_observe".to_string(),
                "computer_session_resume".to_string(),
                "computer_session_status".to_string(),
                "computer_session_stop".to_string(),
                "desktop_annotate".to_string(),
            ]
        );
        assert_eq!(backend.task_count(), 2);
        let service = backend.service(CONTROL_SERVICE, TypeId::of::<ControlService>())?;
        let control = service
            .downcast::<ControlService>()
            .map_err(|_| "the control service has the wrong type")?;
        assert_eq!(control.control().status().state, SessionState::Active);
        assert_eq!(
            control.control().records_status(),
            RecordsHealth::Disabled,
            "without a repository the session records nothing"
        );

        let cleanups = backend.take_cleanups();
        assert_eq!(cleanups.len(), 1);
        let Some(cleanup) = cleanups.into_iter().next() else {
            return Err("no shutdown cleanup was registered".into());
        };
        cleanup.await?;
        assert_eq!(control.control().status().state, SessionState::Terminated);
        Ok(())
    }

    #[tokio::test]
    async fn activation_records_through_the_registered_repository(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        seed_driver(&backend)?;
        let repository = RecordingRepository::new("plugin-owner");
        backend.register_service(
            DESKTOP_REPOSITORY_SERVICE.to_owned(),
            TypeId::of::<DesktopRepositoryHandle>(),
            Arc::new(DesktopRepositoryHandle::new(Arc::new(repository.clone()))),
        )?;
        let plugin = DesktopControlPlugin::new();
        plugin
            .activate(context_with_services(
                &backend,
                json!({}),
                &[DESKTOP_REPOSITORY_SERVICE],
            ))
            .await?;

        let service = backend.service(CONTROL_SERVICE, TypeId::of::<ControlService>())?;
        let control = service
            .downcast::<ControlService>()
            .map_err(|_| "the control service has the wrong type")?;
        // A capture queues behind the session start, so the session row is
        // written by the time the capture answers.
        let _observation = control.control().capture().await?;
        assert_eq!(control.control().records_status(), RecordsHealth::Healthy);
        let rows = repository.rows();
        assert_eq!(rows.sessions.len(), 1);
        assert_eq!(rows.observations.len(), 1);
        plugin.deactivate().await?;
        Ok(())
    }

    #[tokio::test]
    async fn deactivation_stops_the_session() -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        seed_driver(&backend)?;
        let plugin = DesktopControlPlugin::new();
        plugin.activate(context(&backend, json!({}))).await?;
        plugin.deactivate().await?;

        let service = backend.service(CONTROL_SERVICE, TypeId::of::<ControlService>())?;
        let control = service
            .downcast::<ControlService>()
            .map_err(|_| "the control service has the wrong type")?;
        assert_eq!(control.control().status().state, SessionState::Terminated);
        assert!(plugin.health_check().await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn invalid_settings_are_refused_before_activation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        seed_driver(&backend)?;
        let settings = json!({
            "safety": {
                "confirm": "destructive",
                "allowed_windows": [],
                "allow_paste": true,
                "max_actions_per_second": 0,
                "takeover_deadband_px": 8,
            }
        });
        let result = DesktopControlPlugin::new()
            .activate(context(&backend, settings))
            .await;
        let Err(message) = result else {
            return Err("a zero rate limit must fail activation".into());
        };
        assert!(message.contains("max_actions_per_second"), "{message}");
        Ok(())
    }

    #[tokio::test]
    async fn the_no_review_hud_is_fail_closed() -> Result<(), Box<dyn std::error::Error>> {
        let hud = NoReviewHud::new();
        let scene = HudScene {
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            shapes: Vec::new(),
            context: HudContext::default(),
        };
        assert!(matches!(
            hud.present(scene),
            Err(OverlayError::Unsupported(_))
        ));
        let mut events = hud.events();
        assert!(events.recv().await.is_none());
        hud.hide_for_capture()?;
        hud.restore_after_capture()?;
        Ok(())
    }

    #[tokio::test]
    async fn activation_presents_through_the_registered_hud_service(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        seed_driver(&backend)?;
        let hud = Arc::new(FakeHud::new());
        seed_hud(&backend, hud.clone())?;
        let plugin = DesktopControlPlugin::new();
        plugin
            .activate(context_with_services(&backend, json!({}), &[HUD_SERVICE]))
            .await?;

        let service = backend.service(CONTROL_SERVICE, TypeId::of::<ControlService>())?;
        let control = service
            .downcast::<ControlService>()
            .map_err(|_| "the control service has the wrong type")?;
        // An annotation is drawn through the owner's HUD; a capture is
        // required first because an action needs an observation.
        control.control().capture().await?;
        control
            .control()
            .annotate(vec![OverlayShape::Label {
                at: NormPoint { x: 0.5, y: 0.5 },
                text: "hud".into(),
            }])
            .await?;
        assert!(
            !hud.presented().is_empty(),
            "the owner presents through the registered HUD service"
        );
        plugin.deactivate().await?;
        Ok(())
    }

    #[test]
    fn a_missing_hud_service_falls_back_to_the_fail_closed_hud(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(SupervisingBackend::default());
        let context = context(&backend, json!({}));
        let hud = resolve_hud(&context).map_err(std::io::Error::other)?;
        let scene = HudScene {
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            shapes: Vec::new(),
            context: HudContext::default(),
        };
        assert!(matches!(
            hud.present(scene),
            Err(OverlayError::Unsupported(_))
        ));
        Ok(())
    }

    #[test]
    fn a_mis_typed_hud_service_is_a_configuration_error() -> Result<(), Box<dyn std::error::Error>>
    {
        let backend = Arc::new(SupervisingBackend::default());
        backend.register_service(
            HUD_SERVICE.to_owned(),
            TypeId::of::<DriverService>(),
            Arc::new(DriverService::new(
                Arc::new(FakeDriver::new()),
                Arc::new(FakeAccessibility::new()),
            )),
        )?;
        let context = context_with_services(&backend, json!({}), &[HUD_SERVICE]);
        let Err(message) = resolve_hud(&context) else {
            return Err("a mis-typed HUD service must not fall back".into());
        };
        assert!(message.contains(HUD_SERVICE), "{message}");
        Ok(())
    }
}
