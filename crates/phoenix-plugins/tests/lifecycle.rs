use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginContext, PluginManifest, ServiceKey};
use phoenix_plugins::{PluginActivation, PluginError, PluginHost, PluginHostLimits, PluginState};
use tokio::sync::Notify;

type Events = Arc<Mutex<Vec<String>>>;

struct DropMarker(Arc<AtomicBool>);
impl Drop for DropMarker {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct ResourcePlugin {
    id: &'static str,
    events: Events,
    context: Arc<Mutex<Option<PluginContext>>>,
    started: Arc<Notify>,
    dropped: Arc<AtomicBool>,
    fail: bool,
    hang: bool,
}

impl ResourcePlugin {
    fn new(id: &'static str) -> Self {
        Self {
            id,
            events: Arc::new(Mutex::new(Vec::new())),
            context: Arc::new(Mutex::new(None)),
            started: Arc::new(Notify::new()),
            dropped: Arc::new(AtomicBool::new(false)),
            fail: false,
            hang: false,
        }
    }

    fn activation(&self) -> PluginActivation {
        PluginActivation {
            grants: BTreeSet::from(["services.register".into(), "tasks.spawn".into()]),
            accessible_services: BTreeSet::from([format!("test.{}", self.id)]),
            ..Default::default()
        }
    }

    fn captured(&self) -> PluginContext {
        self.context.lock().unwrap().as_ref().unwrap().clone()
    }
}

#[async_trait]
impl PhoenixPlugin for ResourcePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(self.id, "1.0.0");
        manifest.requested_permissions = self.activation().grants;
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(format!("test.{}", self.id), Arc::new(self.id.to_string()))
            .map_err(|error| error.to_string())?;
        *self.context.lock().unwrap() = Some(context.clone());
        for index in 0..2 {
            let events = self.events.clone();
            let owned_context = context.clone();
            context
                .on_shutdown(async move {
                    events
                        .lock()
                        .unwrap()
                        .push(format!("{}:cleanup:{index}", owned_context.plugin_id()));
                    Ok(())
                })
                .map_err(|error| error.to_string())?;
        }
        let started = self.started.clone();
        let dropped = self.dropped.clone();
        context
            .spawn_task(async move {
                let _marker = DropMarker(dropped);
                started.notify_one();
                std::future::pending::<()>().await;
            })
            .map_err(|error| error.to_string())?;
        tokio::time::timeout(Duration::from_secs(2), self.started.notified())
            .await
            .map_err(|_| "owned task did not start".to_string())?;
        if self.hang {
            std::future::pending::<()>().await;
        }
        if self.fail {
            Err("requested activation failure".into())
        } else {
            Ok(())
        }
    }

    async fn deactivate(&self) -> Result<(), String> {
        self.events
            .lock()
            .unwrap()
            .push(format!("{}:deactivate", self.id));
        Ok(())
    }
}

#[tokio::test]
async fn sdk_plugins_mount_without_the_host_crate_in_their_contract() {
    let plugin = Arc::new(ResourcePlugin::new("resource"));
    let mut host = PluginHost::new();
    host.mount(
        vec![plugin.clone()],
        &BTreeMap::from([("resource".into(), plugin.activation())]),
    )
    .await
    .unwrap();
    let key = ServiceKey::<String>::new("test.resource");
    assert_eq!(
        plugin.captured().service_key(&key).unwrap().as_str(),
        "resource"
    );
    host.shutdown().await.unwrap();
    assert!(plugin.dropped.load(Ordering::SeqCst));
    assert_eq!(
        *plugin.events.lock().unwrap(),
        [
            "resource:deactivate",
            "resource:cleanup:1",
            "resource:cleanup:0"
        ]
    );
    assert!(plugin.captured().cancellation().is_cancelled());
    assert!(matches!(
        plugin.captured().service_key(&key),
        Err(PluginError::ContextInactive { .. })
    ));
    assert!(matches!(
        plugin.captured().register_service("later", Arc::new(1u32)),
        Err(PluginError::ContextInactive { .. })
    ));
    assert!(matches!(
        plugin.captured().spawn_task(async {}),
        Err(PluginError::ContextInactive { .. })
    ));
}

#[tokio::test]
async fn failed_activation_disposes_partial_resources_and_preserves_the_failure() {
    let mut plugin = ResourcePlugin::new("failed");
    plugin.fail = true;
    let plugin = Arc::new(plugin);
    let mut host = PluginHost::new();
    let result = host
        .mount(
            vec![plugin.clone()],
            &BTreeMap::from([("failed".into(), plugin.activation())]),
        )
        .await;
    assert!(
        matches!(result, Err(PluginError::Activation { message, .. }) if message == "requested activation failure")
    );
    assert!(plugin.dropped.load(Ordering::SeqCst));
    assert!(host.service::<String>("test.failed").is_err());
    assert_eq!(host.statuses()[0].state, PluginState::Failed);
    assert_eq!(
        *plugin.events.lock().unwrap(),
        ["failed:deactivate", "failed:cleanup:1", "failed:cleanup:0"]
    );
}

#[tokio::test]
async fn cancelled_mount_revokes_registration_and_retains_awaited_cleanup() {
    let mut plugin = ResourcePlugin::new("cancelled");
    plugin.hang = true;
    let plugin = Arc::new(plugin);
    let mut host = PluginHost::new();
    let configuration = BTreeMap::from([("cancelled".into(), plugin.activation())]);
    assert!(tokio::time::timeout(
        Duration::from_millis(50),
        host.mount(vec![plugin.clone()], &configuration)
    )
    .await
    .is_err());
    assert!(host.service::<String>("test.cancelled").is_err());
    assert!(plugin.captured().cancellation().is_cancelled());
    assert!(matches!(
        plugin.captured().register_service("later", Arc::new(1)),
        Err(PluginError::ContextInactive { .. })
    ));
    host.shutdown().await.unwrap();
    assert!(plugin.dropped.load(Ordering::SeqCst));
    assert_eq!(
        *plugin.events.lock().unwrap(),
        [
            "cancelled:deactivate",
            "cancelled:cleanup:1",
            "cancelled:cleanup:0"
        ]
    );
}

#[tokio::test]
async fn host_drop_breaks_cleanup_context_cycles_without_claiming_async_cleanup() {
    let plugin = Arc::new(ResourcePlugin::new("dropped"));
    let mut host = PluginHost::new();
    host.mount(
        vec![plugin.clone()],
        &BTreeMap::from([("dropped".into(), plugin.activation())]),
    )
    .await
    .unwrap();
    let marker = Arc::new(AtomicBool::new(false));
    let owned = DropMarker(marker.clone());
    let retained_context = plugin.captured();
    plugin
        .captured()
        .on_shutdown(async move {
            let _owned = owned;
            let _context = retained_context;
            Ok(())
        })
        .unwrap();
    drop(host);
    assert!(marker.load(Ordering::SeqCst));
    assert!(plugin.events.lock().unwrap().is_empty());
    assert!(plugin.captured().cancellation().is_cancelled());
    assert!(plugin.captured().service::<String>("test.dropped").is_err());
}

struct CallbackPlugin {
    panic_cleanup: bool,
    hang_cleanup: bool,
}

#[async_trait]
impl PhoenixPlugin for CallbackPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("callback", "1.0.0")
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let panic_cleanup = self.panic_cleanup;
        let hang_cleanup = self.hang_cleanup;
        context
            .on_shutdown(async move {
                if panic_cleanup {
                    panic!("secret-marker-not-for-diagnostics");
                }
                if hang_cleanup {
                    std::future::pending::<()>().await;
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
    }
}

#[tokio::test]
async fn cleanup_panics_are_isolated_and_do_not_publish_panic_payloads() {
    let mut host = PluginHost::new();
    host.mount(
        vec![Arc::new(CallbackPlugin {
            panic_cleanup: true,
            hang_cleanup: false,
        })],
        &BTreeMap::new(),
    )
    .await
    .unwrap();
    let error = host.shutdown().await.unwrap_err().to_string();
    assert!(error.contains("panicked"));
    assert!(!error.contains("secret-marker"));
    assert_eq!(host.statuses()[0].state, PluginState::Stopped);
}

#[tokio::test]
async fn cleanup_deadlines_are_bounded_and_invalid_limits_fail() {
    assert!(PluginHost::with_limits(PluginHostLimits {
        max_owned_tasks: 0,
        ..Default::default()
    })
    .is_err());
    let mut host = PluginHost::with_limits(PluginHostLimits {
        shutdown_timeout: Duration::from_millis(10),
        ..Default::default()
    })
    .unwrap();
    host.mount(
        vec![Arc::new(CallbackPlugin {
            panic_cleanup: false,
            hang_cleanup: true,
        })],
        &BTreeMap::new(),
    )
    .await
    .unwrap();
    let error = tokio::time::timeout(Duration::from_secs(2), host.shutdown())
        .await
        .unwrap()
        .unwrap_err();
    assert!(error.to_string().contains("deadline"));
}

#[tokio::test]
async fn resource_caps_do_not_turn_failed_activation_into_success() {
    let plugin = Arc::new(ResourcePlugin::new("limited"));
    let mut host = PluginHost::with_limits(PluginHostLimits {
        max_cleanup_hooks: 1,
        ..Default::default()
    })
    .unwrap();
    let result = host
        .mount(
            vec![plugin.clone()],
            &BTreeMap::from([("limited".into(), plugin.activation())]),
        )
        .await;
    assert!(result.unwrap_err().to_string().contains("cleanup hooks"));
    assert_eq!(host.statuses()[0].state, PluginState::Failed);
    assert!(host.service::<String>("test.limited").is_err());
}

#[tokio::test]
async fn spawning_owned_work_requires_an_explicit_grant() {
    let context = PluginContext::for_test("ungranted", BTreeSet::new());
    assert!(
        matches!(context.spawn_task(async {}), Err(PluginError::PermissionDenied { permission, .. }) if permission == "tasks.spawn")
    );
}

struct Consumer {
    context: Arc<Mutex<Option<PluginContext>>>,
    events: Events,
}

#[async_trait]
impl PhoenixPlugin for Consumer {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new("consumer", "1.0.0");
        manifest.dependencies.push("provider".into());
        manifest
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let context_for_cleanup = context.clone();
        let events = self.events.clone();
        context
            .on_shutdown(async move {
                assert_eq!(
                    context_for_cleanup
                        .service::<String>("dependency.value")
                        .unwrap()
                        .as_str(),
                    "available"
                );
                events.lock().unwrap().push("consumer cleanup".into());
                Ok(())
            })
            .map_err(|error| error.to_string())?;
        *self.context.lock().unwrap() = Some(context);
        Ok(())
    }
    async fn deactivate(&self) -> Result<(), String> {
        let context = self.context.lock().unwrap().as_ref().unwrap().clone();
        assert!(context.service::<String>("dependency.value").is_ok());
        Ok(())
    }
}

#[tokio::test]
async fn dependency_services_survive_consumer_teardown() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let provider = phoenix_plugins::SharedServicePlugin::new(
        "provider",
        "1.0.0",
        "test",
        "provider",
        "dependency.value",
        Arc::new("available".to_string()),
    )
    .unwrap();
    let consumer = Consumer {
        context: Arc::new(Mutex::new(None)),
        events: events.clone(),
    };
    let mut host = PluginHost::new();
    host.mount(
        vec![Arc::new(consumer), Arc::new(provider)],
        &BTreeMap::from([
            (
                "provider".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            ),
            (
                "consumer".into(),
                PluginActivation {
                    accessible_services: BTreeSet::from(["dependency.value".into()]),
                    ..Default::default()
                },
            ),
        ]),
    )
    .await
    .unwrap();
    host.shutdown().await.unwrap();
    assert_eq!(*events.lock().unwrap(), ["consumer cleanup"]);
}

struct TaskSpawner {
    context: Arc<Mutex<Option<PluginContext>>>,
}

#[async_trait]
impl PhoenixPlugin for TaskSpawner {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new("spawner", "1.0.0");
        manifest.requested_permissions.insert("tasks.spawn".into());
        manifest
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        *self.context.lock().unwrap() = Some(context);
        Ok(())
    }
}

#[tokio::test]
async fn completed_tasks_release_capacity_in_a_long_lived_plugin() {
    let captured = Arc::new(Mutex::new(None));
    let mut host = PluginHost::with_limits(PluginHostLimits {
        max_owned_tasks: 1,
        ..Default::default()
    })
    .unwrap();
    host.mount(
        vec![Arc::new(TaskSpawner {
            context: captured.clone(),
        })],
        &BTreeMap::from([(
            "spawner".into(),
            PluginActivation {
                grants: BTreeSet::from(["tasks.spawn".into()]),
                ..Default::default()
            },
        )]),
    )
    .await
    .unwrap();
    let context = captured.lock().unwrap().as_ref().unwrap().clone();
    for _ in 0..4 {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        context
            .spawn_task(async move {
                let _ = sender.send(());
            })
            .unwrap();
        receiver.await.unwrap();
        tokio::task::yield_now().await;
    }
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn active_owned_tasks_are_still_bounded() {
    let captured = Arc::new(Mutex::new(None));
    let mut host = PluginHost::with_limits(PluginHostLimits {
        max_owned_tasks: 1,
        ..Default::default()
    })
    .unwrap();
    host.mount(
        vec![Arc::new(TaskSpawner {
            context: captured.clone(),
        })],
        &BTreeMap::from([(
            "spawner".into(),
            PluginActivation {
                grants: BTreeSet::from(["tasks.spawn".into()]),
                ..Default::default()
            },
        )]),
    )
    .await
    .unwrap();
    let context = captured.lock().unwrap().as_ref().unwrap().clone();
    context.spawn_task(std::future::pending()).unwrap();
    assert!(matches!(
        context.spawn_task(async {}),
        Err(PluginError::ResourceLimit { .. })
    ));
    host.shutdown().await.unwrap();
}

struct PendingCleanupFailure;

#[async_trait]
impl PhoenixPlugin for PendingCleanupFailure {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("pending.cleanup", "1.0.0")
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .on_shutdown(async { Err("pending resource close failed".into()) })
            .map_err(|error| error.to_string())?;
        std::future::pending().await
    }
}

#[tokio::test]
async fn cancelled_activation_cleanup_failures_remain_in_inventory() {
    let mut host = PluginHost::new();
    assert!(tokio::time::timeout(
        Duration::from_millis(10),
        host.mount(vec![Arc::new(PendingCleanupFailure)], &BTreeMap::new(),)
    )
    .await
    .is_err());
    assert!(host
        .shutdown()
        .await
        .unwrap_err()
        .to_string()
        .contains("pending resource close failed"));
    assert_eq!(host.statuses()[0].state, PluginState::Stopped);
    assert!(host.statuses()[0]
        .failure_reason
        .as_deref()
        .unwrap()
        .contains("pending resource close failed"));
}

struct UndeclaredAuthority {
    context: Arc<Mutex<Option<PluginContext>>>,
}

#[async_trait]
impl PhoenixPlugin for UndeclaredAuthority {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("undeclared", "1.0.0")
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        *self.context.lock().unwrap() = Some(context);
        Ok(())
    }
}

#[tokio::test]
async fn extra_operator_grants_do_not_authorize_undeclared_operations() {
    let captured = Arc::new(Mutex::new(None));
    let mut host = PluginHost::new();
    host.mount(
        vec![Arc::new(UndeclaredAuthority {
            context: captured.clone(),
        })],
        &BTreeMap::from([(
            "undeclared".into(),
            PluginActivation {
                grants: BTreeSet::from(["services.register".into(), "tasks.spawn".into()]),
                ..Default::default()
            },
        )]),
    )
    .await
    .unwrap();
    let context = captured.lock().unwrap().as_ref().unwrap().clone();
    assert!(!context.has_permission("services.register"));
    assert!(matches!(
        context.register_service("undeclared.value", Arc::new(1)),
        Err(PluginError::PermissionDenied { .. })
    ));
    assert!(matches!(
        context.spawn_task(async {}),
        Err(PluginError::PermissionDenied { .. })
    ));
    host.shutdown().await.unwrap();
}
