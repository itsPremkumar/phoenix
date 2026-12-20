//! Safety policy: destructive classification and the local confirm gate.

use serde::{Deserialize, Serialize};

use crate::error::ControlError;

/// Default rate limit for a desktop session.
const DEFAULT_MAX_ACTIONS_PER_SECOND: u32 = 20;

/// Default pointer deadband that counts as physical takeover.
const DEFAULT_TAKEOVER_DEADBAND_PX: i32 = 8;

/// Words that mark an action as destructive.
///
/// Matched as whole words (case-insensitively) against an action label; this
/// is the single authority for the classification vocabulary.
const DESTRUCTIVE_WORDS: &[&str] = &[
    "delete",
    "remove",
    "trash",
    "erase",
    "send",
    "submit",
    "purchase",
    "buy",
    "pay",
    "checkout",
    "format",
    "wipe",
    "rm",
    "rmdir",
    "del",
    "shred",
    "unlink",
    "mkfs",
    "dd",
    "wipefs",
    "truncate",
    "chmod",
    "chown",
    "chgrp",
    "setfacl",
    "remove-item",
    "diskpart",
    "icacls",
    "revoke",
    "grant",
];

/// Words that mark an action as leaving the machine.
const EXTERNAL_WORDS: &[&str] = &["post", "publish", "upload", "share", "transfer"];

/// How consequential an action label looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestructiveClass {
    /// Deletes, overwrites, submits or otherwise cannot be undone.
    Destructive,
    /// Publishes or shares something outside the machine.
    External,
    /// Read-only or easily reversible.
    Benign,
}

/// Classify a human-readable action label by whole-word match.
///
/// A label carrying any destructive word is [`DestructiveClass::Destructive`]
/// even when it also carries an external word; otherwise an external word
/// makes it [`DestructiveClass::External`]; everything else is
/// [`DestructiveClass::Benign`].
#[must_use]
pub fn classify(label: &str) -> DestructiveClass {
    let mut external = false;
    for word in words(label) {
        if is_listed(word, DESTRUCTIVE_WORDS) {
            return DestructiveClass::Destructive;
        }
        external |= is_listed(word, EXTERNAL_WORDS);
    }
    if external {
        DestructiveClass::External
    } else {
        DestructiveClass::Benign
    }
}

/// Split a label into words, keeping internal hyphens (`remove-item`).
fn words(label: &str) -> impl Iterator<Item = &str> {
    label
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|word| !word.is_empty())
}

/// True when `word` equals one of `list`, ignoring ASCII case.
fn is_listed(word: &str, list: &[&str]) -> bool {
    list.iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(word))
}

/// When a local confirmation is required before executing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmPolicy {
    /// Confirm destructive actions only.
    #[default]
    Destructive,
    /// Confirm every action.
    Always,
    /// Never confirm locally; the destructive gate still applies elsewhere.
    Never,
}

/// Limits and confirmation rules for one desktop session.
///
/// Missing fields decode to their defaults and unknown fields are rejected,
/// so a misspelled setting fails instead of being silently ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SafetyPolicy {
    /// When local confirmation is required.
    pub confirm: ConfirmPolicy,
    /// Window titles allowed to receive input; empty allows every window.
    ///
    /// Entries match a window title exactly, ignoring surrounding whitespace
    /// and ASCII case.
    pub allowed_windows: Vec<String>,
    /// Whether clipboard paste actions are allowed.
    pub allow_paste: bool,
    /// Upper bound on executed actions per second, enforced by the owner.
    pub max_actions_per_second: u32,
    /// Pointer movement in pixels that counts as physical takeover.
    pub takeover_deadband_px: i32,
}

impl Default for SafetyPolicy {
    fn default() -> Self {
        Self {
            confirm: ConfirmPolicy::default(),
            allowed_windows: Vec::new(),
            allow_paste: true,
            max_actions_per_second: DEFAULT_MAX_ACTIONS_PER_SECOND,
            takeover_deadband_px: DEFAULT_TAKEOVER_DEADBAND_PX,
        }
    }
}

impl SafetyPolicy {
    /// Decide what must happen before an action labelled `label` may run.
    ///
    /// Returns `Ok(true)` when a local confirmation is required, `Ok(false)`
    /// when the action may proceed, and an error when policy refuses it.
    /// Rate limiting is stateful and is enforced by the session owner, not by
    /// this stateless gate.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::Denied`] when the action's window is outside
    /// [`Self::allowed_windows`] or when a paste is attempted while
    /// [`Self::allow_paste`] is false.
    pub fn gate(&self, label: &str, window: Option<&str>) -> Result<bool, ControlError> {
        if !self.allowed_windows.is_empty() {
            let window_allowed = window.is_some_and(|title| {
                self.allowed_windows
                    .iter()
                    .any(|allowed| allowed.trim().eq_ignore_ascii_case(title.trim()))
            });
            if !window_allowed {
                return Err(ControlError::Denied(format!(
                    "window `{}` is not on the allowed window list",
                    window.unwrap_or("<none>")
                )));
            }
        }
        if !self.allow_paste && words(label).any(|word| word.eq_ignore_ascii_case("paste")) {
            return Err(ControlError::Denied(
                "clipboard paste is disabled by policy".into(),
            ));
        }
        let needs_review = match self.confirm {
            ConfirmPolicy::Always => true,
            ConfirmPolicy::Destructive => classify(label) == DestructiveClass::Destructive,
            ConfirmPolicy::Never => false,
        };
        Ok(needs_review)
    }

    /// Check the policy's limit values.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the rate limit is zero,
    /// the takeover deadband is negative, or an allowed window entry is blank.
    pub fn validate(&self) -> Result<(), ControlError> {
        if self.max_actions_per_second == 0 {
            return Err(ControlError::InvalidRequest(
                "max_actions_per_second must be at least 1".into(),
            ));
        }
        if self.takeover_deadband_px < 0 {
            return Err(ControlError::InvalidRequest(format!(
                "takeover_deadband_px must not be negative (got {})",
                self.takeover_deadband_px
            )));
        }
        if self
            .allowed_windows
            .iter()
            .any(|title| title.trim().is_empty())
        {
            return Err(ControlError::InvalidRequest(
                "an allowed window entry is blank".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{classify, ConfirmPolicy, DestructiveClass, SafetyPolicy};
    use crate::error::ControlError;

    #[test]
    fn labels_are_classified_by_whole_word() {
        let cases = [
            ("Delete file", DestructiveClass::Destructive),
            ("Submit form", DestructiveClass::Destructive),
            ("Read page", DestructiveClass::Benign),
            ("Upload the report", DestructiveClass::External),
            ("Post a comment", DestructiveClass::External),
            ("rm -rf build", DestructiveClass::Destructive),
            ("Remove-Item C:\\temp", DestructiveClass::Destructive),
            ("Formatting help", DestructiveClass::Benign),
            ("SEND MESSAGE", DestructiveClass::Destructive),
            (
                "Share the summary and delete it",
                DestructiveClass::Destructive,
            ),
        ];
        for (label, expected) in cases {
            assert_eq!(classify(label), expected, "label `{label}`");
        }
    }

    #[test]
    fn confirm_policy_decides_whether_review_is_needed() -> Result<(), ControlError> {
        let destructive = SafetyPolicy::default();
        assert!(destructive.gate("Delete file", None)?);
        assert!(!destructive.gate("Read page", None)?);

        let always = SafetyPolicy {
            confirm: ConfirmPolicy::Always,
            ..SafetyPolicy::default()
        };
        assert!(always.gate("Read page", None)?);

        let never = SafetyPolicy {
            confirm: ConfirmPolicy::Never,
            ..SafetyPolicy::default()
        };
        assert!(!never.gate("Delete file", None)?);
        Ok(())
    }

    #[test]
    fn a_window_outside_the_allowed_list_is_denied_even_with_confirm_never() {
        let policy = SafetyPolicy {
            confirm: ConfirmPolicy::Never,
            allowed_windows: vec!["Notepad".into()],
            ..SafetyPolicy::default()
        };
        assert!(matches!(
            policy.gate("Move pointer", Some("Terminal")),
            Err(ControlError::Denied(_))
        ));
        assert!(matches!(
            policy.gate("Move pointer", None),
            Err(ControlError::Denied(_))
        ));
    }

    #[test]
    fn an_allowed_window_passes_the_gate() -> Result<(), ControlError> {
        let policy = SafetyPolicy {
            allowed_windows: vec!["Notepad".into()],
            ..SafetyPolicy::default()
        };
        assert!(!policy.gate("Read page", Some("notepad"))?);
        Ok(())
    }

    #[test]
    fn a_zero_rate_limit_is_rejected() {
        let policy = SafetyPolicy {
            max_actions_per_second: 0,
            ..SafetyPolicy::default()
        };
        assert!(matches!(
            policy.validate(),
            Err(ControlError::InvalidRequest(_))
        ));
    }

    #[test]
    fn a_negative_deadband_is_rejected() {
        let policy = SafetyPolicy {
            takeover_deadband_px: -1,
            ..SafetyPolicy::default()
        };
        assert!(matches!(
            policy.validate(),
            Err(ControlError::InvalidRequest(_))
        ));
    }

    #[test]
    fn paste_is_denied_when_disabled() {
        let policy = SafetyPolicy {
            allow_paste: false,
            ..SafetyPolicy::default()
        };
        assert!(matches!(
            policy.gate("Paste from clipboard", None),
            Err(ControlError::Denied(_))
        ));
        assert!(policy.gate("Type text", None).is_ok());
    }

    #[test]
    fn a_partial_safety_policy_decodes_with_defaults() -> Result<(), Box<dyn std::error::Error>> {
        let policy: SafetyPolicy = serde_json::from_str(r#"{"allow_paste": false}"#)?;
        assert_eq!(
            policy,
            SafetyPolicy {
                allow_paste: false,
                ..SafetyPolicy::default()
            }
        );
        Ok(())
    }

    #[test]
    fn an_unknown_safety_policy_field_is_rejected() {
        let result: Result<SafetyPolicy, serde_json::Error> =
            serde_json::from_str(r#"{"confirm": "always", "surprise": true}"#);
        assert!(result.is_err());
    }

    #[test]
    fn a_full_safety_policy_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let policy = SafetyPolicy {
            confirm: ConfirmPolicy::Always,
            allowed_windows: vec!["Notepad".into()],
            allow_paste: false,
            max_actions_per_second: 5,
            takeover_deadband_px: 3,
        };
        let json = serde_json::to_string(&policy)?;
        let back: SafetyPolicy = serde_json::from_str(&json)?;
        assert_eq!(back, policy);
        Ok(())
    }

    /// Mirrors the serde contract of `ControlSettings` in the
    /// `phoenix-desktop-control` plugin, which owns the real type: a
    /// `#[serde(default, deny_unknown_fields)]` wrapper around a
    /// [`SafetyPolicy`]. It is duplicated here only because that crate
    /// depends on this one and cannot be depended on back.
    #[derive(Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct ControlSettingsShape {
        safety: SafetyPolicy,
    }

    #[test]
    fn control_settings_with_a_partial_safety_object_decodes(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let settings: ControlSettingsShape =
            serde_json::from_str(r#"{"safety": {"allow_paste": true}}"#)?;
        assert_eq!(settings.safety, SafetyPolicy::default());

        let tuned: ControlSettingsShape =
            serde_json::from_str(r#"{"safety": {"max_actions_per_second": 5}}"#)?;
        assert_eq!(tuned.safety.max_actions_per_second, 5);
        assert_eq!(tuned.safety.confirm, ConfirmPolicy::default());

        let empty: ControlSettingsShape = serde_json::from_str("{}")?;
        assert_eq!(empty.safety, SafetyPolicy::default());
        Ok(())
    }
}
