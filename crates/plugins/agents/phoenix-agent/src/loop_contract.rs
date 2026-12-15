use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{ContentPart, Result, RunId, ThreadId};
use phoenix_plugins::{PluginCategory, PluginContext, PluginManifest, ServiceKey};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{AgentRunner, AgentStreamEvent, RunnerProfile};

pub const AGENT_LOOP_SERVICE: &str = "phoenix.agent.loop";

pub const AGENT_LOOP_SERVICE_KEY: ServiceKey<AgentLoopService> =
    ServiceKey::new(AGENT_LOOP_SERVICE);

/// One turn through the managed loop.
///
/// The envelope fields (`owner_id`, `bot`, `model`, `profile`) are additive and
/// defaulted so an old payload still deserializes. `deny_unknown_fields` means
/// an old binary rejects a new payload; no durable queue stores this struct.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentTurnRequest {
    pub thread_id: ThreadId,
    pub content: String,
    pub attachments: Vec<ContentPart>,
    #[serde(skip)]
    pub cancellation: Option<CancellationToken>,
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub bot: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub profile: RunnerProfile,
}

impl Default for AgentTurnRequest {
    fn default() -> Self {
        Self {
            thread_id: ThreadId::nil(),
            content: String::new(),
            attachments: Vec::new(),
            cancellation: None,
            owner_id: None,
            bot: None,
            model: None,
            profile: RunnerProfile::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct AgentTurnOutput {
    pub message_id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub parts: String,
}

#[async_trait]
pub trait AgentLoop: Send + Sync {
    fn supports_scoped_turns(&self) -> bool {
        false
    }

    async fn execute_scoped_turn(
        &self,
        _request: crate::ScopedAgentTurnRequest,
    ) -> Result<AgentTurnOutput> {
        Err(phoenix_core::PhoenixError::Unavailable(
            "selected agent-loop provider does not support host-scoped turns".into(),
        ))
    }

    async fn execute_turn(&self, request: AgentTurnRequest) -> Result<AgentTurnOutput>;

    fn execute_turn_stream(&self, request: AgentTurnRequest) -> mpsc::Receiver<AgentStreamEvent>;

    async fn request_run_cancellation(&self, run_id: RunId) -> Result<()>;
}

#[derive(Clone)]
pub struct AgentLoopService(pub Arc<dyn AgentLoop>);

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
        let cancellation = request
            .cancellation
            .clone()
            .unwrap_or_else(CancellationToken::new);
        let runner = self.apply_turn_envelope(&request).await?;
        let row = runner
            .execute_turn_cancellable(
                request.thread_id,
                &request.content,
                request.attachments,
                cancellation,
            )
            .await?;
        Ok(AgentTurnOutput {
            message_id: row.id,
            thread_id: row.thread_id,
            run_id: row.run_id,
            parts: row.parts,
        })
    }

    fn execute_turn_stream(&self, request: AgentTurnRequest) -> mpsc::Receiver<AgentStreamEvent> {
        let runner = self.clone();
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(async move {
            let cancellation = request
                .cancellation
                .clone()
                .unwrap_or_else(CancellationToken::new);
            let stream = match runner.apply_turn_envelope(&request).await {
                Ok(runner) => runner.try_execute_turn_stream_cancellable_with_attachments(
                    request.thread_id,
                    request.content,
                    request.attachments,
                    cancellation,
                ),
                Err(error) => Err(error),
            };
            match stream {
                Ok(mut events) => {
                    while let Some(event) = events.recv().await {
                        if tx.send(event).await.is_err() {
                            break;
                        }
                    }
                }
                Err(error) => {
                    let cancelled = matches!(error, phoenix_core::PhoenixError::Cancelled);
                    let event = AgentStreamEvent::Error {
                        message: error.public_message(),
                        cancelled,
                    };
                    if tx.send(event).await.is_err() {
                        tracing::debug!("the stream consumer was gone before the envelope error");
                    }
                }
            }
        });
        rx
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

        host.service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .expect("the real runner registers under the contract");
        host.shutdown().await.unwrap();
        assert!(host
            .service::<AgentLoopService>(AGENT_LOOP_SERVICE)
            .is_err());
    }

    #[test]
    fn an_old_turn_request_payload_still_deserializes() {
        let old = serde_json::json!({
            "thread_id": ThreadId::new().to_string(),
            "content": "hello",
            "attachments": []
        });
        let request: AgentTurnRequest = serde_json::from_value(old).unwrap();
        assert_eq!(request.content, "hello");
        assert_eq!(request.profile, RunnerProfile::Interactive);
        assert!(request.owner_id.is_none());
        assert!(request.bot.is_none());
        assert!(request.model.is_none());
        assert!(request.cancellation.is_none());
    }

    #[test]
    fn a_new_turn_request_round_trips() {
        let request = AgentTurnRequest {
            thread_id: ThreadId::new(),
            content: "hello".into(),
            attachments: vec![ContentPart::text("an attachment")],
            cancellation: None,
            owner_id: Some("owner-a".into()),
            bot: Some("bot-a".into()),
            model: Some("model-a".into()),
            profile: RunnerProfile::Automation,
        };
        let encoded = serde_json::to_string(&request).unwrap();
        let decoded: AgentTurnRequest = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.thread_id, request.thread_id);
        assert_eq!(decoded.content, request.content);
        assert_eq!(decoded.attachments.len(), 1);
        assert_eq!(decoded.owner_id.as_deref(), Some("owner-a"));
        assert_eq!(decoded.bot.as_deref(), Some("bot-a"));
        assert_eq!(decoded.model.as_deref(), Some("model-a"));
        assert_eq!(decoded.profile, RunnerProfile::Automation);
    }
}
