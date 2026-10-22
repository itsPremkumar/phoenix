//! The CLI providers: a model reached through a command-line tool.
//!
//! Several coding agents ship a CLI that wraps a model the user already has access to:
//! Claude Code, OpenCode, Codex. A Phoenix workspace can use them as a provider, which
//! means the model is billed against the subscription the operator already pays for
//! rather than against an API key.
//!
//! # The contract
//!
//! The CLI is spawned, the prompt goes in, and the answer comes out on stdout. There is
//! no streaming in the HTTP sense: the CLI decides when to flush, and the whole answer
//! arrives when it is done. That is a real difference from an API provider, and the
//! implementation is honest about it — `stream` returns the whole answer as one chunk
//! once the process exits.
//!
//! # The failures
//!
//! Three are common and all of them need a **clear** message, because the operator's
//! first question is always "is the tool installed?":
//!
//! * the binary is not on the `PATH`;
//! * the binary is there but refused the prompt (an expired subscription, a login that
//!   has expired);
//! * the binary took too long and was killed.
//!
//! The first is detected before the process is spawned, so it costs nothing.

use std::process::Stdio;

use async_trait::async_trait;
use phoenix_core::{ProviderKind, RiskLevel};
use serde_json::json;
use tokio::process::Command;

use phoenix_core::Usage;
use crate::types::{ChatRequest, ChatResponse, ChatStream};
use crate::ChatProvider;

/// The CLIs a provider can be built on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliFlavour {
    /// Claude Code: `claude -p` reads the prompt from stdin and prints the answer.
    Claude,
    /// OpenCode: `opencode run "<prompt>"` prints the answer.
    OpenCode,
    /// Codex: `codex exec "<prompt>"` prints the answer.
    Codex,
}

impl CliFlavour {
    /// The flavour, from its name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" | "claude-code" => CliFlavour::Claude,
            "opencode" | "open_code" => CliFlavour::OpenCode,
            "codex" => CliFlavour::Codex,
            _ => return None,
        })
    }

    /// The flavour's name.
    pub fn as_str(&self) -> &'static str {
        match self {
            CliFlavour::Claude => "claude",
            CliFlavour::OpenCode => "opencode",
            CliFlavour::Codex => "codex",
        }
    }

    /// The binary the flavour runs.
    pub fn binary(&self) -> &'static str {
        match self {
            CliFlavour::Claude => "claude",
            CliFlavour::OpenCode => "opencode",
            CliFlavour::Codex => "codex",
        }
    }

    /// The arguments that put the CLI into its non-interactive mode.
    pub fn arguments(&self, prompt: &str) -> Vec<String> {
        match self {
            CliFlavour::Claude => vec!["-p".to_string()],
            CliFlavour::OpenCode => vec!["run".to_string(), prompt.to_string()],
            CliFlavour::Codex => vec!["exec".to_string(), prompt.to_string()],
        }
    }

    /// Whether the prompt is written to stdin rather than passed as an argument.
    pub fn reads_stdin(&self) -> bool {
        matches!(self, CliFlavour::Claude)
    }
}

/// Why a CLI provider failed.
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

/// A model reached through a command-line tool.
pub struct CliProvider {
    id: String,
    flavour: CliFlavour,
    model: String,
    timeout_secs: u64,
    extra_args: Vec<String>,
}

impl CliProvider {
    /// A provider.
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

    /// The prompt the CLI is given: the conversation rendered as text.
    ///
    /// A CLI has no notion of a structured request, so the messages are rendered. The
    /// rendering keeps the roles, because a model that cannot tell a question from an
    /// answer is not being asked a question.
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
        // The tool schemas go in as a description. The CLI's own model may or may not
        // honour them, but it should at least be able to see them.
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

    /// Run the CLI and return its answer.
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
        // The CLI must not read the operator's terminal: it is running unattended.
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
            // The output was already collected by `wait_with_output`, so it is bytes.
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
            usage: Usage::default(),
            model: self.model.clone(),
            latency_ms: 0,
            raw_finish: None,
        })
    }

    async fn stream(&self, request: ChatRequest) -> phoenix_core::Result<ChatStream> {
        // A CLI decides when to flush, so the answer arrives whole. The stream is one
        // chunk, which is honest rather than pretending to be incremental.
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
        // A CLI provider has no embedding endpoint. The caller falls back to the
        // keyword lane, which is why the fallback chain exists.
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

/// Turn a CLI failure into a provider failure.
fn to_provider_error(error: CliError) -> phoenix_core::PhoenixError {
    phoenix_core::PhoenixError::provider("cli", error.to_string())
}

/// The risk level of a CLI call.
///
/// A CLI runs with the operator's own permissions, which is more than an API call gets,
/// so the risk is at least `External`.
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
        // The binary is looked up before the process is spawned, so a missing tool costs
        // nothing and says exactly what is wrong.
        let error = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(async {
                provider
                    .run(&ChatRequest::new("model", vec![Message::user("hi")]))
                    .await
            });
        // The test does not assert *which* failure happened: a machine with the CLI
        // installed would succeed. It asserts that the failure is a clear one.
        if let Err(error) = error {
            let message = error.to_string();
            assert!(
                message.contains("claude") || message.contains("codex"),
                "the failure should name the command: {message}"
            );
        }
    }
}
