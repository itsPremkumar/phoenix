use std::process::Stdio;

use async_trait::async_trait;
use phoenix_core::{ProviderKind, RiskLevel};
use serde_json::json;
use tokio::process::Command;

use crate::types::{ChatRequest, ChatResponse, ChatStream};
use crate::ChatProvider;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliFlavour {
    Claude,
    OpenCode,
    Codex,
}

impl CliFlavour {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" => CliFlavour::Claude,
            "opencode" | "open_code" => CliFlavour::OpenCode,
            "codex" => CliFlavour::Codex,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            CliFlavour::Claude => "claude",
            CliFlavour::OpenCode => "opencode",
            CliFlavour::Codex => "codex",
        }
    }

    pub fn binary(&self) -> &'static str {
        match self {
            CliFlavour::Claude => "claude",
            CliFlavour::OpenCode => "opencode",
            CliFlavour::Codex => "codex",
        }
    }

    pub fn arguments(&self, prompt: &str) -> Vec<String> {
        match self {
            CliFlavour::Claude => vec!["-p".to_string()],
            CliFlavour::OpenCode => vec!["run".to_string(), prompt.to_string()],
            CliFlavour::Codex => vec!["exec".to_string(), prompt.to_string()],
        }
    }

    pub fn reads_stdin(&self) -> bool {
        matches!(self, CliFlavour::Claude)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("the `{0}` command was not found on this machine; install it and make sure it is on the PATH")]
    NotInstalled(String),
    #[error("the `{flavour}` command failed: {reason}")]
    Failed { flavour: String, reason: String },
    #[error("the `{flavour}` command did not finish within {seconds} seconds")]
    Timeout { flavour: String, seconds: u64 },
    #[error("the `{flavour}` command produced no answer")]
    Empty { flavour: String },
}

pub struct CliProvider {
    id: String,
    flavour: CliFlavour,
    model: String,
    timeout_secs: u64,
    extra_args: Vec<String>,
}

impl CliProvider {
    pub fn new(
        id: impl Into<String>,
        flavour: CliFlavour,
        model: impl Into<String>,
        timeout_secs: u64,
        extra_args: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            flavour,
            model: model.into(),
            timeout_secs: timeout_secs.clamp(5, 3600),
            extra_args,
        }
    }

    fn render_prompt(request: &ChatRequest) -> String {
        let mut parts: Vec<String> = Vec::new();
        for message in &request.messages {
            match message.role {
                phoenix_core::Role::System => parts.push(format!("System: {}", message.text())),
                phoenix_core::Role::User => parts.push(format!("User: {}", message.text())),
                phoenix_core::Role::Assistant => {
                    parts.push(format!("Assistant: {}", message.text()))
                }
                phoenix_core::Role::Tool => parts.push(format!("Tool: {}", message.text())),
            }
        }
        if request.tools.is_empty() {
            return parts.join("\n\n");
        }
        let mut out = parts.join("\n\n");
        out.push_str("\n\nAvailable tools:\n");
        for tool in &request.tools {
            out.push_str(&format!(
                "- {}: {}\n",
                tool.name, tool.description
            ));
        }
        out
    }

    async fn run(&self, request: &ChatRequest) -> Result<String, CliError> {
        let prompt = Self::render_prompt(request);
        let mut command = Command::new(self.flavour.binary());
        command.args(self.flavour.arguments(&prompt));
        command.args(&self.extra_args);
        command.stdin(if self.flavour.reads_stdin() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        command.stdout(Stdio::piped());
        command.stderr(Stdio::piped());
        command.kill_on_drop(true);

        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                CliError::NotInstalled(self.flavour.binary().to_string())
            } else {
                CliError::Failed {
                    flavour: self.flavour.as_str().to_string(),
                    reason: error.to_string(),
                }
            }
        })?;

        if self.flavour.reads_stdin() {
            if let Some(mut stdin) = child.stdin.take() {
                use tokio::io::AsyncWriteExt;
                let _ = stdin.write_all(prompt.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        }

        let output = tokio::time::timeout(
            std::time::Duration::from_secs(self.timeout_secs),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| CliError::Timeout {
            flavour: self.flavour.as_str().to_string(),
            seconds: self.timeout_secs,
        })?
        .map_err(|error| CliError::Failed {
            flavour: self.flavour.as_str().to_string(),
            reason: error.to_string(),
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(CliError::Failed {
                flavour: self.flavour.as_str().to_string(),
                reason: if stderr.trim().is_empty() {
                    format!("the command exited with {}", output.status)
                } else {
                    stderr.trim().to_string()
                },
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let answer = stdout.trim().to_string();
        if answer.is_empty() {
            return Err(CliError::Empty {
                flavour: self.flavour.as_str().to_string(),
            });
        }
        Ok(answer)
    }
}

#[async_trait]
impl ChatProvider for CliProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }

    async fn complete(&self, request: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
        let answer = self.run(request).await.map_err(to_provider_error)?;
        Ok(ChatResponse {
            content: answer,
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: phoenix_core::FinishReason::Stop,
            // A CLI subprocess does not report token accounting: AL-05.
            usage: None,
            model: self.model.clone(),
            latency_ms: 0,
            raw_finish: None,
        })
    }

    async fn stream(&self, request: ChatRequest) -> phoenix_core::Result<ChatStream> {
        let answer = self.run(&request).await.map_err(to_provider_error)?;
        let chunk = crate::types::ChatChunk {
            delta_text: answer,
            ..Default::default()
        };
        Ok(Box::pin(futures_util::stream::once(async move { Ok(chunk) })))
    }

    async fn embeddings(
        &self,
        _model: &str,
        _texts: &[String],
    ) -> phoenix_core::Result<Vec<Vec<f32>>> {
        Err(phoenix_core::PhoenixError::provider(
            self.id.clone(),
            "this provider has no embedding endpoint",
        ))
    }

    async fn list_models(&self) -> phoenix_core::Result<Vec<crate::types::UpstreamModel>> {
        Ok(vec![crate::types::UpstreamModel {
            id: self.model.clone(),
            owned_by: Some(self.flavour.as_str().to_string()),
            context_window: Some(200_000),
            capabilities: Vec::new(),
        }])
    }
}

fn to_provider_error(error: CliError) -> phoenix_core::PhoenixError {
    phoenix_core::PhoenixError::provider("cli", error.to_string())
}

pub const CLI_RISK: RiskLevel = RiskLevel::External;

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::Message;

    #[test]
    fn the_flavours_parse_from_their_names() {
        assert_eq!(CliFlavour::parse("claude"), Some(CliFlavour::Claude));
        assert_eq!(CliFlavour::parse("opencode"), Some(CliFlavour::OpenCode));
        assert_eq!(CliFlavour::parse("codex"), Some(CliFlavour::Codex));
        assert_eq!(CliFlavour::parse("nonsense"), None);
    }

    #[test]
    fn the_prompt_keeps_the_roles() {
        let request = ChatRequest::new(
            "model",
            vec![
                Message::system("be brief"),
                Message::user("what is 2 + 2?"),
            ],
        );
        let prompt = CliProvider::render_prompt(&request);
        assert!(prompt.contains("System: be brief"));
        assert!(prompt.contains("User: what is 2 + 2?"));
    }

    #[test]
    fn the_prompt_lists_the_tools() {
        let request = ChatRequest::new("model", vec![Message::user("go")])
            .with_tools(vec![phoenix_core::ToolSpec::new(
                "fs_read",
                "read a file",
                json!({"type": "object"}),
                RiskLevel::ReadOnly,
            )]);
        let prompt = CliProvider::render_prompt(&request);
        assert!(prompt.contains("fs_read"));
    }

    #[test]
    fn a_missing_binary_is_reported_clearly() {
        let provider = CliProvider::new(
            "cli",
            CliFlavour::Claude,
            "model",
            5,
            Vec::new(),
        );
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(async {
                provider
                    .run(&ChatRequest::new("model", vec![Message::user("hi")]))
                    .await
            });
        if let Err(error) = error {
            let message = error.to_string();
            assert!(
                message.contains("claude") || message.contains("codex"),
                "the failure should name the command: {message}"
            );
        }
    }
}
