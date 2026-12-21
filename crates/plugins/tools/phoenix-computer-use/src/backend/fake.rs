//! A deterministic in-memory desktop for tests.

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::backend::{ActionResult, CapabilityState, DesktopBackend, DoctorReport, Observation};
use crate::error::ComputerError;
use crate::policy::{ActionPolicy, ComputerAction, Target};
use crate::protocol::DisplayInfo;
use crate::session::{bound_screenshot, bound_tree, Limits};

/// The scripted desktop one [`FakeBackend`] serves.
#[derive(Debug, Clone)]
pub struct FakeDesktop {
    pub app: String,
    pub window: Option<String>,
    pub frontmost_app: String,
    pub frontmost_window: Option<String>,
    pub platform: String,
    pub tree: String,
    pub screenshot_base64: Option<String>,
    pub screenshot_width: Option<u32>,
    pub screenshot_height: Option<u32>,
    pub capture_source: Option<String>,
    pub secure_elements: BTreeSet<u64>,
    pub displays: Vec<DisplayInfo>,
    /// How long one action would take; compared to the per-action deadline.
    pub action_delay: Duration,
    pub doctor_state: CapabilityState,
}

impl Default for FakeDesktop {
    fn default() -> Self {
        Self {
            app: "notepad.exe".into(),
            window: None,
            frontmost_app: "notepad.exe".into(),
            frontmost_window: Some("Untitled - Notepad".into()),
            platform: "windows".into(),
            tree: "[0] Window \"Untitled - Notepad\" @0,0 800x600 value=\"\"\n".into(),
            screenshot_base64: None,
            screenshot_width: None,
            screenshot_height: None,
            capture_source: None,
            secure_elements: BTreeSet::new(),
            displays: Vec::new(),
            action_delay: Duration::ZERO,
            doctor_state: CapabilityState::Available,
        }
    }
}

#[derive(Debug)]
struct FakeState {
    closed: bool,
    now: Instant,
    recorded: Vec<String>,
}

/// An in-memory [`DesktopBackend`] with a logical clock and recorded actions.
#[derive(Debug)]
pub struct FakeBackend {
    desktop: FakeDesktop,
    policy: ActionPolicy,
    limits: Limits,
    state: Mutex<FakeState>,
}

impl FakeBackend {
    #[must_use]
    pub fn new(policy: ActionPolicy, limits: Limits) -> Self {
        Self::with_desktop(policy, limits, FakeDesktop::default())
    }

    #[must_use]
    pub fn with_desktop(policy: ActionPolicy, limits: Limits, desktop: FakeDesktop) -> Self {
        Self {
            desktop,
            policy,
            limits,
            state: Mutex::new(FakeState {
                closed: false,
                now: Instant::now(),
                recorded: Vec::new(),
            }),
        }
    }

    pub fn close(&self) {
        self.lock().closed = true;
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    #[must_use]
    pub fn recorded_actions(&self) -> Vec<String> {
        self.lock().recorded.clone()
    }

    /// Advance the logical clock, for rate-window tests.
    pub fn advance_clock(&self, by: Duration) {
        let mut state = self.lock();
        state.now += by;
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DesktopBackend for FakeBackend {
    fn doctor(&self) -> Result<DoctorReport, ComputerError> {
        Ok(DoctorReport {
            state: self.desktop.doctor_state.clone(),
            permissions_ok: self.desktop.doctor_state == CapabilityState::Available,
            accessibility: Some(true),
            missing: Vec::new(),
            fixes: Vec::new(),
            text: Some("permissions_ok: yes".into()),
            identity: None,
            note: Some("fake desktop".into()),
        })
    }

    fn observe(&self, target: &Target) -> Result<Observation, ComputerError> {
        let state = self.lock();
        if state.closed {
            return Err(ComputerError::SessionClosed);
        }
        self.policy.check_observe(target)?;
        let tree = bound_tree(
            &self.desktop.tree,
            self.limits.max_tree_nodes,
            self.limits.max_tree_depth,
        );
        let (screenshot, screenshot_note) = if target.include_screenshot {
            bound_screenshot(
                self.desktop.screenshot_base64.as_deref(),
                self.desktop.screenshot_width,
                self.desktop.screenshot_height,
                self.desktop.capture_source.as_deref(),
                self.limits.max_screenshot_bytes,
            )
        } else {
            (None, None)
        };
        Ok(Observation {
            app: target.app.clone(),
            window: target.window.clone(),
            frontmost_app: Some(self.desktop.frontmost_app.clone()),
            frontmost_window: self.desktop.frontmost_window.clone(),
            platform: Some(self.desktop.platform.clone()),
            source: Some("fake".into()),
            tree,
            screenshot,
            screenshot_note,
            secure_elements: self.desktop.secure_elements.clone(),
            displays: self.desktop.displays.clone(),
            pid: None,
            window_id: None,
            note: None,
        })
    }

    fn act(&self, action: &ComputerAction) -> Result<ActionResult, ComputerError> {
        let mut state = self.lock();
        if state.closed {
            return Err(ComputerError::SessionClosed);
        }
        self.policy
            .check_action(action, &self.desktop.secure_elements, state.now)?;
        if self.desktop.action_delay > self.limits.per_action_deadline {
            state.closed = true;
            return Err(ComputerError::Timeout {
                deadline_ms: self.limits.deadline_ms(),
            });
        }
        state.now += Duration::from_millis(1);
        state.recorded.push(action.verb.name().to_owned());
        Ok(ActionResult {
            action: action.verb.name().to_owned(),
            app: action.target.app.clone(),
            ok: true,
            waited_ms: None,
            tree: None,
            note: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::DesktopBackend;
    use crate::policy::{ActionVerb, MouseButton};
    use crate::session::Limits;

    fn policy(allowlist: &[&str], rate_limit: u32) -> ActionPolicy {
        ActionPolicy::new(
            allowlist.iter().map(|app| (*app).to_owned()).collect(),
            rate_limit,
        )
    }

    fn backend() -> FakeBackend {
        FakeBackend::new(policy(&["notepad.exe"], 10), Limits::default())
    }

    fn long_tree(nodes: usize) -> String {
        use std::fmt::Write as _;
        let mut tree = String::new();
        for index in 0..nodes {
            writeln!(tree, "[{index}] Pane value=\"\"").unwrap();
        }
        tree
    }

    #[test]
    fn observe_returns_a_bounded_tree_and_screenshot() {
        let desktop = FakeDesktop {
            tree: long_tree(50),
            screenshot_base64: Some("A".repeat(4000)),
            ..FakeDesktop::default()
        };
        let limits = Limits {
            max_tree_nodes: 5,
            max_screenshot_bytes: 1024,
            ..Limits::default()
        };
        let backend = FakeBackend::with_desktop(policy(&["notepad.exe"], 10), limits, desktop);
        let observation = backend
            .observe(&Target::new("notepad.exe").with_screenshot(true))
            .unwrap();
        assert!(observation.tree.truncated);
        assert_eq!(observation.tree.nodes, 5);
        assert!(observation.tree.text.contains("tree truncated"));
        assert!(observation.screenshot.is_none());
        assert!(observation
            .screenshot_note
            .unwrap()
            .contains("max_screenshot_bytes"));
    }

    #[test]
    fn an_action_over_the_deadline_times_out_and_closes_the_session() {
        let desktop = FakeDesktop {
            action_delay: Duration::from_millis(50),
            ..FakeDesktop::default()
        };
        let limits = Limits {
            per_action_deadline: Duration::from_millis(5),
            ..Limits::default()
        };
        let backend = FakeBackend::with_desktop(policy(&["notepad.exe"], 10), limits, desktop);
        let action = ComputerAction::new(
            Target::new("notepad.exe"),
            ActionVerb::Key {
                keys: "ctrl+s".into(),
            },
        );
        assert!(matches!(
            backend.act(&action),
            Err(ComputerError::Timeout { .. })
        ));
        assert!(backend.is_closed(), "a timed-out session is closed");
        assert!(matches!(
            backend.observe(&Target::new("notepad.exe")),
            Err(ComputerError::SessionClosed)
        ));
    }

    #[test]
    fn a_closed_backend_refuses_every_request() {
        let backend = backend();
        backend.close();
        assert!(matches!(
            backend.observe(&Target::new("notepad.exe")),
            Err(ComputerError::SessionClosed)
        ));
        let action =
            ComputerAction::new(Target::new("notepad.exe"), ActionVerb::Focus { element: 1 });
        assert!(matches!(
            backend.act(&action),
            Err(ComputerError::SessionClosed)
        ));
    }

    #[test]
    fn a_non_allowlisted_app_is_denied_before_any_action() {
        let backend = backend();
        assert!(matches!(
            backend.observe(&Target::new("explorer.exe")),
            Err(ComputerError::PolicyDenied {
                rule: crate::policy::RULE_APP_ALLOWLIST,
                ..
            })
        ));
        let action = ComputerAction::new(
            Target::new("explorer.exe"),
            ActionVerb::Key {
                keys: "ctrl+w".into(),
            },
        );
        assert!(matches!(
            backend.act(&action),
            Err(ComputerError::PolicyDenied { .. })
        ));
        assert_eq!(backend.recorded_actions(), Vec::<String>::new());
    }

    #[test]
    fn a_password_field_is_refused() {
        let desktop = FakeDesktop {
            secure_elements: BTreeSet::from([7u64]),
            ..FakeDesktop::default()
        };
        let backend =
            FakeBackend::with_desktop(policy(&["notepad.exe"], 10), Limits::default(), desktop);
        let action = ComputerAction::new(
            Target::new("notepad.exe"),
            ActionVerb::SetValue {
                element: 7,
                value: "hunter2".into(),
            },
        );
        assert!(matches!(
            backend.act(&action),
            Err(ComputerError::PasswordField { element: 7 })
        ));
        assert_eq!(backend.recorded_actions(), Vec::<String>::new());
    }

    #[test]
    fn the_eleventh_action_in_a_second_is_rate_limited() {
        let backend = FakeBackend::new(policy(&["notepad.exe"], 10), Limits::default());
        let action =
            ComputerAction::new(Target::new("notepad.exe"), ActionVerb::Focus { element: 1 });
        for _ in 0..10 {
            backend.act(&action).unwrap();
        }
        assert!(matches!(
            backend.act(&action),
            Err(ComputerError::RateLimited { limit: 10 })
        ));
        backend.advance_clock(Duration::from_secs(1));
        assert!(
            backend.act(&action).is_ok(),
            "the window frees after a second"
        );
    }

    #[test]
    fn a_click_needs_one_unambiguous_target() {
        let backend = backend();
        let ambiguous = ComputerAction::new(
            Target::new("notepad.exe"),
            ActionVerb::Click {
                element: Some(1),
                x: Some(10),
                y: Some(10),
                button: MouseButton::Left,
                count: 1,
            },
        );
        assert!(matches!(
            backend.act(&ambiguous),
            Err(ComputerError::InvalidArguments { .. })
        ));
    }
}
