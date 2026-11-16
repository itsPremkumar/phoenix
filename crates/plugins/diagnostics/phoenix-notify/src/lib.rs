pub mod config_notifications;
pub mod redact;
pub mod sanitize;

pub mod audio;
pub mod delivery;
pub mod payload;
pub mod sound_policy;

use std::time::Duration;

use crate::config_notifications::{NotificationCondition, NotificationMethod, NotificationsConfig};
use payload::NotificationKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Method {
    #[default]
    Auto,
    Osc9,
    Bel,
    MacOS,
    Kitty,
    Ghostty,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Delivered(Method),
    Dispatched(Method),
    DeliveredWithoutSound(Method),
    DispatchedWithoutSound(Method),
    SuppressedBySound,
    SuppressedByAttention,
    SuppressedByThreshold,
    SuppressedByMethod,
    SuppressedByGate,
    UnsupportedTransport,
    DeliveryFailed,
}

impl DeliveryOutcome {
    #[must_use]
    pub fn receipt(self) -> &'static str {
        match self {
            Self::Delivered(_) => "notification sent",
            Self::Dispatched(_) => "notification dispatch attempted",
            Self::DeliveredWithoutSound(_) => "notification sent; sound unavailable",
            Self::DispatchedWithoutSound(_) => "notification dispatch attempted; sound unavailable",
            Self::SuppressedBySound => "notification not sent: sound is off or rate limited",
            Self::SuppressedByAttention => "notification not sent: attention policy blocked it",
            Self::SuppressedByThreshold => "notification not sent: below the duration threshold",
            Self::SuppressedByMethod => "notification not sent: notifications are off",
            Self::SuppressedByGate => {
                "notification not sent: quiet mode or event settings blocked it"
            }
            Self::UnsupportedTransport => {
                "notification not sent: terminal transport is unsupported"
            }
            Self::DeliveryFailed => "notification not sent: terminal delivery failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationGate {
    pub quiet: bool,
    pub turn_complete: bool,
    pub subagent_terminal: bool,
    pub approval_needed: bool,
    pub input_needed: bool,
    pub elevation_needed: bool,
    pub model_notify: bool,
}

impl Default for NotificationGate {
    fn default() -> Self {
        Self {
            quiet: false,
            turn_complete: true,
            subagent_terminal: true,
            approval_needed: true,
            input_needed: true,
            elevation_needed: true,
            model_notify: true,
        }
    }
}

impl NotificationGate {
    #[must_use]
    pub fn from_config(notif: &NotificationsConfig) -> Self {
        Self {
            quiet: notif.quiet,
            turn_complete: notif.events.turn_complete,
            subagent_terminal: notif.events.subagent_terminal,
            approval_needed: notif.events.approval_needed,
            input_needed: notif.events.input_needed,
            elevation_needed: notif.events.elevation_needed,
            model_notify: notif.events.model_notify,
        }
    }

    #[must_use]
    pub fn allows(self, kind: NotificationKind) -> bool {
        if self.quiet {
            return false;
        }
        match kind {
            NotificationKind::TurnComplete => self.turn_complete,
            NotificationKind::SubagentTerminal | NotificationKind::BackgroundTerminal => {
                self.subagent_terminal
            }
            NotificationKind::ApprovalNeeded => self.approval_needed,
            NotificationKind::InputNeeded => self.input_needed,
            NotificationKind::ElevationNeeded => self.elevation_needed,
            NotificationKind::ModelNotify => self.model_notify,
        }
    }

    const QUIET_BIT: u8 = 1 << 0;
    const TURN_COMPLETE_BIT: u8 = 1 << 1;
    const SUBAGENT_TERMINAL_BIT: u8 = 1 << 2;
    const APPROVAL_NEEDED_BIT: u8 = 1 << 3;
    const INPUT_NEEDED_BIT: u8 = 1 << 4;
    const ELEVATION_NEEDED_BIT: u8 = 1 << 5;
    const MODEL_NOTIFY_BIT: u8 = 1 << 6;

    pub const fn to_bits(self) -> u8 {
        (self.quiet as u8 * Self::QUIET_BIT)
            | (self.turn_complete as u8 * Self::TURN_COMPLETE_BIT)
            | (self.subagent_terminal as u8 * Self::SUBAGENT_TERMINAL_BIT)
            | (self.approval_needed as u8 * Self::APPROVAL_NEEDED_BIT)
            | (self.input_needed as u8 * Self::INPUT_NEEDED_BIT)
            | (self.elevation_needed as u8 * Self::ELEVATION_NEEDED_BIT)
            | (self.model_notify as u8 * Self::MODEL_NOTIFY_BIT)
    }

    pub const fn from_bits(bits: u8) -> Self {
        Self {
            quiet: bits & Self::QUIET_BIT != 0,
            turn_complete: bits & Self::TURN_COMPLETE_BIT != 0,
            subagent_terminal: bits & Self::SUBAGENT_TERMINAL_BIT != 0,
            approval_needed: bits & Self::APPROVAL_NEEDED_BIT != 0,
            input_needed: bits & Self::INPUT_NEEDED_BIT != 0,
            elevation_needed: bits & Self::ELEVATION_NEEDED_BIT != 0,
            model_notify: bits & Self::MODEL_NOTIFY_BIT != 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttentionCondition {
    Always = 0,
    Unfocused = 1,
    Never = 2,
}

pub const DEFAULT_UNFOCUSED_GRACE: Duration = Duration::from_secs(2);
#[must_use]
pub fn attention_delivery_allowed_at(
    condition: AttentionCondition,
    focused: bool,
    unfocused_since_ms: u64,
    now_ms: u64,
) -> bool {
    match condition {
        AttentionCondition::Always => true,
        AttentionCondition::Never => false,
        AttentionCondition::Unfocused => {
            !focused
                && unfocused_since_ms > 0
                && now_ms.saturating_sub(unfocused_since_ms)
                    >= DEFAULT_UNFOCUSED_GRACE.as_millis() as u64
        }
    }
}

pub fn native_attention_allowed(
    config: &NotificationsConfig,
    focused: bool,
    unfocused_for: Duration,
) -> bool {
    let condition = match config.condition.unwrap_or(NotificationCondition::Unfocused) {
        NotificationCondition::Always => AttentionCondition::Always,
        NotificationCondition::Unfocused => AttentionCondition::Unfocused,
        NotificationCondition::Never => AttentionCondition::Never,
    };
    let elapsed = unfocused_for.as_millis().min(u128::from(u64::MAX - 1)) as u64;
    attention_delivery_allowed_at(condition, focused, 1, elapsed + 1)
}

#[must_use]
pub fn settings_projection(notif: &NotificationsConfig) -> Option<(Method, Duration, bool)> {
    let method = match notif.method {
        NotificationMethod::Auto => Method::Auto,
        NotificationMethod::Osc9 => Method::Osc9,
        NotificationMethod::Bel => Method::Bel,
        NotificationMethod::Kitty => Method::Kitty,
        NotificationMethod::Ghostty => Method::Ghostty,
        NotificationMethod::Off => Method::Off,
    };
    match notif.condition.unwrap_or(NotificationCondition::Unfocused) {
        NotificationCondition::Always => Some((method, Duration::ZERO, notif.include_summary)),
        NotificationCondition::Unfocused => Some((
            method,
            Duration::from_secs(notif.threshold_secs),
            notif.include_summary,
        )),
        NotificationCondition::Never => None,
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard, OnceLock};

    fn env_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    pub(crate) fn lock_test_env() -> MutexGuard<'static, ()> {
        match env_lock().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}
