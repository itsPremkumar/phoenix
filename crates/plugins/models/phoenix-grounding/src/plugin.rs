//! The `phoenix.grounding` plugin: manifest and service registration.
//!
//! The plugin exposes the provider-agnostic grounding lane to the Phoenix
//! plugin host. It owns no provider adapter: the host injects a
//! [`GroundingModel`] and an [`OsCheck`] through [`GroundingPlugin::new`], and
//! activation registers a [`GroundingHandle`] under [`GROUNDING_SERVICE`] so
//! other plugins and host routes ground and verify through the same service.
//!
//! The host activation must grant the manifest's `services.register`
//! permission and list `phoenix.desktop.grounding` in its accessible services;
//! mounting a plugin without them is rejected by the plugin host.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use phoenix_desktop_types::{Check, GroundRequest, ModelError, Observation, Verdict};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginManifest, ServiceKey,
};

use crate::error::GroundingError;
use crate::model::{GroundingCandidate, GroundingModel, NoOsCheck, OsCheck};
use crate::service::{GroundedTarget, GroundingService};

/// Plugin id of the grounding lane.
pub const PLUGIN_ID: &str = "phoenix.grounding";

/// Service name under which [`GroundingHandle`] is registered.
pub const GROUNDING_SERVICE: &str = "phoenix.desktop.grounding";

/// Typed key of the grounding service, for consumers that resolve it.
pub const GROUNDING_SERVICE_KEY: ServiceKey<GroundingHandle> = ServiceKey::new(GROUNDING_SERVICE);

/// Capabilities the grounding plugin declares in its manifest.
const CAPABILITIES: [&str; 2] = ["desktop.grounding", "desktop.verify"];

/// The type-erased grounding lane: one shared model surface and OS predicate.
pub type GroundingLane = GroundingService<Arc<dyn GroundingModel>, Arc<dyn OsCheck>>;

/// The service type registered under [`GROUNDING_SERVICE`].
///
/// It holds the shared grounding lane, so every consumer of the service can
/// ground and verify without knowing the concrete model or OS predicate the
/// host injected. Cloning the handle shares the same lane.
#[derive(Clone)]
pub struct GroundingHandle {
    service: Arc<GroundingLane>,
}

impl GroundingHandle {
    /// Wrap the shared grounding service.
    #[must_use]
    pub fn new(service: Arc<GroundingLane>) -> Self {
        Self { service }
    }

    /// The shared grounding service.
    #[must_use]
    pub fn service(&self) -> Arc<GroundingLane> {
        Arc::clone(&self.service)
    }

    /// Locate exactly one target for `request` inside `observation`.
    ///
    /// # Errors
    ///
    /// Returns the [`GroundingError`] of [`GroundingService::ground`].
    pub async fn ground(
        &self,
        observation: &Observation,
        request: &GroundRequest,
    ) -> Result<GroundedTarget, GroundingError> {
        self.service.ground(observation, request).await
    }

    /// Verify one action's expected effect.
    ///
    /// # Errors
    ///
    /// Returns the [`GroundingError`] of [`GroundingService::verify`].
    pub async fn verify(&self, check: &Check) -> Result<Verdict, GroundingError> {
        self.service.verify(check).await
    }
}

impl std::fmt::Debug for GroundingHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("GroundingHandle(<shared grounding service>)")
    }
}

/// A model surface with no provider behind it.
///
/// [`GroundingPlugin::default`] uses it so an activation that has no provider
/// adapter yet still registers the service and answers every call with a
/// typed [`ModelError::Unavailable`] instead of panicking or inventing
/// coordinates.
#[derive(Debug, Default, Clone, Copy)]
struct UnavailableModel;

#[async_trait]
impl GroundingModel for UnavailableModel {
    async fn ground(
        &self,
        _request: &GroundRequest,
        _frame: Option<&[u8]>,
    ) -> Result<Vec<GroundingCandidate>, ModelError> {
        Err(ModelError::Unavailable(
            "no grounding provider adapter is configured".into(),
        ))
    }

    async fn verify(&self, _check: &Check) -> Result<Verdict, ModelError> {
        Err(ModelError::Unavailable(
            "no verification provider adapter is configured".into(),
        ))
    }
}

/// The `phoenix.grounding` plugin.
///
/// The manifest declares the `models`/`grounding` category, the
/// `desktop.grounding` and `desktop.verify` capabilities, and requests only
/// `services.register`. Activation builds a [`GroundingHandle`] from the
/// injected backends and registers it on the context.
///
/// [`GroundingPlugin::default`] has no provider backends: grounding and
/// verification return typed [`ModelError::Unavailable`] results until a
/// provider adapter is injected with [`GroundingPlugin::new`].
pub struct GroundingPlugin {
    model: Arc<dyn GroundingModel>,
    os_check: Arc<dyn OsCheck>,
    registered: Mutex<Option<GroundingHandle>>,
}

impl GroundingPlugin {
    /// Create the plugin from an injected model surface and OS predicate.
    #[must_use]
    pub fn new(model: Arc<dyn GroundingModel>, os_check: Arc<dyn OsCheck>) -> Self {
        Self {
            model,
            os_check,
            registered: Mutex::new(None),
        }
    }

    /// The registered handle, when the plugin is activated.
    #[must_use]
    pub fn handle(&self) -> Option<GroundingHandle> {
        self.registered().clone()
    }

    /// Lock the registration slot, recovering it if a holder panicked.
    fn registered(&self) -> MutexGuard<'_, Option<GroundingHandle>> {
        self.registered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for GroundingPlugin {
    /// A plugin with no provider backends; see the type documentation.
    fn default() -> Self {
        Self::new(Arc::new(UnavailableModel), Arc::new(NoOsCheck))
    }
}

impl std::fmt::Debug for GroundingPlugin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GroundingPlugin")
            .field("registered", &self.handle().is_some())
            .finish()
    }
}

#[async_trait]
impl PhoenixPlugin for GroundingPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("models", "grounding"));
        manifest.capabilities.extend(CAPABILITIES.map(String::from));
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let service = Arc::new(GroundingService::new(
            Arc::clone(&self.model),
            Arc::clone(&self.os_check),
        ));
        let handle = GroundingHandle::new(service);
        context
            .register_service(GROUNDING_SERVICE, Arc::new(handle.clone()))
            .map_err(|error| {
                format!(
                    "the grounding service `{GROUNDING_SERVICE}` could not be registered: {error}"
                )
            })?;
        *self.registered() = Some(handle);
        tracing::info!(
            plugin = PLUGIN_ID,
            service = GROUNDING_SERVICE,
            "grounding service registered"
        );
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let released = self.registered().take().is_some();
        tracing::info!(plugin = PLUGIN_ID, released, "grounding service released");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        if self.registered().is_some() {
            Ok(())
        } else {
            Err("the grounding plugin has no registered service".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::any::TypeId;
    use std::collections::{BTreeSet, HashMap, VecDeque};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use async_trait::async_trait;
    use phoenix_desktop_types::{
        Check, DesktopError, GroundRequest, ModelError, NormPoint, Observation, ObservationId,
        Rect, Verdict,
    };
    use phoenix_plugin_sdk::{
        validate_manifest, ContextBackend, ErasedService, PhoenixPlugin, PhoenixTool,
        PluginActivation, PluginCategory, PluginContext, PluginError, PLUGIN_API_VERSION,
    };
    use tokio_util::sync::CancellationToken;

    use super::{
        GroundingHandle, GroundingPlugin, GROUNDING_SERVICE, GROUNDING_SERVICE_KEY, PLUGIN_ID,
    };
    use crate::error::GroundingError;
    use crate::frame::test_support::sample_frame;
    use crate::model::{GroundingCandidate, GroundingModel, OsCheck, OsCheckOutcome};
    use crate::service::GroundingService;

    const SOURCE: Rect = Rect {
        x: 0,
        y: 0,
        width: 1000,
        height: 500,
    };
    const ROI: Rect = Rect {
        x: 0,
        y: 100,
        width: 400,
        height: 200,
    };

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn observation(id: u64) -> Result<Observation, Box<dyn std::error::Error>> {
        Ok(Observation {
            id: ObservationId(id),
            at_ms: 0,
            monitors: Vec::new(),
            bounds: SOURCE,
            frame: Some(sample_frame(SOURCE)?),
            pointer: None,
            active_window: None,
        })
    }

    fn request() -> GroundRequest {
        GroundRequest {
            query: "the submit button".into(),
            roi: ROI,
        }
    }

    fn check() -> Result<Check, Box<dyn std::error::Error>> {
        Ok(Check {
            expected_effect: "the dialog closes".into(),
            stop_condition: None,
            before: observation(1)?,
            after: observation(2)?,
            roi: None,
        })
    }

    fn candidate() -> GroundingCandidate {
        GroundingCandidate {
            point: NormPoint { x: 0.5, y: 0.5 },
            bounds: None,
            confidence: 0.9,
        }
    }

    type GroundingResponses = Arc<Mutex<VecDeque<Result<Vec<GroundingCandidate>, ModelError>>>>;
    type VerificationResponses = Arc<Mutex<VecDeque<Result<Verdict, ModelError>>>>;

    #[derive(Clone, Default)]
    struct ScriptedModel {
        ground_responses: GroundingResponses,
        verify_responses: VerificationResponses,
        ground_calls: Arc<AtomicUsize>,
        verify_calls: Arc<AtomicUsize>,
    }

    impl ScriptedModel {
        fn with_ground(self, response: Result<Vec<GroundingCandidate>, ModelError>) -> Self {
            lock(&self.ground_responses).push_back(response);
            self
        }

        fn with_verify(self, response: Result<Verdict, ModelError>) -> Self {
            lock(&self.verify_responses).push_back(response);
            self
        }

        fn ground_calls(&self) -> usize {
            self.ground_calls.load(Ordering::SeqCst)
        }

        fn verify_calls(&self) -> usize {
            self.verify_calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl GroundingModel for ScriptedModel {
        async fn ground(
            &self,
            _request: &GroundRequest,
            _frame: Option<&[u8]>,
        ) -> Result<Vec<GroundingCandidate>, ModelError> {
            self.ground_calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.ground_responses).pop_front().unwrap_or_else(|| {
                Err(ModelError::Unavailable(
                    "no scripted grounding response".into(),
                ))
            })
        }

        async fn verify(&self, _check: &Check) -> Result<Verdict, ModelError> {
            self.verify_calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.verify_responses).pop_front().unwrap_or_else(|| {
                Err(ModelError::Unavailable(
                    "no scripted verification response".into(),
                ))
            })
        }
    }

    #[derive(Clone, Default)]
    struct ScriptedOsCheck {
        outcome: Arc<Mutex<Option<Result<OsCheckOutcome, DesktopError>>>>,
        calls: Arc<AtomicUsize>,
    }

    impl ScriptedOsCheck {
        fn returning(self, outcome: OsCheckOutcome) -> Self {
            *lock(&self.outcome) = Some(Ok(outcome));
            self
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl OsCheck for ScriptedOsCheck {
        async fn check(&self, _check: &Check) -> Result<OsCheckOutcome, DesktopError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.outcome)
                .take()
                .unwrap_or(Ok(OsCheckOutcome::Inconclusive {
                    reason: "no scripted OS outcome".into(),
                }))
        }
    }

    /// Context backend that records services so tests can resolve them.
    #[derive(Default)]
    struct RecordingBackend {
        services: Mutex<HashMap<(String, TypeId), ErasedService>>,
        cancellation: CancellationToken,
    }

    impl ContextBackend for RecordingBackend {
        fn register_service(
            &self,
            name: String,
            type_id: TypeId,
            value: ErasedService,
        ) -> Result<(), PluginError> {
            let mut services = lock(&self.services);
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
            _tool: Arc<dyn PhoenixTool>,
            _spec: phoenix_core::ToolSpec,
        ) -> Result<(), PluginError> {
            Err(PluginError::InvalidManifest(
                "the grounding plugin registers no tools".into(),
            ))
        }

        fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
            let services = lock(&self.services);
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
            Vec::new()
        }

        fn cancellation(&self) -> CancellationToken {
            self.cancellation.clone()
        }
    }

    fn context(backend: &Arc<RecordingBackend>, grants: BTreeSet<String>) -> PluginContext {
        let backend: Arc<dyn ContextBackend> = backend.clone();
        PluginContext::from_backend(
            PLUGIN_ID,
            PluginActivation {
                grants,
                accessible_services: BTreeSet::from([GROUNDING_SERVICE.to_string()]),
                ..PluginActivation::default()
            },
            backend,
        )
    }

    fn service_permission() -> BTreeSet<String> {
        BTreeSet::from(["services.register".to_string()])
    }

    #[test]
    fn the_manifest_declares_the_grounding_surface() -> Result<(), Box<dyn std::error::Error>> {
        let manifest = GroundingPlugin::default().manifest();
        assert_eq!(manifest.id, PLUGIN_ID);
        assert_eq!(manifest.api_version, PLUGIN_API_VERSION);
        assert_eq!(
            manifest.category,
            Some(PluginCategory::new("models", "grounding"))
        );
        assert_eq!(
            manifest.requested_permissions,
            service_permission(),
            "the grounding plugin requests exactly services.register"
        );
        assert_eq!(
            manifest.capabilities,
            vec![
                "desktop.grounding".to_string(),
                "desktop.verify".to_string()
            ]
        );
        validate_manifest(&manifest)?;
        Ok(())
    }

    #[tokio::test]
    async fn activation_registers_the_handle_that_resolves_to_the_same_service(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(RecordingBackend::default());
        let plugin = GroundingPlugin::new(
            Arc::new(ScriptedModel::default().with_ground(Ok(vec![candidate()]))),
            Arc::new(ScriptedOsCheck::default().returning(OsCheckOutcome::Passed)),
        );
        plugin
            .activate(context(&backend, service_permission()))
            .await?;

        let registered = plugin
            .handle()
            .ok_or("activation must keep the registered handle")?;
        let resolved =
            context(&backend, service_permission()).service_key(&GROUNDING_SERVICE_KEY)?;
        assert!(
            Arc::ptr_eq(&registered.service(), &resolved.service()),
            "the resolved handle must share the registered service"
        );

        let target = resolved.ground(&observation(7)?, &request()).await?;
        assert_eq!(target.observation_id, ObservationId(7));
        plugin.health_check().await?;
        plugin.deactivate().await?;
        assert!(plugin.health_check().await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn activation_without_the_service_permission_is_refused(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(RecordingBackend::default());
        let plugin = GroundingPlugin::default();
        let result = plugin.activate(context(&backend, BTreeSet::new())).await;
        assert!(result.is_err(), "activation without the grant must fail");
        assert!(plugin.handle().is_none());
        assert!(plugin.health_check().await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn the_dyn_handle_grounds_and_verifies_os_first() -> Result<(), Box<dyn std::error::Error>>
    {
        let model = ScriptedModel::default()
            .with_ground(Ok(vec![candidate()]))
            .with_verify(Ok(Verdict::Failed {
                reason: "the model disagrees".into(),
            }));
        let os = ScriptedOsCheck::default().returning(OsCheckOutcome::Passed);
        let plugin = GroundingPlugin::new(Arc::new(model.clone()), Arc::new(os.clone()));
        let backend = Arc::new(RecordingBackend::default());
        plugin
            .activate(context(&backend, service_permission()))
            .await?;

        let handle = plugin
            .handle()
            .ok_or("activation must keep the registered handle")?;
        handle.ground(&observation(1)?, &request()).await?;
        assert_eq!(model.ground_calls(), 1);
        assert_eq!(handle.verify(&check()?).await?, Verdict::Passed);
        assert_eq!(os.calls(), 1);
        assert_eq!(model.verify_calls(), 0, "a decisive OS predicate is final");
        Ok(())
    }

    #[tokio::test]
    async fn arc_blanket_impls_forward_to_the_inner_value() -> Result<(), Box<dyn std::error::Error>>
    {
        let model = ScriptedModel::default()
            .with_ground(Ok(vec![candidate()]))
            .with_verify(Ok(Verdict::Uncertain {
                reason: "the frame is blurry".into(),
            }));
        let shared_model: Arc<dyn GroundingModel> = Arc::new(model.clone());
        let shared_os: Arc<dyn OsCheck> = Arc::new(ScriptedOsCheck::default().returning(
            OsCheckOutcome::Inconclusive {
                reason: "no readable state".into(),
            },
        ));
        let service = GroundingService::new(shared_model, shared_os);

        service.ground(&observation(1)?, &request()).await?;
        assert_eq!(model.ground_calls(), 1);
        assert_eq!(
            service.verify(&check()?).await?,
            Verdict::Uncertain {
                reason: "the frame is blurry".into()
            }
        );
        assert_eq!(model.verify_calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn the_default_plugin_registers_an_unavailable_backend(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let backend = Arc::new(RecordingBackend::default());
        let plugin = GroundingPlugin::default();
        plugin
            .activate(context(&backend, service_permission()))
            .await?;
        let handle: GroundingHandle = plugin
            .handle()
            .ok_or("activation must keep the registered handle")?;

        let Err(error) = handle.ground(&observation(1)?, &request()).await else {
            return Err("the default backend must not ground".into());
        };
        assert!(matches!(
            error,
            GroundingError::Model(ModelError::Unavailable(_))
        ));
        let Err(error) = handle.verify(&check()?).await else {
            return Err("the default backend must not verify".into());
        };
        assert!(matches!(
            error,
            GroundingError::Model(ModelError::Unavailable(_))
        ));
        Ok(())
    }
}
