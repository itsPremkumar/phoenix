//! The Phoenix agent over rig's classic runtime.
//!
//! [`PhoenixAgentBuilder`] collects what Phoenix needs to describe an agent —
//! provider, model string, name, preamble (system prompt), temperature, an
//! optional API key or base URL — plus the Phoenix tools to register, and
//! builds a [`rig_agent::Agent`] with them.
//!
//! # Providers
//!
//! rig-core 0.46 has no per-provider cargo features: every provider in
//! `rig_core::providers` compiles unconditionally, so the OpenAI and Anthropic
//! branches below always compile together. Provider construction here never
//! touches the network and never reads the environment: the key defaults to an
//! empty credential unless [`PhoenixAgentBuilder::api_key`] supplies one, and
//! no test calls a live provider.
//!
//! ```no_run
//! use phoenix_rig_agent::{PhoenixAgentBuilder, PhoenixProvider};
//!
//! let agent = PhoenixAgentBuilder::new(PhoenixProvider::Anthropic, "claude-sonnet-4-5")
//!     .name("phoenix-coder")
//!     .preamble("You are Phoenix, a precise coding assistant.")
//!     .temperature(0.2)
//!     .tool(phoenix_rig_agent::ReadFileTool)
//!     .build()
//!     .expect("agent builds");
//! # let _ = agent;
//! ```

use rig_agent::AgentBuilder;
use rig_core::operation::Completion;
use rig_core::tool::Tool;
use rig_core::DynModel;

use crate::RigAgentError;

/// Which rig provider an agent's model is served by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoenixProvider {
    /// An OpenAI-shaped provider (OpenAI, OpenRouter, a proxy speaking the
    /// chat-completions or Responses wire).
    OpenAi,
    /// A Messages-format provider (Anthropic and compatible gateways).
    Anthropic,
}

/// Deferred tool registration: rig's builder takes tools by value, so each
/// registration is stored as a closure applied at build.
type ToolRegistration = Box<dyn FnOnce(AgentBuilder) -> AgentBuilder + Send>;

/// Builds a rig [`rig_agent::Agent`] from Phoenix's configuration.
///
/// Construction registers nothing and talks to nothing; [`Self::build`] is
/// where the provider client and its model are assembled.
#[derive(Default)]
pub struct PhoenixAgentBuilder {
    provider: Option<PhoenixProvider>,
    model: String,
    name: Option<String>,
    preamble: Option<String>,
    temperature: Option<f64>,
    api_key: Option<String>,
    base_url: Option<String>,
    tools: Vec<ToolRegistration>,
}

impl PhoenixAgentBuilder {
    /// Start a builder for `model` on `provider`.
    pub fn new(provider: PhoenixProvider, model: impl Into<String>) -> Self {
        Self {
            provider: Some(provider),
            model: model.into(),
            ..Self::default()
        }
    }

    /// The model this builder targets.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The provider this builder targets.
    pub fn provider(&self) -> PhoenixProvider {
        self.provider
            .expect("a builder from `new` always carries its provider")
    }

    /// Name the agent; rig labels its handler keys and tools with it.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The preamble, which rig sends as the agent's system prompt.
    pub fn preamble(mut self, preamble: impl Into<String>) -> Self {
        self.preamble = Some(preamble.into());
        self
    }

    /// The sampling temperature.
    pub fn temperature(mut self, temperature: f64) -> Self {
        self.temperature = Some(temperature);
        self
    }

    /// The provider credential. When unset, an empty credential is sent, which
    /// unauthenticated gateways accept; live providers reject it at call time.
    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Send requests to `base_url` (a proxy or a compatible gateway) instead
    /// of the provider's default endpoint.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Register one Phoenix tool with the agent.
    pub fn tool<T>(mut self, tool: T) -> Self
    where
        T: Tool + 'static,
    {
        self.tools.push(Box::new(move |builder| builder.tool(tool)));
        self
    }

    /// Assemble the rig agent: the provider's completion model for the
    /// configured model string on the bundled reqwest transport, then the
    /// name, preamble, temperature and tools.
    pub fn build(self) -> Result<rig_agent::Agent, RigAgentError> {
        let http = rig_reqwest::shared();
        let api_key = self.api_key.unwrap_or_default();
        let model: DynModel<Completion> = match self.provider {
            Some(PhoenixProvider::OpenAi) => {
                let mut config = rig_core::providers::openai::OpenAIConfig::new(api_key);
                if let Some(base_url) = &self.base_url {
                    config = config.with_base_url(base_url);
                }
                config.connect(http).completion(&self.model).into()
            }
            Some(PhoenixProvider::Anthropic) => {
                let mut config = rig_core::providers::anthropic::AnthropicConfig::new(api_key);
                if let Some(base_url) = &self.base_url {
                    config = config.with_base_url(base_url);
                }
                config.connect(http).completion(&self.model).into()
            }
            None => {
                return Err(RigAgentError::Config(
                    "no provider was configured for the agent".to_string(),
                ));
            }
        };

        let mut builder = AgentBuilder::new(model);
        if let Some(name) = self.name {
            builder = builder.name(name);
        }
        if let Some(preamble) = self.preamble {
            builder = builder.preamble(preamble);
        }
        if let Some(temperature) = self.temperature {
            builder = builder.temperature(temperature);
        }
        for register in self.tools {
            builder = register(builder);
        }
        Ok(builder.build())
    }
}
