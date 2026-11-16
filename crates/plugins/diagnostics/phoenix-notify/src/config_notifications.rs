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

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationCondition {
    Always,
    Unfocused,
    Never,
}

#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum NotificationMethod {
    #[default]
    Auto,
    Osc9,
    Bel,
    Kitty,
    Ghostty,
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

#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CompletionSound {
    #[default]
    Off,
    Beep,
    Bell,
    Whale,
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

#[derive(Debug, Clone, Copy, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum SubagentCompletionNotification {
    Always,
    #[default]
    FinalOnly,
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

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct NotificationsConfig {
    #[serde(default)]
    pub sound: Option<CompletionSound>,
    #[serde(default)]
    pub condition: Option<NotificationCondition>,
    #[serde(default)]
    pub method: NotificationMethod,
    #[serde(default = "default_threshold_secs")]
    pub threshold_secs: u64,
    #[serde(default)]
    pub include_summary: bool,

    #[serde(default)]
    pub subagent_completion: SubagentCompletionNotification,

    #[serde(default)]
    pub completion_sound: CompletionSound,

    #[serde(default)]
    pub sound_file: Option<std::path::PathBuf>,

    #[serde(default)]
    pub event_sound: EventSoundConfig,

    #[serde(default)]
    pub quiet: bool,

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

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct NotificationEventsConfig {
    #[serde(default = "default_notification_event_enabled")]
    pub turn_complete: bool,
    #[serde(default = "default_notification_event_enabled")]
    pub subagent_terminal: bool,
    #[serde(default = "default_notification_event_enabled")]
    pub approval_needed: bool,
    #[serde(default = "default_notification_event_enabled")]
    pub input_needed: bool,
    #[serde(default = "default_notification_event_enabled")]
    pub elevation_needed: bool,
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

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct EventSoundConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_event_sound_events")]
    pub events: Vec<String>,
    #[serde(default = "default_event_sound_min_interval_ms")]
    pub min_interval_ms: u64,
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
