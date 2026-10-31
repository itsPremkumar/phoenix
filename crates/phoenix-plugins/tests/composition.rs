use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginContext, PluginFactory, PluginManifest};
use phoenix_plugins::{
    composition::compile_composition, PluginActivation, PluginBundle, PluginComposition,
    PluginError, PluginHost, PluginPatch, PluginProfile, PluginSet, PluginState,
};
use serde_json::{json, Value};

fn manifest(id: &str) -> PluginManifest {
    let mut manifest = PluginManifest::new(id, "1.0.0");
    manifest
        .requested_permissions
        .insert("services.register".into());
    manifest
}

fn activation(enabled: bool) -> PluginActivation {
    PluginActivation {
        enabled,
        grants: BTreeSet::from(["services.register".into()]),
        ..Default::default()
    }
}

fn profile(overrides: Vec<PluginPatch>) -> PluginComposition {
    PluginComposition {
        profile: Some(PluginProfile {
            schema_version: 1,
            id: "test".into(),
            bundles: Vec::new(),
            overrides,
            required: Vec::new(),
        }),
        ..Default::default()
    }
}

#[test]
fn empty_composition_is_identical_to_legacy_activation() {
    let defaults = BTreeMap::from([("plugin".into(), activation(true))]);
    let plan = compile_composition(
        &[manifest("plugin")],
        &defaults,
        &BTreeMap::new(),
        &PluginComposition::default(),
    )
    .unwrap();
    assert_eq!(plan.activation, defaults);
    assert_eq!(plan.activation_order, ["plugin"]);
    assert_eq!(plan.inspection().plugins[0].state, PluginState::Stopped);
}

#[test]
fn layers_replace_whole_settings_without_modifying_grants() {
    let defaults = BTreeMap::from([("plugin".into(), activation(true))]);
    let replacement = |settings| PluginPatch::ReplaceSettings {
        id: "plugin".into(),
        settings,
    };
    let mut composition = profile(vec![replacement(json!({"profile": true}))]);
    composition.bundles = vec![
        PluginBundle {
            schema_version: 1,
            id: "first".into(),
            patches: vec![replacement(json!({"first": true}))],
        },
        PluginBundle {
            schema_version: 1,
            id: "second".into(),
            patches: vec![replacement(json!({"second": true}))],
        },
    ];
    composition.profile.as_mut().unwrap().bundles = vec!["first".into(), "second".into()];
    let mut operator_activation = activation(true);
    operator_activation.settings = json!({"operator": true});
    let operator = BTreeMap::from([("plugin".into(), operator_activation)]);
    composition
        .overlays
        .push(replacement(json!({"final": true})));
    let plan =
        compile_composition(&[manifest("plugin")], &defaults, &operator, &composition).unwrap();
    assert_eq!(plan.activation["plugin"].settings, json!({"final": true}));
    assert_eq!(plan.activation["plugin"].grants, defaults["plugin"].grants);
    assert_eq!(
        plan.layers,
        [
            "defaults",
            "bundle:first",
            "bundle:second",
            "profile:test",
            "operator",
            "invocation"
        ]
    );
}

#[test]
fn operator_configuration_wins_over_profile_defaults() {
    let composition = profile(vec![PluginPatch::Disable {
        id: "plugin".into(),
    }]);
    let operator = BTreeMap::from([("plugin".into(), activation(true))]);
    let plan = compile_composition(
        &[manifest("plugin")],
        &BTreeMap::new(),
        &operator,
        &composition,
    )
    .unwrap();
    assert!(plan.activation["plugin"].enabled);
}

#[test]
fn enabling_a_plugin_does_not_grant_its_requested_authority() {
    let composition = profile(vec![PluginPatch::Enable {
        id: "plugin".into(),
    }]);
    assert!(matches!(
        compile_composition(
            &[manifest("plugin")],
            &BTreeMap::new(),
            &BTreeMap::new(),
            &composition
        ),
        Err(PluginError::PermissionDenied { .. })
    ));
}

#[test]
fn inspection_omits_private_settings_and_does_not_claim_activation() {
    let mut configuration = activation(true);
    configuration.settings = json!({"api_key": "never-print-this-secret"});
    let plan = compile_composition(
        &[manifest("plugin")],
        &BTreeMap::from([("plugin".into(), configuration)]),
        &BTreeMap::new(),
        &PluginComposition::default(),
    )
    .unwrap();
    let encoded = serde_json::to_string(&plan.inspection()).unwrap();
    assert!(!encoded.contains("never-print-this-secret"));
    assert!(!encoded.contains("api_key"));
    assert!(plan.inspection().plugins[0].has_settings);
}

#[test]
fn unknown_bundles_plugins_and_disabled_required_capabilities_fail() {
    let mut composition = profile(Vec::new());
    composition
        .profile
        .as_mut()
        .unwrap()
        .bundles
        .push("unknown".into());
    assert!(compile_composition(&[], &BTreeMap::new(), &BTreeMap::new(), &composition).is_err());
    composition.profile.as_mut().unwrap().bundles.clear();
    composition
        .profile
        .as_mut()
        .unwrap()
        .required
        .push("plugin".into());
    let defaults = BTreeMap::from([("plugin".into(), activation(false))]);
    assert!(matches!(
        compile_composition(
            &[manifest("plugin")],
            &defaults,
            &BTreeMap::new(),
            &composition
        ),
        Err(PluginError::MissingDependency { .. })
    ));
    composition.profile.as_mut().unwrap().required.clear();
    composition.overlays.push(PluginPatch::Enable {
        id: "unknown".into(),
    });
    assert!(matches!(
        compile_composition(
            &[manifest("plugin")],
            &defaults,
            &BTreeMap::new(),
            &composition
        ),
        Err(PluginError::UnknownPluginConfiguration(_))
    ));
}

struct CountingFactory {
    id: &'static str,
    created: Arc<AtomicUsize>,
    stopped: Arc<AtomicUsize>,
    mismatch: bool,
}

struct GreetingPlugin {
    manifest: PluginManifest,
    greeting: String,
    stopped: Arc<AtomicUsize>,
}

#[async_trait]
impl PhoenixPlugin for GreetingPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service("test.greeting", Arc::new(self.greeting.clone()))
            .map_err(|error| error.to_string())
    }
    async fn deactivate(&self) -> Result<(), String> {
        self.stopped.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[async_trait]
impl PluginFactory for CountingFactory {
    fn manifest(&self) -> PluginManifest {
        manifest(self.id)
    }
    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        if settings.get("invalid").is_some() {
            Err("invalid test settings".into())
        } else {
            Ok(())
        }
    }
    async fn create(&self, context: &PluginContext) -> Result<Arc<dyn PhoenixPlugin>, String> {
        self.created.fetch_add(1, Ordering::SeqCst);
        let mut manifest = self.manifest();
        if self.mismatch {
            manifest.id = "different.identity".into();
        }
        Ok(Arc::new(GreetingPlugin {
            manifest,
            greeting: context
                .settings()
                .get("greeting")
                .and_then(Value::as_str)
                .unwrap_or(self.id)
                .into(),
            stopped: self.stopped.clone(),
        }))
    }
}

fn factory(id: &'static str) -> Arc<CountingFactory> {
    Arc::new(CountingFactory {
        id,
        created: Arc::new(AtomicUsize::new(0)),
        stopped: Arc::new(AtomicUsize::new(0)),
        mismatch: false,
    })
}

#[tokio::test]
async fn profiles_mount_only_selected_factories_and_consume_their_services() {
    let a = factory("a");
    let b = factory("b");
    let mut set = PluginSet::new();
    set.register_factory(a.clone()).unwrap();
    set.register_factory(b.clone()).unwrap();
    let defaults = BTreeMap::from([
        ("a".into(), activation(false)),
        ("b".into(), activation(false)),
    ]);
    let composition = profile(vec![
        PluginPatch::Enable { id: "a".into() },
        PluginPatch::ReplaceSettings {
            id: "a".into(),
            settings: json!({"greeting": "configured greeting"}),
        },
    ]);
    let inspected = set
        .compile_composition(&defaults, &BTreeMap::new(), &composition)
        .unwrap();
    assert_eq!(inspected.activation_order, ["a"]);
    assert_eq!(a.created.load(Ordering::SeqCst), 0);
    assert_eq!(b.created.load(Ordering::SeqCst), 0);
    let mut host = PluginHost::new();
    set.mount_composition(&mut host, &defaults, &BTreeMap::new(), &composition)
        .await
        .unwrap();
    assert_eq!(
        host.service::<String>("test.greeting").unwrap().as_str(),
        "configured greeting"
    );
    assert_eq!(a.created.load(Ordering::SeqCst), 1);
    assert_eq!(b.created.load(Ordering::SeqCst), 0);
    host.shutdown().await.unwrap();
    assert_eq!(a.stopped.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn all_factory_settings_are_checked_before_any_constructor_runs() {
    let a = factory("a");
    let b = factory("b");
    let mut set = PluginSet::new();
    set.register_factory(a.clone()).unwrap();
    set.register_factory(b.clone()).unwrap();
    let mut bad = activation(true);
    bad.settings = json!({"invalid": true});
    let defaults = BTreeMap::from([("a".into(), activation(true)), ("b".into(), bad)]);
    let mut host = PluginHost::new();
    assert!(set
        .mount_composition(
            &mut host,
            &defaults,
            &BTreeMap::new(),
            &PluginComposition::default()
        )
        .await
        .is_err());
    assert_eq!(a.created.load(Ordering::SeqCst), 0);
    assert_eq!(b.created.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn incompatible_factory_instances_are_rejected_and_disposed() {
    let stopped = Arc::new(AtomicUsize::new(0));
    let factory = Arc::new(CountingFactory {
        id: "expected",
        created: Arc::new(AtomicUsize::new(0)),
        stopped: stopped.clone(),
        mismatch: true,
    });
    let mut set = PluginSet::new();
    set.register_factory(factory).unwrap();
    let mut host = PluginHost::new();
    assert!(set
        .mount_composition(
            &mut host,
            &BTreeMap::from([("expected".into(), activation(true))]),
            &BTreeMap::new(),
            &PluginComposition::default()
        )
        .await
        .unwrap_err()
        .to_string()
        .contains("descriptor"));
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
    assert!(host.service::<String>("test.greeting").is_err());
}

#[tokio::test]
async fn profiles_and_legacy_activation_cannot_disable_host_required_plugins() {
    let mut set = PluginSet::new();
    set.register_factory(factory("required")).unwrap();
    set.require("required").unwrap();
    assert!(set.require("unknown").is_err());
    let composition = profile(vec![PluginPatch::Disable {
        id: "required".into(),
    }]);
    let defaults = BTreeMap::from([("required".into(), activation(true))]);
    assert!(matches!(
        set.compile_composition(&defaults, &BTreeMap::new(), &composition),
        Err(PluginError::MissingDependency { .. })
    ));
    let mut host = PluginHost::new();
    assert!(set
        .mount_with_config(
            &mut host,
            &BTreeMap::from([("required".into(), activation(false))])
        )
        .await
        .is_err());
    assert!(host.statuses().is_empty());
}
