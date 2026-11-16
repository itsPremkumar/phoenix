use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedElement {
    pub index: usize,
    pub role: String,
    pub label: String,
    pub actionable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub sentinel: String,
    pub at: i64,
    pub elements: BTreeMap<usize, ObservedElement>,
    pub window: String,
}

impl Observation {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElementAction {
    Hover {
        index: usize,
    },
    Click {
        index: usize,
    },
    RightClick {
        index: usize,
    },
    Focus {
        index: usize,
    },
    PasteClipboard {
        index: usize,
    },
    Scroll {
        index: usize,
        notches: i32,
    },
}

impl ElementAction {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DispatchRefusal {
    NotEnabled,
    StaleSentinel {
        carried: String,
    },
    ElementGone {
        index: usize,
    },
    NotActionable {
        index: usize,
    },
    Disallowed {
        reason: String,
    },
}

impl DispatchRefusal {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DispatchDecision {
    Allowed {
        action: String,
        element: ObservedElement,
    },
    Refused(DispatchRefusal),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPolicy {
    pub enabled: bool,
    pub allow_paste: bool,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchStep {
    pub action: String,
    pub element_label: String,
    pub window: String,
    pub observed_at: i64,
}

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
            resolve_dispatch(&ControlPolicy::default(), &fresh, &carried, &action),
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
        assert_ne!(step.observed_at, 0);
    }
}
