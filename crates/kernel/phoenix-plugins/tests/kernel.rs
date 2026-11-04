//! The kernel is only useful if unmount actually reverses what a plugin registered.
//!
//! These tests go through `PluginHost`, not the kernel directly: a plugin declares an event
//! listener, a seam role and a disposable effect in `activate`, and deliberately does *not*
//! implement `deactivate`. Everything must still be gone after `shutdown`, and a failing plugin
//! must take the already-activated ones down with it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use phoenix_plugins::{
    Dispatch, EffectKind, EventHandler, Forward, PhoenixPlugin, PluginContext, PluginHost,
    PluginManifest, PluginEvent, SeamDefinition,
};

#[derive(Debug)]
struct TurnEnded {
    seen: Arc<Mutex<Vec<String>>>,
}

impl PluginEvent for TurnEnded {
    const NAME: &'static str = "test/turn-end";
    const DISPATCH: Dispatch = Dispatch::Broadcast;
}

struct Observer {
    id: String,
}

#[async_trait]
impl EventHandler<TurnEnded> for Observer {
    fn plugin_id(&self) -> &str {
        &self.id
    }

    async fn handle(&self, event: &mut TurnEnded, _forward: &mut Forward) -> Result<(), String> {
        event.seen.lock().unwrap().push(self.id.clone());
        Ok(())
    }
}

/// A plugin with registrations and no `deactivate` implementation at all.
struct Widgets {
    manifest: PluginManifest,
    log: Arc<Mutex<Vec<String>>>,
    seen: Arc<Mutex<Vec<String>>>,
    consumable_seam: Option<&'static str>,
    fail_activation: bool,
}

#[async_trait]
impl PhoenixPlugin for Widgets {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let kernel = context.require_kernel().map_err(|error| error.to_string())?;
        if let Some(seam) = self.consumable_seam {
            kernel
                .seams
                .consume(seam, self.manifest.id.as_str())
                .map_err(|error| error.to_string())?;
        }
        kernel
            .events
            .subscribe(Arc::new(Observer {
                id: self.manifest.id.clone(),
            }))
            .map_err(|error| error.to_string())?;

        // Two effects, so the report can prove reverse order. Labels carry the plugin id so a
        // multi-plugin rollback proves *which* plugin was unwound first, not just how many ran.
        for label in ["first registration", "second registration"] {
            let qualified = format!("{}: {label}", self.manifest.id);
            let recorded = qualified.clone();
            let log = self.log.clone();
            context
                .record_effect(
                    EffectKind::EventListener,
                    recorded,
                    Some(Box::pin(async move {
                        log.lock().unwrap().push(qualified);
                        Ok(())
                    })),
                )
                .map_err(|error| error.to_string())?;
        }

        if self.fail_activation {
            return Err("requested activation failure".into());
        }
        Ok(())
    }

    // No `deactivate`: cleanup is the host's job, not a plugin promise.
}

fn plugin(
    id: &str,
    log: &Arc<Mutex<Vec<String>>>,
    seen: &Arc<Mutex<Vec<String>>>,
    consumable_seam: Option<&'static str>,
    fail_activation: bool,
) -> Arc<dyn PhoenixPlugin> {
    let mut manifest = PluginManifest::new(id, "1.0.0");
    if let Some(seam) = consumable_seam {
        manifest.capabilities.push(seam.to_owned());
    }
    Arc::new(Widgets {
        manifest,
        log: log.clone(),
        seen: seen.clone(),
        consumable_seam,
        fail_activation,
    })
}

#[tokio::test]
async fn unmount_reverses_registrations_a_plugin_never_cleaned_up() {
    let mut host = PluginHost::new();
    host.kernel()
        .seams
        .define(SeamDefinition::new("verifier", 1, "checks a finished turn"))
        .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));

    host.mount(
        vec![plugin(
            "demo.widgets",
            &log,
            &seen,
            Some("verifier"),
            false,
        )],
        &BTreeMap::new(),
    )
    .await
    .unwrap();

    // The plugin's listener is live, attributed, and reachable through the host kernel.
    let mut event = TurnEnded { seen: seen.clone() };
    let outcome = host
        .kernel()
        .events
        .publish(&mut event, Duration::from_secs(1))
        .await;
    assert_eq!(outcome.delivered, 1);
    assert_eq!(*seen.lock().unwrap(), vec!["demo.widgets".to_owned()]);
    assert_eq!(host.kernel().effects.len(), 2);
    assert_eq!(host.kernel().seams.inventory()[0].consumers, vec!["demo.widgets".to_owned()]);

    host.shutdown().await.unwrap();

    // Effects unwound newest first, even though `deactivate` was never implemented.
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "demo.widgets: second registration".to_owned(),
            "demo.widgets: first registration".to_owned()
        ]
    );
    assert!(host.kernel().effects.is_empty());
    assert_eq!(host.kernel().events.listener_count::<TurnEnded>(), 0);
    assert!(host.kernel().events.inventory().is_empty());
    assert!(host.kernel().seams.resolve("verifier").is_err());
    assert!(host.kernel().seams.inventory()[0].consumers.is_empty());

    // A publish after shutdown reaches nobody: the listener is really gone.
    let mut event = TurnEnded { seen: seen.clone() };
    let outcome = host
        .kernel()
        .events
        .publish(&mut event, Duration::from_secs(1))
        .await;
    assert_eq!(outcome.delivered, 0);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_activation_rolls_back_the_kernel_of_earlier_plugins() {
    let mut host = PluginHost::new();
    let log = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));

    // `earlier` activates, then `later` fails. Rollback must unwind `earlier` too.
    let result = host
        .mount(
            vec![
                plugin("earlier", &log, &seen, None, false),
                plugin("later", &log, &seen, None, true),
            ],
            &BTreeMap::new(),
        )
        .await;

    assert!(result.is_err());
    // Rollback unwinds the failed plugin's partial registrations first, then the plugin that
    // had already activated — the reverse of activation order, and only its own effects.
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "later: second registration".to_owned(),
            "later: first registration".to_owned(),
            "earlier: second registration".to_owned(),
            "earlier: first registration".to_owned(),
        ]
    );
    assert!(host.kernel().effects.is_empty());
    assert_eq!(host.kernel().events.listener_count::<TurnEnded>(), 0);
}

#[tokio::test]
async fn a_plugin_that_registers_nothing_leaves_no_kernel_trace() {
    struct Quiet {
        manifest: PluginManifest,
    }

    #[async_trait]
    impl PhoenixPlugin for Quiet {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }

        async fn activate(&self, _context: PluginContext) -> Result<(), String> {
            Ok(())
        }
    }

    let mut host = PluginHost::new();
    host.mount(
        vec![Arc::new(Quiet {
            manifest: PluginManifest::new("quiet.plugin", "1.0.0"),
        })],
        &BTreeMap::new(),
    )
    .await
    .unwrap();

    assert!(host.kernel().effects.is_empty());
    assert!(host.kernel().events.inventory().is_empty());
    assert!(host.kernel().seams.is_empty());
    host.shutdown().await.unwrap();
}
