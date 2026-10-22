//! The System One computer control.
//!
//! Desktop control is the one place where a model mistake changes the operator's real
//! workspace, so everything about this module is built to make one class of mistake
//! structurally impossible: the model never says the coordinates, the selector, the key
//! or the typed text. The model names a *semantic element index* — "click the element
//! the last observation numbered 7" — and the index is resolved against a *fresh*
//! observation at dispatch time, by the rule that runs on this machine. What the model
//! said cannot be stale, because what the model said was never an address.
//!
//! Three guards sit in front of every dispatch:
//!
//! * **The opt-in gate.** Control is disabled by default. Nothing here runs unless the
//!   operator turned it on.
//! * **The re-observation.** The element is resolved from the *current* snapshot, not
//!   the one the model saw. An element that is gone from the fresh snapshot is refused:
//!   the model's snapshot is a memory, and a memory has no right to a click.
//! * **The sentinel.** A snapshot carries a sentinel that changes every time; a
//!   dispatch carrying a sentinel from an older snapshot is refused, no matter what the
//!   fresh snapshot looks like — that is how a replay of an old capture is stopped.
//!
//! Refusals are reported as refusals. A click that did not happen is not reported as a
//! click that happened.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One element the observation numbered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedElement {
    /// The index the observation gave it, from zero.
    pub index: usize,
    /// What the element is, in the operator's words.
    pub role: String,
    /// The element's text, as the operator sees it.
    pub label: String,
    /// Whether the element accepts input right now.
    pub actionable: bool,
}

/// A snapshot of the screen the way dispatch resolves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    /// The snapshot's sentinel. It changes on every capture, and it is the
    /// short hand for "this exact capture".
    pub sentinel: String,
    /// When the snapshot was taken, in milliseconds since the epoch.
    pub at: i64,
    /// The elements, by index.
    pub elements: BTreeMap<usize, ObservedElement>,
    /// The window the snapshot is of.
    pub window: String,
}

impl Observation {
    /// Build an observation from an element list.
    pub fn capture(sentinel: &str, at: i64, window: &str, elements: Vec<ObservedElement>) -> Self {
        let mut indexed = BTreeMap::new();
        for (index, element) in elements.into_iter().enumerate() {
            indexed.insert(index, ObservedElement { index, ..element });
        }
        Self {
            sentinel: sentinel.to_string(),
            at,
            elements: indexed,
            window: window.to_string(),
        }
    }
}

/// What the model asked for. There is no coordinate, no selector, no key and no typed
/// text in this type, by construction: a field that cannot be written is a field
/// nobody can leak.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementAction {
    /// Point without pressing.
    Hover {
        /// The element to point at.
        index: usize,
    },
    /// Press the element's own activation.
    Click {
        /// The element to press.
        index: usize,
    },
    /// Press the element's secondary activation.
    RightClick {
        /// The element to press.
        index: usize,
    },
    /// Give the element focus.
    Focus {
        /// The element to focus.
        index: usize,
    },
    /// Paste what the operator's local copy buffer holds into the element. The model
    /// never writes the text; the text comes from the operator's clipboard.
    PasteClipboard {
        /// The element to paste into.
        index: usize,
    },
    /// Scroll the element, by wheel notches.
    Scroll {
        /// The element to scroll.
        index: usize,
        /// How many notches, positive down.
        notches: i32,
    },
}

impl ElementAction {
    /// The element the action names.
    pub fn index(&self) -> usize {
        match self {
            ElementAction::Hover { index }
            | ElementAction::Click { index }
            | ElementAction::RightClick { index }
            | ElementAction::Focus { index }
            | ElementAction::PasteClipboard { index }
            | ElementAction::Scroll { index, .. } => *index,
        }
    }

    /// The action's name, for the report.
    pub fn as_str(&self) -> &'static str {
        match self {
            ElementAction::Hover { .. } => "hover",
            ElementAction::Click { .. } => "click",
            ElementAction::RightClick { .. } => "right_click",
            ElementAction::Focus { .. } => "focus",
            ElementAction::PasteClipboard { .. } => "paste_clipboard",
            ElementAction::Scroll { .. } => "scroll",
        }
    }
}

/// Why a dispatch was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DispatchRefusal {
    /// Control is not turned on.
    NotEnabled,
    /// The dispatch's sentinel is not the fresh snapshot's.
    StaleSentinel {
        /// The sentinel the dispatch carried.
        carried: String,
    },
    /// The element is not in the fresh snapshot.
    ElementGone {
        /// The index that is gone.
        index: usize,
    },
    /// The element is there but it does not accept input.
    NotActionable {
        /// The index that is there but not actionable.
        index: usize,
    },
    /// The model asked for something the index set refuses by type.
    Disallowed {
        /// What was refused.
        reason: String,
    },
}

impl DispatchRefusal {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            DispatchRefusal::NotEnabled => "not_enabled",
            DispatchRefusal::StaleSentinel { .. } => "stale_sentinel",
            DispatchRefusal::ElementGone { .. } => "element_gone",
            DispatchRefusal::NotActionable { .. } => "not_actionable",
            DispatchRefusal::Disallowed { .. } => "disallowed",
        }
    }
}

/// What a dispatch resolved to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DispatchDecision {
    /// The action may run, and here is the element it is bound to.
    Allowed {
        /// The action.
        action: String,
        /// The element it is bound to, from the fresh snapshot.
        element: ObservedElement,
    },
    /// The action may not run, and why.
    Refused(DispatchRefusal),
}

/// Whether the platform is allowed to act at all, under the operator's opt-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPolicy {
    /// Whether the operator has turned desktop control on.
    pub enabled: bool,
    /// Whether the operator allows clipboard paste through the model.
    pub allow_paste: bool,
    /// The window names control may act in. Empty means every window.
    pub allowed_windows: Vec<String>,
}

impl Default for ControlPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_paste: false,
            allowed_windows: Vec::new(),
        }
    }
}

/// Resolve a dispatch against the fresh observation.
///
/// The dispatch is resolved here and nowhere else, so there is exactly one code path
/// that turns "what the model asked" into "what runs on the desktop".
pub fn resolve_dispatch(
    policy: &ControlPolicy,
    fresh: &Observation,
    carried_sentinel: &str,
    action: &ElementAction,
) -> DispatchDecision {
    if !policy.enabled {
        return DispatchDecision::Refused(DispatchRefusal::NotEnabled);
    }
    if carried_sentinel.trim() != fresh.sentinel {
        return DispatchDecision::Refused(DispatchRefusal::StaleSentinel {
            carried: carried_sentinel.to_string(),
        });
    }
    if !policy.allowed_windows.is_empty()
        && !policy
            .allowed_windows
            .iter()
            .any(|name| name.trim().eq_ignore_ascii_case(fresh.window.trim()))
    {
        return DispatchDecision::Refused(DispatchRefusal::Disallowed {
            reason: format!("the window `{}` is not on the allowlist", fresh.window),
        });
    }
    let Some(element) = fresh.elements.get(&action.index()) else {
        return DispatchDecision::Refused(DispatchRefusal::ElementGone {
            index: action.index(),
        });
    };
    if !element.actionable {
        return DispatchDecision::Refused(DispatchRefusal::NotActionable {
            index: action.index(),
        });
    }
    if matches!(action, ElementAction::PasteClipboard { .. }) && !policy.allow_paste {
        return DispatchDecision::Refused(DispatchRefusal::Disallowed {
            reason: "paste through the model is not enabled".to_string(),
        });
    }
    DispatchDecision::Allowed {
        action: action.as_str().to_string(),
        element: element.clone(),
    }
}

/// The route an action takes, once the dispatch resolved to `Allowed`.
///
/// The step is written in the operator's words and carries no address: what is
/// dispatched is "click the element named X", not "click 419, 570". Anything that
/// needs an address resolves it after this point, from the fresh snapshot only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchStep {
    /// What runs.
    pub action: String,
    /// The element's own label.
    pub element_label: String,
    /// The window it runs in.
    pub window: String,
    /// When the fresh snapshot was taken.
    pub observed_at: i64,
}

/// Turn an allowed dispatch into its step.
pub fn to_step(fresh: &Observation, decision: &DispatchDecision) -> Option<DispatchStep> {
    let DispatchDecision::Allowed { element, .. } = decision else {
        return None;
    };
    Some(DispatchStep {
        action: element.role.clone(),
        element_label: element.label.clone(),
        window: fresh.window.clone(),
        observed_at: fresh.at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_is_disabled_by_default() {
        assert!(!ControlPolicy::default().enabled);
    }

    fn observation(sentinel: &str, actionable: bool) -> Observation {
        Observation::capture(
            sentinel,
            100,
            "Editor",
            vec![
                ObservedElement {
                    index: 0,
                    role: "button".into(),
                    label: "Save".into(),
                    actionable,
                },
                ObservedElement {
                    index: 1,
                    role: "text".into(),
                    label: "Article body".into(),
                    actionable,
                },
            ],
        )
    }

    #[test]
    fn nothing_runs_while_the_gate_is_off() {
        let fresh = observation("s1", true);
        let carried = "s1".to_string();
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_dispatch(
                &ControlPolicy::default(),
                &fresh,
                &carried,
                &action
            ),
            DispatchDecision::Refused(DispatchRefusal::NotEnabled)
        );
    }

    #[test]
    fn a_carried_sentinel_from_another_capture_is_refused() {
        let policy = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        let fresh = observation("s2", true);
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_dispatch(&policy, &fresh, "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::StaleSentinel {
                carried: "s1".into()
            })
        );
    }

    #[test]
    fn an_element_that_is_gone_from_the_fresh_snapshot_is_refused() {
        let policy = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        // The fresh snapshot holds one element; the model's old snapshot held two.
        let fresh = Observation::capture(
            "s2",
            200,
            "Editor",
            vec![ObservedElement {
                index: 0,
                role: "button".into(),
                label: "Save".into(),
                actionable: true,
            }],
        );
        let action = ElementAction::Click { index: 1 };
        assert_eq!(
            resolve_dispatch(&policy, &fresh, "s2", &action),
            DispatchDecision::Refused(DispatchRefusal::ElementGone { index: 1 })
        );
    }

    #[test]
    fn an_element_that_is_not_actionable_is_refused() {
        let policy = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        let fresh = observation("s1", false);
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_dispatch(&policy, &fresh, "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::NotActionable { index: 0 })
        );
    }

    #[test]
    fn a_window_off_the_allowlist_is_refused() {
        let policy = ControlPolicy {
            enabled: true,
            allowed_windows: vec!["Terminal".into()],
            ..ControlPolicy::default()
        };
        let fresh = observation("s1", true);
        let action = ElementAction::Click { index: 0 };
        assert!(matches!(
            resolve_dispatch(&policy, &fresh, "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::Disallowed { .. })
        ));
    }

    #[test]
    fn paste_is_opt_in_and_the_clipboard_is_the_operators() {
        let policy = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        let fresh = observation("s1", true);
        let action = ElementAction::PasteClipboard { index: 1 };
        assert!(matches!(
            resolve_dispatch(&policy, &fresh, "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::Disallowed { .. })
        ));
        let policy = ControlPolicy {
            enabled: true,
            allow_paste: true,
            ..ControlPolicy::default()
        };
        assert!(matches!(
            resolve_dispatch(&policy, &fresh, "s1", &action),
            DispatchDecision::Allowed { .. }
        ));
    }

    #[test]
    fn an_allowed_dispatch_carries_no_address() {
        let policy = ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        };
        let fresh = observation("s1", true);
        let action = ElementAction::Click { index: 0 };
        let decision = resolve_dispatch(&policy, &fresh, "s1", &action);
        let step = to_step(&fresh, &decision).unwrap();
        assert_eq!(step.action, "button");
        assert_eq!(step.element_label, "Save");
        assert_eq!(step.window, "Editor");
        // There is nothing in the step the model could have invented.
        assert_ne!(step.observed_at, 0);
    }
}
