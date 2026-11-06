//! The replaceable agent-loop contract.
//!
//! Consumers must be able to start, observe and cancel a bounded agent turn without naming
//! [`crate::AgentRunner`]: the concrete loop is one provider of this contract, and a host can
//! mount a different one (or a test double) behind the same typed service. The contract depends
//! only on the domain vocabulary of `phoenix-core` and this crate's own stream events — never on
//! an HTTP framework, a model provider, or the SurrealDB storage layer.
//!
//! The surface is sized by the call sites that exist today, not by the runner's full builder
//! surface: `execute_turn` (serve, automations, app-server, exec), `execute_turn_stream`
//! (app-server, exec, tui — with an optional caller token), and `request_run_cancellation`
//! (serve and friends). Construction-time `with_*` configuration stays with the host
//! composition, which builds the concrete runner before this plugin ever activates.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{ContentPart, Result, RunId, ThreadId};
use phoenix_plugins::{PluginCategory, PluginContext, PluginManifest, ServiceKey};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{AgentRunner, AgentStreamEvent};

/// The stable service name under which the canonical provider registers the loop.
///
/// Consumers fetch by this name — through [`AGENT_LOOP_SERVICE_KEY`] — so a composition can
/// swap the provider without touching a single call site.
pub const AGENT_LOOP_SERVICE: &str = "phoenix.agent.loop";

/// Typed fetch key for the loop service, pinning the service name and its Rust type together.
pub const AGENT_LOOP_SERVICE_KEY: ServiceKey<AgentLoopService> =
    ServiceKey::new(AGENT_LOOP_SERVICE);

/// One bounded agent turn: a prompt on a thread, with options a caller actually passes today.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentTurnRequest {
    /// The conversation thread the turn extends. The runner persists into this thread.
    pub thread_id: ThreadId,
    /// The user's prompt for this turn.
    pub content: String,
    /// Optional attachments (images, files) beside the text. Empty means text-only.
    pub attachments: Vec<ContentPart>,
    /// An optional caller-owned cancellation signal propagated through model and tool calls.
    ///
    /// A host handle, not wire data: a request rebuilt from its serialized form starts
    /// uncancelled, and the durable `request_run_cancellation` path stays available.
    #[serde(skip)]
    pub cancellation: Option<CancellationToken>,
}

impl Default for AgentTurnRequest {
    fn default() -> Self {
        Self {
            thread_id: ThreadId::nil(),
            content: String::new(),
            attachments: Vec::new(),
            cancellation: None,
        }
    }
}

/// The terminal result of one completed agent turn.
///
/// The final assistant message, projected off the persisted record: the fields consumers
/// actually read (the content parts and the run id, which ties the answer to cancellation
/// and audit) without binding the contract to a storage row type.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AgentTurnOutput {
    /// The persisted assistant message identifier.
    pub message_id: String,
    /// The thread the turn ran in, as the caller addressed it.
    pub thread_id: String,
    /// The run this turn executed under; the handle `request_run_cancellation` takes.
    pub run_id: Option<String>,
    /// The message content parts as JSON, exactly the persisted wire shape.
    pub parts: String,
}

/// The replaceable agent-loop contract: start, observe, cancel.
///
/// Every method is `&self` because a loop provider is shared state — admission control,
/// registries and in-process cancellation live behind it. Implementations must be
/// [`Send`] + [`Sync`] so one provider can serve concurrent turns.
#[async_trait]
pub trait AgentLoop: Send + Sync {
    /// Whether this provider honors the trusted host-scoped turn contract.
    fn supports_scoped_turns(&self) -> bool {
        false
    }

    /// Execute with inherited workspace, bot, budget and invocation constraints.
    /// A provider without this contract must refuse, never use an unscoped turn.
    async fn execute_scoped_turn(
        &self,
        _request: crate::ScopedAgentTurnRequest,
    ) -> Result<AgentTurnOutput> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "selected agent-loop provider does not support host-scoped turns".into(),
        ))
    }

    /// Execute one bounded user turn and return the final assistant message.
    async fn execute_turn(&self, request: AgentTurnRequest) -> Result<AgentTurnOutput>;

    /// Execute one bounded user turn while forwarding provider deltas and tool progress
    /// through a bounded channel. The terminal [`AgentStreamEvent::Completed`] or
    /// [`AgentStreamEvent::Error`] always arrives on the channel.
    fn execute_turn_stream(&self, request: AgentTurnRequest) -> mpsc::Receiver<AgentStreamEvent>;

    /// Request cancellation durably, then signal the in-process run if it is active.
    async fn request_run_cancellation(&self, run_id: RunId) -> Result<()>;
}

/// The typed service wrapper registered under [`AGENT_LOOP_SERVICE`].
///
/// A named wrapper (rather than a bare `Arc<dyn AgentLoop>`) keeps the erased trait object
/// out of `TypeId` collisions and mirrors the established service-record pattern.
#[derive(Clone)]
pub struct AgentLoopService(pub Arc<dyn AgentLoop>);

/// The canonical provider plugin: it registers the concrete [`AgentRunner`] under the
/// agent-loop contract.
///
/// The plugin owns no loop state of its own. The host composition builds the configured
/// runner (repositories, middleware, approvals) and hands the finished instance here, so
/// activation is a single reversible registration.
pub struct AgentRunnerPlugin {
    manifest: PluginManifest,
    agent_loop: Arc<dyn AgentLoop>,
}

impl AgentRunnerPlugin {
    pub const ID: &'static str = "phoenix.agent.runner";

    pub fn new(agent_loop: Arc<dyn AgentLoop>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("agents", "runner"));
        manifest.capabilities.extend([
            "agent.loop".into(),
            "agent.turn.execute".into(),
            "agent.turn.stream".into(),
            "agent.turn.scoped".into(),
            "agent.run.cancel".into(),
        ]);
        // Registration is the plugin's whole job, so the request is the whole permission.
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            agent_loop,
        }
    }
}

#[async_trait]
impl phoenix_plugins::PhoenixPlugin for AgentRunnerPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service_key(
                &AGENT_LOOP_SERVICE_KEY,
                Arc::new(AgentLoopService(self.agent_loop.clone())),
            )
            .map_err(|error| error.to_string())
    }
}

/// The adapter from the concrete loop to the contract.
///
/// Each method forwards to the entry point the existing call sites use, so a consumer moved
/// onto the contract gets exactly the behavior it had. The buffered and streaming paths
/// differ inside the runner (the buffered one drives the goal loop), which is why the
/// contract carries both instead of deriving one from the other.
#[async_trait]
impl AgentLoop for AgentRunner {
    fn supports_scoped_turns(&self) -> bool {
        true
    }

    async fn execute_scoped_turn(
        &self,
        request: crate::ScopedAgentTurnRequest,
    ) -> Result<AgentTurnOutput> {
        self.execute_host_scoped_turn(request).await
    }

    async fn execute_turn(&self, request: AgentTurnRequest) -> Result<AgentTurnOutput> {
        let row = if request.attachments.is_empty() {
            self.execute_turn(request.thread_id, &request.content)
                .await?
        } else {
            self.execute_turn_with_attachments(
                request.thread_id,
                &request.content,
                request.attachments,
            )
            .await?
        };
        Ok(AgentTurnOutput {
            message_id: row.id,
            thread_id: row.thread_id,
            run_id: row.run_id,
            parts: row.parts,
        })
    }

    fn execute_turn_stream(&self, request: AgentTurnRequest) -> mpsc::Receiver<AgentStreamEvent> {
        match (request.attachments.is_empty(), request.cancellation) {
            (true, None) => self.execute_turn_stream(request.thread_id, request.content),
            (true, Some(cancellation)) => self.execute_turn_stream_cancellable(
                request.thread_id,
                request.content,
                cancellation,
            ),
            // The attachments streaming entry point does not accept an external token yet,
            // so the caller's token cannot be forwarded on this path. The run stays
            // cancellable through `request_run_cancellation`, the durable route every
            // operator surface already uses.
            (false, cancellation) => {
                let _ = cancellation;
                self.execute_turn_stream_with_attachments(
                    request.thread_id,
                    request.content,
                    request.attachments,
                )
            }
        }
    }

    async fn request_run_cancellation(&self, run_id: RunId) -> Result<()> {
        self.request_run_cancellation(run_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_plugins::{
        PhoenixPlugin, PluginActivation, PluginHost, PluginSet, SharedServicePlugin,
    };
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    /// A minimal stand-in loop that records what it was asked and answers from nothing.
    struct MockLoop {
        requests: Mutex<Vec<AgentTurnRequest>>,
    }

    impl MockLoop {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                requests: Mutex::new(Vec::new()),
            })
        }

        fn recorded(&self) -> usize {
            self.requests
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .len()
        }
    }

    #[async_trait]
    impl AgentLoop for MockLoop {
        async fn execute_turn(&self, request: AgentTurnRequest) -> Result<AgentTurnOutput> {
            self.requests
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push(request);
            Ok(AgentTurnOutput {
                message_id: "msg_mock".into(),
                thread_id: "thr_mock".into(),
                run_id: Some("run_mock".into()),
                parts: r#"[{"type":"text","text":"the mock answer"}]"#.into(),
            })
        }

        fn execute_turn_stream(
            &self,
            _request: AgentTurnRequest,
        ) -> mpsc::Receiver<AgentStreamEvent> {
            let (tx, rx) = mpsc::channel(1);
            tokio::spawn(async move {
                let _ = tx
                    .send(AgentStreamEvent::Started {
                        run_id: "run_mock".into(),
                    })
                    .await;
            });
            rx
        }

        async fn request_run_cancellation(&self, run_id: RunId) -> Result<()> {
            let rendered = run_id.to_string();
            assert!(rendered.starts_with("run_"), "unexpected run id {rendered}");
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_mock_loop_round_trips_through_a_plugin_host_typed() {
        let mock = MockLoop::new();
        // Any plugin can carry the contract; the shared-service adapter registers the
        // existing wrapper without bespoke plugin code.
        let plugin = SharedServicePlugin::new(
            "phoenix.test.loop_provider",
            "1.0.0",
            "agents",
            "runner",
            AGENT_LOOP_SERVICE,
            Arc::new(AgentLoopService(mock.clone() as Arc<dyn AgentLoop>)),
        )
        .unwrap();
        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        set.configure("phoenix.test.loop_provider", activation)
            .unwrap();

        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();

        let service = host
            .service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .unwrap();
        let output = service
            .0
            .execute_turn(AgentTurnRequest {
                content: "hello".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(output.message_id, "msg_mock");
        assert_eq!(output.run_id.as_deref(), Some("run_mock"));
        assert_eq!(mock.recorded(), 1);

        // The same name fetched under the wrong type is a mismatch, not a silent hit.
        assert!(host.service::<String>(AGENT_LOOP_SERVICE).is_err());
        service
            .0
            .request_run_cancellation(RunId::new())
            .await
            .unwrap();
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn agent_runner_plugin_activates_and_registers_its_provider() {
        let mock = MockLoop::new();
        let plugin = AgentRunnerPlugin::new(mock.clone() as Arc<dyn AgentLoop>);
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, "phoenix.agent.runner");
        assert!(manifest.requested_permissions.contains("services.register"));
        assert_eq!(
            manifest
                .category
                .as_ref()
                .map(|category| (category.category.as_str(), category.subcategory.as_str())),
            Some(("agents", "runner"))
        );

        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        set.configure(
            AgentRunnerPlugin::ID,
            PluginActivation {
                grants: BTreeSet::from(["services.register".into()]),
                ..Default::default()
            },
        )
        .unwrap();

        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert_eq!(
            host.statuses()[0].state,
            phoenix_plugins::PluginState::Active
        );

        let service = host
            .service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .unwrap();
        let output = service
            .0
            .execute_turn(AgentTurnRequest::default())
            .await
            .unwrap();
        assert_eq!(output.message_id, "msg_mock");
        assert_eq!(mock.recorded(), 1);

        let mut events = service.0.execute_turn_stream(AgentTurnRequest::default());
        let first = events.recv().await.expect("the mock streams one event");
        assert!(matches!(first, AgentStreamEvent::Started { .. }));

        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn the_canonical_plugin_registers_the_real_runner() {
        let dir = tempfile::tempdir().unwrap();
        let store = phoenix_storage_surrealdb::Store::new(&dir.path().join("phoenix.db")).unwrap();
        let config = phoenix_config::Config::default();
        let registry = phoenix_models::ModelRegistry::build(&config.models, &config.providers);
        let models = phoenix_models::ModelRouter::new(Vec::new(), registry, None, None);
        let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
        let runner = AgentRunner::new(store, config, models, tools);

        let mut set = PluginSet::new();
        set.register(Arc::new(AgentRunnerPlugin::new(Arc::new(runner))))
            .unwrap();
        set.configure(
            AgentRunnerPlugin::ID,
            PluginActivation {
                grants: BTreeSet::from(["services.register".into()]),
                ..Default::default()
            },
        )
        .unwrap();
        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();

        // The concrete runner is reachable through the contract key, and shutting the host
        // down reverses the registration so nothing outlives the composition.
        host.service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .expect("the real runner registers under the contract");
        host.shutdown().await.unwrap();
        assert!(host
            .service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .is_err());
    }
}
