//! Shared notification configuration types, vendored from the upstream
//! config crate's `notifications` module.
//!
//! This port of `phoenix-notify` needs only the *deserialization* surface of
//! that module — the typed config vocabulary
//! ([`NotificationsConfig`] and friends) that user config files decode into.
//! The upstream module's config-document editing half
//! (`NotificationSetting`, `NotificationConfigUpdate`, `from_extras`,
//! `edit_extras`, and the `persist*`/`unset`/`apply_update`/`display` helpers
//! that drive them) belongs to the settings UI and CLI, which this crate does
//! not carry, so those impls are dropped here rather than shimmed. All
//! remaining type definitions, serde attributes, defaults, and parse/as_str
//! mappings are verbatim.

use serde::Deserialize;

impl NotificationCondition {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "always" => Some(Self::Always),
            "unfocused" | "away" => Some(Self::Unfocused),
            "never" => Some(Self::Never),
            _ => None,
        }
    }
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Unfocused => "unfocused",
            Self::Never => "never",
        }
    }
}

/// Stable configuration vocabulary shared by category and sound policies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationEvent {
    TurnComplete,
    SubagentTerminal,
    ApprovalNeeded,
    InputNeeded,
    ElevationNeeded,
    ModelNotify,
}

impl NotificationEvent {
    pub const ALL: [Self; 6] = [
        Self::TurnComplete,
        Self::SubagentTerminal,
        Self::ApprovalNeeded,
        Self::InputNeeded,
        Self::ElevationNeeded,
        Self::ModelNotify,
    ];
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TurnComplete => "turn-complete",
            Self::SubagentTerminal => "subagent-terminal",
            Self::ApprovalNeeded => "approval-needed",
            Self::InputNeeded => "input-needed",
            Self::ElevationNeeded => "elevation-needed",
            Self::ModelNotify => "model-notify",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|event| event.as_str() == value)
    }
    pub const fn index(self) -> usize {
        self as usize
    }
}

/// The canonical notification condition; the old TUI field remains a read fallback.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCondition {
    /// Allow configured operator notifications in the foreground; completed
    /// turns have no duration threshold.
    Always,
    /// Notify only while the terminal is genuinely in the background.
    Unfocused,
    /// Suppress all operator notifications.
    Never,
}

/// Notification delivery method (mirrors the terminal host's `Method`).
#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationMethod {
    /// Auto-detect: picks the best protocol for the current terminal
    /// (OSC 9, Kitty OSC 99, Ghostty OSC 777, or Bel).
    #[default]
    Auto,
    /// OSC 9 escape.
    Osc9,
    /// Plain BEL character.
    Bel,
    /// Kitty notification protocol (OSC 99).
    Kitty,
    /// Ghostty notification protocol (OSC 777).
    Ghostty,
    /// Disable notifications.
    Off,
}

impl NotificationMethod {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "osc9" | "osc-9" | "osc_9" => Some(Self::Osc9),
            "bel" | "bell" => Some(Self::Bel),
            "kitty" => Some(Self::Kitty),
            "ghostty" => Some(Self::Ghostty),
            "off" | "none" | "disable" | "disabled" => Some(Self::Off),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Osc9 => "osc9",
            Self::Bel => "bel",
            Self::Kitty => "kitty",
            Self::Ghostty => "ghostty",
            Self::Off => "off",
        }
    }

    #[must_use]
    pub fn names_hint() -> &'static str {
        "auto, osc9, bel, kitty, ghostty, off"
    }
}

fn default_threshold_secs() -> u64 {
    30
}

/// Completion sound options.
#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CompletionSound {
    /// No sound on turn completion.
    #[default]
    Off,
    /// System notification beep. On Windows uses `MessageBeep`.
    Beep,
    /// Terminal BEL character (`\x07`).
    Bell,
    /// Play the bundled whale call.
    Whale,
    /// Play a configured WAV sound file.
    File,
}

impl CompletionSound {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "disable" | "disabled" => Some(Self::Off),
            "beep" => Some(Self::Beep),
            "bell" | "bel" => Some(Self::Bell),
            "file" => Some(Self::File),
            "whale" => Some(Self::Whale),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Beep => "beep",
            Self::Bell => "bell",
            Self::File => "file",
            Self::Whale => "whale",
        }
    }

    #[must_use]
    pub fn names_hint() -> &'static str {
        "off, whale, bell, beep, file"
    }
}

/// Controls when per-subagent completion notifications fire during fleet /
/// workflow runs. Turn-completion notifications are unaffected.
#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SubagentCompletionNotification {
    /// Notify on every subagent completion.
    Always,
    /// One notice for a batch of finished background work (sub-agents,
    /// background shells, durable tasks), sent once no agent, workflow run or
    /// durable task is still running. A running shell never holds it back.
    /// Default: stays quiet mid-run and fires once when the batch drains.
    #[default]
    FinalOnly,
    /// Never fire a subagent-completion notification.
    Off,
}

impl SubagentCompletionNotification {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "always" => Some(Self::Always),
            "final-only" | "finalonly" | "final" => Some(Self::FinalOnly),
            "off" | "none" | "never" | "disable" | "disabled" => Some(Self::Off),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::FinalOnly => "final-only",
            Self::Off => "off",
        }
    }

    #[must_use]
    pub fn names_hint() -> &'static str {
        "always, final-only, off"
    }
}

/// Operator notification configuration (native and terminal transports).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct NotificationsConfig {
    /// One sound choice for every enabled category. Absent preserves legacy sound settings.
    #[serde(default)]
    pub sound: Option<CompletionSound>,
    /// Canonical attention condition; absent falls back to the legacy TUI field.
    #[serde(default)]
    pub condition: Option<NotificationCondition>,
    /// Delivery method: `auto` | `osc9` | `kitty` | `ghostty` | `bel` |
    /// `off`. Default: `auto`.
    /// `auto` resolves to OSC 9 for iTerm.app / Ghostty / WezTerm / Cmux
    /// (detected via `$TERM_PROGRAM` then `$LC_TERMINAL`) and the native macOS
    /// transport where appropriate; unknown terminals fail closed to `off`.
    /// Audible BEL is explicit only. On Windows explicit BEL is routed through
    /// `MessageBeep(MB_OK)`.
    /// Use `method = "osc9"` explicitly when your terminal is OSC-9 capable
    /// but sets neither env var (e.g. Cmux without `LC_TERMINAL`).
    #[serde(default)]
    pub method: NotificationMethod,
    /// Only notify when the turn took at least this many seconds. Default: 30.
    #[serde(default = "default_threshold_secs")]
    pub threshold_secs: u64,
    /// Include a short summary (elapsed time + cost) in the notification body.
    /// Default: `false`.
    #[serde(default)]
    pub include_summary: bool,

    /// When to fire per-subagent completion notifications during fleet /
    /// workflow runs: `always` | `final-only` | `off`. Default: `final-only`
    /// (quiet mid-run, one notification when the batch drains). Set `off` to
    /// silence subagent notifications entirely.
    #[serde(default)]
    pub subagent_completion: SubagentCompletionNotification,

    /// Legacy completion cue, used only when `sound` is absent. Default: `"off"`.
    /// This is opt-in and follows the same foreground/quiet attention policy
    /// as desktop notifications.
    #[serde(default)]
    pub completion_sound: CompletionSound,

    /// Local WAV path for the File choice in canonical or legacy sound mode.
    #[serde(default)]
    pub sound_file: Option<std::path::PathBuf>,

    /// Opt-in per-event sound policy (`[notifications.event_sound]`).
    /// Disabled by default; canonical `sound` overrides its enable/list/quiet choices.
    #[serde(default)]
    pub event_sound: EventSoundConfig,

    /// Quiet mode: suppress every desktop notification (all categories, all
    /// delivery methods) and the paired `[notifications.event_sound]` cues,
    /// without editing `method`, `completion_sound`, or the per-category
    /// switches under `[notifications.events]`. Default: `false`.
    #[serde(default)]
    pub quiet: bool,

    /// Per-category desktop-notification switches
    /// (`[notifications.events]`). Every category defaults to enabled; set
    /// one to `false` to silence that event kind without touching the rest.
    #[serde(default)]
    pub events: NotificationEventsConfig,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            sound: None,
            condition: None,
            method: NotificationMethod::default(),
            threshold_secs: default_threshold_secs(),
            include_summary: false,
            subagent_completion: SubagentCompletionNotification::default(),
            completion_sound: CompletionSound::default(),
            sound_file: None,
            event_sound: EventSoundConfig::default(),
            quiet: false,
            events: NotificationEventsConfig::default(),
        }
    }
}

fn default_notification_event_enabled() -> bool {
    true
}

/// Per-category desktop-notification switches (`[notifications.events]`).
///
/// Categories mirror the closed set of notification kinds in
/// `payload::NotificationKind`. Each defaults to `true`;
/// a disabled category is suppressed across every delivery mechanism
/// (OSC 9, Kitty OSC 99, Ghostty OSC 777, BEL, macOS Notification Center).
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct NotificationEventsConfig {
    /// An agent turn finished successfully. Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub turn_complete: bool,
    /// A sub-agent reached a terminal status. Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub subagent_terminal: bool,
    /// A tool call is blocked waiting for approval. Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub approval_needed: bool,
    /// The agent asked a question and is blocked on the answer.
    /// Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub input_needed: bool,
    /// The sandbox denied an operation and the user must decide.
    /// Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub elevation_needed: bool,
    /// The model called the `notify` tool. Default: `true`.
    #[serde(default = "default_notification_event_enabled")]
    pub model_notify: bool,
}

impl Default for NotificationEventsConfig {
    fn default() -> Self {
        Self {
            turn_complete: true,
            subagent_terminal: true,
            approval_needed: true,
            input_needed: true,
            elevation_needed: true,
            model_notify: true,
        }
    }
}

fn default_event_sound_events() -> Vec<String> {
    vec!["turn-complete".to_string(), "approval-needed".to_string()]
}

fn default_event_sound_min_interval_ms() -> u64 {
    2000
}

/// Opt-in, deterministic per-event sound policy (#4817). Terminal-bell
/// level only: cues are BEL (`\x07`) bytes, a platform-safe no-op on
/// terminals that ignore them. Off by default.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct EventSoundConfig {
    /// Master switch. Default: `false` (nothing is emitted unless opted in).
    #[serde(default)]
    pub enabled: bool,
    /// Allow-list of event names, kebab-case (`"turn-complete"`,
    /// `"subagent-terminal"`, `"approval-needed"`, `"input-needed"`,
    /// `"elevation-needed"`, `"model-notify"`). Unknown names are ignored.
    /// Default: `["turn-complete", "approval-needed"]`.
    #[serde(default = "default_event_sound_events")]
    pub events: Vec<String>,
    /// Minimum milliseconds between two plays of the same event. Default: 2000.
    #[serde(default = "default_event_sound_min_interval_ms")]
    pub min_interval_ms: u64,
    /// Quiet mode: suppress all event sounds without editing the allow-list.
    /// Default: `false`.
    #[serde(default)]
    pub quiet: bool,
}

impl Default for EventSoundConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            events: default_event_sound_events(),
            min_interval_ms: default_event_sound_min_interval_ms(),
            quiet: false,
        }
    }
}
