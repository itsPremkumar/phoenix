use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use crate::daemon_client::DaemonClient;
use crate::daemon_client::DaemonClientEvent;
use crate::daemon_reconnect::RecoveryKind;
use crate::exit_guard::ExitGuard;
use crate::keybindings::KeybindingsManager;
use crate::session_ui::SessionUi;
use crate::view::AgentView;

mod onboarding;

use onboarding::{run_onboarding_phase, PaneDrive};

mod headless;

use headless::HeadlessSettle;

mod render;

pub use headless::{HeadlessPlan, HeadlessStep, UiMode};
pub use onboarding::{ModelReadiness, OnboardingSink, OnboardingTask};
pub(crate) use render::write_flush_rows;
use render::{
    apply_startup_chrome, check_tmux_keyboard_setup, spawn_session_reader, Renderer,
    TerminalHandoff,
};

mod reconnect;

use reconnect::{
    arm_shutdown_recovery, ReconnectConnect, ReconnectLoop, SessionReconnect,
    SESSION_RECONNECT_ATTEMPT_TIMEOUT_S,
};
#[cfg(test)]
use reconnect::{DAEMON_SHUTDOWN_RECONNECT_WINDOW, SHUTDOWN_RECONNECT_RETRY};

mod run;

pub use run::{run_interactive, run_interactive_agents_view_open};

use crossterm::event::KeyEvent;
use crossterm::terminal;
use ratatui::Terminal;
use tokio::sync::mpsc;

#[cfg(test)]
pub(crate) mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSelection {
    New,
    NewChild {
        parent_session_file: PathBuf,
        rlm_depth: u32,
    },
    Attach(String),
    Resume(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionPanel {
    Shells {
        shell_id: Option<String>,
    },
    FactoryRuns,
}

pub const TELEMETRY_EXIT_TIMEOUT_MS: u64 = 500;

pub(crate) const ACTIVITY_POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelSelection {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub thinking: Option<phoenix_agent_types::ai::ModelThinkingLevel>,
}

pub trait InteractionTelemetry: Send + Sync {
    fn scroll_used(
        &self,
        action: &'static str,
        resumed_following: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn selection_used(&self, lines: usize) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn click_used(&self, surface: &'static str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn command_used(&self, command: &'static str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn feature_outcome(
        &self,
        feature: &'static str,
        outcome: &'static str,
        duration_ms: Option<u64>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn input_stage(
        &self,
        input_id: String,
        stage: &'static str,
        outcome: &'static str,
        duration_ms: u64,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn client_exit(
        &self,
        reason: &'static str,
        turn_active: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn subagents_view_opened(
        &self,
        children_total: u64,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn scoped_agent_created(&self, depth: u32) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn activity_opened(&self, kind: &'static str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn menu_opened(
        &self,
        menu: &'static str,
        source: &'static str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn image_pasted(&self, mime_type: &str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn queued_input(
        &self,
        lane: &'static str,
        steering_mode: String,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn queue_edited(&self, action: &'static str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn suspend_used(&self, outcome: &'static str) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn enhanced_keys(
        &self,
        kitty: bool,
        modify_other_keys: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn hyperlinks_active(&self, enabled: bool) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn bash_shortcut_used(
        &self,
        excluded: bool,
        side_conversation: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn bash_bang_executed(
        &self,
        duration_bucket: &'static str,
        exit_class: &'static str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn prompt_stash(
        &self,
        action: &'static str,
        had_images: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn external_editor_used(
        &self,
        outcome: &'static str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn scoped_models_used(
        &self,
        action: &'static str,
        scoped: bool,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn agents_view_action(
        &self,
        action: &'static str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
    fn ipython_bash_rendered(
        &self,
        bash_lines: usize,
        cell_lines: usize,
        count: usize,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

#[derive(Clone)]
pub struct InteractiveOptions {
    pub socket_path: PathBuf,
    pub cwd: PathBuf,
    pub model_catalog: Vec<phoenix_agent_types::ai::Model>,
    pub model_configured_providers: std::collections::HashSet<String>,
    pub model_recent_models: Vec<String>,
    pub default_thinking_level: Option<String>,
    pub session_dir: Option<PathBuf>,
    pub script_path: Option<PathBuf>,
    pub model_selection: ModelSelection,
    pub models: Option<Vec<String>>,
    pub no_session: bool,
    pub session: SessionSelection,
    pub initial_message: Option<String>,
    pub show_images: bool,
    pub fullscreen_mouse: bool,
    pub theme: String,
    pub code_block_indent: String,
    pub tree_filter_mode: String,
    pub branch_summary_skip_prompt: bool,
    pub version: String,
    pub onboarding: Option<OnboardingTask>,
    pub telemetry_disabled: Option<bool>,
    pub client_auth: Option<crate::client_auth::ClientAuthCommandsHandle>,
    pub traces: Option<crate::traces::TracesCommandsHandle>,
    pub provider_auth: Option<crate::provider_auth::ProviderAuthCommandsHandle>,
    pub update_commands: Option<crate::update_command::UpdateCommandsHandle>,
    pub telemetry: Option<std::sync::Arc<dyn InteractionTelemetry>>,
    pub keybindings: KeybindingsManager,
    pub prompt_stash: std::sync::Arc<std::sync::Mutex<crate::prompt_stash::PromptStashStore>>,
    pub session_rlm_depth: Option<u32>,
    pub session_has_children: bool,
    pub restore_dock_focus: bool,
    pub client_settings: Option<std::sync::Arc<dyn crate::client_settings::ClientSettings>>,
}

#[allow(clippy::missing_fields_in_debug)]
impl std::fmt::Debug for InteractiveOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InteractiveOptions")
            .field("socket_path", &self.socket_path)
            .field("cwd", &self.cwd)
            .field("session_dir", &self.session_dir)
            .field("script_path", &self.script_path)
            .field("model_selection", &self.model_selection)
            .field("models", &self.models)
            .field("model_catalog", &self.model_catalog)
            .field("no_session", &self.no_session)
            .field("session", &self.session)
            .field("initial_message", &self.initial_message)
            .field("theme", &self.theme)
            .field("code_block_indent", &self.code_block_indent)
            .field("version", &self.version)
            .field("onboarding", &self.onboarding)
            .field("telemetry_disabled", &self.telemetry_disabled)
            .field("fullscreen_mouse", &self.fullscreen_mouse)
            .field("client_auth", &self.client_auth)
            .field("keybindings", &self.keybindings.get_effective_config())
            .finish()
    }
}

impl InteractiveOptions {
    #[must_use]
    pub fn create_config(&self) -> Value {
        let mut config = json!({
            "cwd": self.cwd.display().to_string(),
            "executionMode": "interactive",
        });
        if let Some(session_dir) = &self.session_dir {
            config["sessionDir"] = json!(session_dir.display().to_string());
        }
        if let Some(script) = &self.script_path {
            config["script"] = json!(script.display().to_string());
        }
        if let Some(provider) = &self.model_selection.provider {
            config["provider"] = json!(provider);
        }
        if let Some(model) = &self.model_selection.model {
            config["model"] = json!(model);
        }
        if let Some(api_key) = &self.model_selection.api_key {
            config["apiKey"] = json!(api_key);
        }
        if let Some(thinking) = self.model_selection.thinking {
            config["thinking"] = json!(thinking.wire_name());
        }
        if let Some(models) = &self.models {
            config["models"] = json!(models);
        }
        if self.telemetry_disabled == Some(true) {
            config["telemetryDisabled"] = json!(true);
        }
        if let SessionSelection::NewChild {
            parent_session_file,
            rlm_depth,
        } = &self.session
        {
            config["parentSessionPath"] = json!(parent_session_file.to_string_lossy());
            config["rlmDepth"] = json!(rlm_depth);
        }
        config
    }
}

#[derive(Debug, Clone, Default)]
pub struct InteractiveOutcome {
    pub active_session_id: String,
    pub session_id: String,
    pub resume_hint: Option<String>,
    pub last_assistant_text: Option<String>,
    pub frames: Vec<String>,
    pub clipboard_emissions: Vec<String>,
    pub return_to_agents_view: bool,
    pub agents_view_scope: Option<crate::agents_view::AgentsViewScope>,
    pub selection_request: Option<SessionSelection>,
    pub copies: Vec<String>,
    pub opened_urls: Vec<String>,
    pub agents_view_notice: Option<String>,
    pub handoff_seeds: u32,
}

enum UiInput {
    Key(KeyEvent),
    Paste(String),
    Mouse(crate::mouse::MouseEvent),
    Submit(String),
    SubmitAndSettle {
        text: String,
        timeout_ms: u64,
    },
    SettleIdle,
    InputChunkEnd,
    WaitIdle {
        timeout_ms: u64,
    },
    WaitRender {
        needle: String,
        timeout_ms: u64,
    },
    WaitGone {
        needle: String,
        timeout_ms: u64,
    },
    ScrollTop,
    Timestamp(std::sync::mpsc::Sender<(Instant, usize)>),
    Resize,
    HeadlessDone,
}
