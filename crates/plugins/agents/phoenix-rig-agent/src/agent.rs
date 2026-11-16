use rig_agent::AgentBuilder;
use rig_core::DynModel;
use rig_core::operation::Completion;
use rig_core::tool::Tool;

use crate::RigAgentError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoenixProvider {
    OpenAi,
    Anthropic,
}

type ToolRegistration = Box<dyn FnOnce(AgentBuilder) -> AgentBuilder + Send>;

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
    pub fn new(provider: PhoenixProvider, model: impl Into<String>) -> Self {
        Self {
            provider: Some(provider),
            model: model.into(),
            ..Self::default()
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    pub fn provider(&self) -> PhoenixProvider {
        self.provider
            .expect("a builder from `new` always carries its provider")
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn preamble(mut self, preamble: impl Into<String>) -> Self {
        self.preamble = Some(preamble.into());
        self
    }

    pub fn temperature(mut self, temperature: f64) -> Self {
        self.temperature = Some(temperature);
        self
    }

    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    pub fn tool<T>(mut self, tool: T) -> Self
    where
        T: Tool + 'static,
    {
        self.tools.push(Box::new(move |builder| builder.tool(tool)));
        self
    }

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
