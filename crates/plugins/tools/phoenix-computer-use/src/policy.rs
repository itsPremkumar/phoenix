//! Typed actions and the policy that gates them.

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::error::ComputerError;

/// Rule name carried by an app-allowlist refusal.
pub const RULE_APP_ALLOWLIST: &str = "app_allowlist";
/// Rule name carried by a password-field refusal.
pub const RULE_PASSWORD_FIELD: &str = "password_field";
/// Rule name carried by a rate-limit refusal.
pub const RULE_RATE_LIMIT: &str = "action_rate_limit";

/// The rolling window the action rate limit is measured over.
pub const RATE_WINDOW: Duration = Duration::from_secs(1);

/// Upper bound on one text payload (typed text or a set-value).
pub const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Which app and window a request targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// App name, executable name, or path.
    pub app: String,
    /// Window title, z-order index, or `id:<number>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// Ask an observation for a screenshot. Actions ignore it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_screenshot: bool,
}

impl Target {
    #[must_use]
    pub fn new(app: impl Into<String>) -> Self {
        Self {
            app: app.into(),
            window: None,
            include_screenshot: false,
        }
    }

    #[must_use]
    pub fn with_window(mut self, window: impl Into<String>) -> Self {
        self.window = Some(window.into());
        self
    }

    #[must_use]
    pub fn with_screenshot(mut self, include: bool) -> Self {
        self.include_screenshot = include;
        self
    }
}

/// Mouse buttons the driver accepts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseButton {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }
}

/// Wheel directions the driver accepts with an amount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

impl ScrollDirection {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// One logical screen point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// The typed verbs the model may request. Nothing outside this enum reaches a
/// backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ActionVerb {
    /// Press an element, or click a logical point.
    Click {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y: Option<i32>,
        #[serde(default)]
        button: MouseButton,
        #[serde(default = "default_click_count")]
        count: u8,
    },
    /// Type text into the focused control or a target element.
    Type {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
    },
    /// Press a key combination such as `ctrl+s`.
    Key { keys: String },
    /// Turn the wheel at the pointer or over an element.
    Scroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        element: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dx: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dy: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<ScrollDirection>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        amount: Option<u32>,
    },
    /// Drag through at least two logical points.
    Drag {
        path: Vec<Point>,
        #[serde(default)]
        button: MouseButton,
    },
    /// Replace an element's value.
    SetValue { element: u64, value: String },
    /// Perform one allowlisted accessibility action on an element.
    InvokeAction { element: u64, name: String },
    /// Focus an element.
    Focus { element: u64 },
}

fn default_click_count() -> u8 {
    1
}

fn invalid(reason: impl Into<String>) -> ComputerError {
    ComputerError::InvalidArguments {
        reason: reason.into(),
    }
}

fn check_text(text: &str, field: &str) -> Result<(), ComputerError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(invalid(format!(
            "{field} is {} bytes; the limit is {MAX_TEXT_BYTES}",
            text.len()
        )));
    }
    Ok(())
}

impl ActionVerb {
    /// The wire verb name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Key { .. } => "key",
            Self::Scroll { .. } => "scroll",
            Self::Drag { .. } => "drag",
            Self::SetValue { .. } => "set_value",
            Self::InvokeAction { .. } => "invoke_action",
            Self::Focus { .. } => "focus",
        }
    }

    /// The element this verb targets, when it targets one.
    #[must_use]
    pub fn element(&self) -> Option<u64> {
        match self {
            Self::Click { element, .. }
            | Self::Type { element, .. }
            | Self::Scroll { element, .. } => *element,
            Self::SetValue { element, .. }
            | Self::InvokeAction { element, .. }
            | Self::Focus { element } => Some(*element),
            Self::Key { .. } | Self::Drag { .. } => None,
        }
    }

    /// Reject requests the driver could not perform.
    ///
    /// # Errors
    ///
    /// Returns [`ComputerError::InvalidArguments`] for an empty field, an
    /// ambiguous click target, a count outside 1..=3, a scroll without a
    /// delta or direction, an oversized text, or a drag with fewer than two
    /// points.
    pub fn validate(&self) -> Result<(), ComputerError> {
        match self {
            Self::Click {
                element,
                x,
                y,
                count,
                ..
            } => {
                if !(1..=3).contains(count) {
                    return Err(invalid("click count must be 1, 2 or 3"));
                }
                match (element, x, y) {
                    (Some(_), None, None) | (None, Some(_), Some(_)) => Ok(()),
                    (Some(_), _, _) => Err(invalid(
                        "click takes either an element or a point, not both",
                    )),
                    _ => Err(invalid("click needs an element index or both x and y")),
                }
            }
            Self::Type { text, .. } => check_text(text, "text"),
            Self::Key { keys } => {
                if keys.trim().is_empty() {
                    Err(invalid("keys must not be empty"))
                } else {
                    check_text(keys, "keys")
                }
            }
            Self::Scroll {
                dx,
                dy,
                direction,
                amount,
                ..
            } => {
                if dx.is_none() && dy.is_none() && direction.is_none() {
                    return Err(invalid("scroll needs dx/dy or a direction"));
                }
                if direction.is_none() && amount.is_some() {
                    return Err(invalid("scroll amount needs a direction"));
                }
                Ok(())
            }
            Self::Drag { path, .. } => {
                if path.len() < 2 {
                    Err(invalid("drag needs at least two points"))
                } else {
                    Ok(())
                }
            }
            Self::SetValue { value, .. } => check_text(value, "value"),
            Self::InvokeAction { name, .. } => {
                if name.trim().is_empty() {
                    Err(invalid("action name must not be empty"))
                } else {
                    check_text(name, "action name")
                }
            }
            Self::Focus { .. } => Ok(()),
        }
    }
}

/// One typed action: a target plus one of the allowed verbs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComputerAction {
    #[serde(flatten)]
    pub target: Target,
    #[serde(flatten)]
    pub verb: ActionVerb,
}

impl ComputerAction {
    #[must_use]
    pub fn new(target: Target, verb: ActionVerb) -> Self {
        Self { target, verb }
    }

    /// # Errors
    ///
    /// Returns [`ComputerError::InvalidArguments`] when the verb is malformed.
    pub fn validate(&self) -> Result<(), ComputerError> {
        self.verb.validate()
    }
}

/// Allowlist, password-field and rate-limit policy for one session.
///
/// Cloning shares the same rolling rate window.
#[derive(Debug, Clone)]
pub struct ActionPolicy {
    inner: std::sync::Arc<PolicyInner>,
}

#[derive(Debug)]
struct PolicyInner {
    allowlist: Vec<String>,
    rate_limit: u32,
    hits: Mutex<VecDeque<Instant>>,
}

impl ActionPolicy {
    #[must_use]
    pub fn new(allowlist: Vec<String>, rate_limit: u32) -> Self {
        let allowlist = allowlist
            .into_iter()
            .map(|app| app.trim().to_owned())
            .filter(|app| !app.is_empty())
            .collect();
        Self {
            inner: std::sync::Arc::new(PolicyInner {
                allowlist,
                rate_limit,
                hits: Mutex::new(VecDeque::new()),
            }),
        }
    }

    #[must_use]
    pub fn from_settings(settings: &crate::ComputerUseSettings) -> Self {
        Self::new(settings.allowlist.clone(), settings.action_rate_limit)
    }

    #[must_use]
    pub fn allowlist(&self) -> &[String] {
        &self.inner.allowlist
    }

    #[must_use]
    pub fn rate_limit(&self) -> u32 {
        self.inner.rate_limit
    }

    /// Whether `app` matches an allowlist entry.
    ///
    /// An entry matches the app string, or the file name of an app path,
    /// case-insensitively. An empty allowlist matches nothing.
    #[must_use]
    pub fn allows_app(&self, app: &str) -> bool {
        let app = app.trim();
        if app.is_empty() {
            return false;
        }
        let file_name = Path::new(app).file_name().and_then(std::ffi::OsStr::to_str);
        self.inner.allowlist.iter().any(|allowed| {
            app.eq_ignore_ascii_case(allowed)
                || file_name.is_some_and(|name| name.eq_ignore_ascii_case(allowed))
        })
    }

    /// # Errors
    ///
    /// Returns [`ComputerError::PolicyDenied`] with rule
    /// [`RULE_APP_ALLOWLIST`] when the app is not allowlisted.
    pub fn check_app(&self, app: &str) -> Result<(), ComputerError> {
        if self.allows_app(app) {
            return Ok(());
        }
        let reason = if self.inner.allowlist.is_empty() {
            format!("no app allowlist is configured, so `{app}` is denied")
        } else {
            format!("`{app}` is not in the allowlist {:?}", self.inner.allowlist)
        };
        Err(ComputerError::PolicyDenied {
            rule: RULE_APP_ALLOWLIST,
            reason,
        })
    }

    /// # Errors
    ///
    /// Returns [`ComputerError::PolicyDenied`] when the app is not
    /// allowlisted.
    pub fn check_observe(&self, target: &Target) -> Result<(), ComputerError> {
        self.check_app(&target.app)
    }

    /// # Errors
    ///
    /// Returns [`ComputerError::InvalidArguments`] for a malformed verb,
    /// [`ComputerError::PolicyDenied`] for a non-allowlisted app,
    /// [`ComputerError::PasswordField`] for a secure element, or
    /// [`ComputerError::RateLimited`] past the rolling limit.
    pub fn check_action(
        &self,
        action: &ComputerAction,
        secure: &BTreeSet<u64>,
        now: Instant,
    ) -> Result<(), ComputerError> {
        action.validate()?;
        self.check_app(&action.target.app)?;
        if let Some(element) = action.verb.element() {
            let reads_or_writes = matches!(
                action.verb,
                ActionVerb::SetValue { .. }
                    | ActionVerb::Type { .. }
                    | ActionVerb::InvokeAction { .. }
            );
            if reads_or_writes && secure.contains(&element) {
                return Err(ComputerError::PasswordField { element });
            }
        }
        self.check_rate(now)
    }

    /// Record one action against the rolling window.
    ///
    /// # Errors
    ///
    /// Returns [`ComputerError::RateLimited`] when the window already holds
    /// `action_rate_limit` actions.
    pub fn check_rate(&self, now: Instant) -> Result<(), ComputerError> {
        let mut hits = lock(&self.inner.hits);
        hits.retain(|hit| now.saturating_duration_since(*hit) < RATE_WINDOW);
        let limit = usize::try_from(self.inner.rate_limit).unwrap_or(usize::MAX);
        if hits.len() >= limit {
            return Err(ComputerError::RateLimited {
                limit: self.inner.rate_limit,
            });
        }
        hits.push_back(now);
        Ok(())
    }
}

impl Default for ActionPolicy {
    fn default() -> Self {
        Self::new(Vec::new(), crate::DEFAULT_ACTION_RATE_LIMIT)
    }
}

/// Lock a mutex, keeping the data after a poisoning panic.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn policy(allowlist: &[&str], rate_limit: u32) -> ActionPolicy {
        ActionPolicy::new(
            allowlist.iter().map(|app| (*app).to_owned()).collect(),
            rate_limit,
        )
    }

    #[test]
    fn an_empty_allowlist_denies_every_app() {
        let policy = policy(&[], 10);
        assert!(!policy.allows_app("notepad.exe"));
        let denied = policy.check_app("notepad.exe").unwrap_err();
        assert!(matches!(
            denied,
            ComputerError::PolicyDenied {
                rule: RULE_APP_ALLOWLIST,
                ..
            }
        ));
    }

    #[test]
    fn the_allowlist_matches_exe_names_and_full_paths_case_insensitively() {
        let policy = policy(&["notepad.exe"], 10);
        assert!(policy.allows_app("notepad.exe"));
        assert!(policy.allows_app("Notepad.EXE"));
        assert!(policy.allows_app(r"C:\Windows\System32\notepad.exe"));
        assert!(!policy.allows_app("explorer.exe"));
    }

    #[test]
    fn the_rate_limit_refuses_actions_past_the_limit_and_frees_after_the_window() {
        let policy = policy(&[], 2);
        let base = Instant::now();
        assert!(policy.check_rate(base).is_ok());
        assert!(policy.check_rate(base).is_ok());
        let denied = policy.check_rate(base).unwrap_err();
        assert!(matches!(denied, ComputerError::RateLimited { limit: 2 }));
        assert!(policy.check_rate(base + RATE_WINDOW).is_ok());
    }

    #[test]
    fn a_secure_element_is_refused_for_typing_and_set_value() {
        let policy = policy(&["notepad.exe"], 10);
        let secure = BTreeSet::from([7u64]);
        let target = Target::new("notepad.exe");
        let set_value = ComputerAction::new(
            target.clone(),
            ActionVerb::SetValue {
                element: 7,
                value: "secret".into(),
            },
        );
        assert!(matches!(
            policy.check_action(&set_value, &secure, Instant::now()),
            Err(ComputerError::PasswordField { element: 7 })
        ));
        let typing = ComputerAction::new(
            target,
            ActionVerb::Type {
                text: "secret".into(),
                element: Some(7),
            },
        );
        assert!(matches!(
            policy.check_action(&typing, &secure, Instant::now()),
            Err(ComputerError::PasswordField { element: 7 })
        ));
    }

    #[test]
    fn an_unknown_verb_is_not_deserializable() {
        assert!(
            serde_json::from_value::<ActionVerb>(json!({"action": "launch_missiles"})).is_err()
        );
    }

    #[test]
    fn the_typed_action_round_trips_through_serde() {
        let action = ComputerAction::new(
            Target::new("notepad.exe").with_window("0"),
            ActionVerb::Click {
                element: Some(3),
                x: None,
                y: None,
                button: MouseButton::Left,
                count: 1,
            },
        );
        let encoded = serde_json::to_value(&action).unwrap();
        assert_eq!(encoded["app"], "notepad.exe");
        assert_eq!(encoded["window"], "0");
        assert_eq!(encoded["action"], "click");
        assert_eq!(encoded["element"], 3);
        let decoded: ComputerAction = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, action);
    }

    #[test]
    fn malformed_verbs_are_rejected_with_typed_arguments() {
        let click = ActionVerb::Click {
            element: None,
            x: Some(1),
            y: None,
            button: MouseButton::Left,
            count: 1,
        };
        assert!(matches!(
            click.validate(),
            Err(ComputerError::InvalidArguments { .. })
        ));
        let scroll = ActionVerb::Scroll {
            element: None,
            dx: None,
            dy: None,
            direction: None,
            amount: None,
        };
        assert!(scroll.validate().is_err());
        let drag = ActionVerb::Drag {
            path: vec![Point { x: 1, y: 1 }],
            button: MouseButton::Left,
        };
        assert!(drag.validate().is_err());
    }
}
