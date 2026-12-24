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
    #[must_use]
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
    #[must_use]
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

    #[must_use]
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
    #[must_use]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlPolicy {
    pub enabled: bool,
    pub allow_paste: bool,
    pub allowed_windows: Vec<String>,
}

#[must_use]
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

#[must_use]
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

/// One observation that was issued to a caller, with the opaque platform
/// identity of each element, parallel to the observation's element indices.
///
/// Identities are process-local handles and are never serialized or logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedSnapshot {
    /// The observation exactly as issued to the caller.
    pub observation: Observation,
    /// Opaque platform identity per element index.
    pub identities: Vec<isize>,
}

/// Re-resolve a carried action against a fresh capture of the same UI.
///
/// The carried token is validated against the snapshot it was issued for,
/// never against the fresh capture (whose sentinel is always new). The target
/// is then re-identified in the fresh UI by platform identity, role and label:
/// a substituted element that reuses an index is refused, while an unchanged
/// target is allowed even if its index moved. The allowed element carries its
/// fresh index, which the caller uses to address the fresh handles.
#[must_use]
pub fn resolve_issued(
    policy: &ControlPolicy,
    issued: &IssuedSnapshot,
    fresh: &Observation,
    fresh_identities: &[isize],
    carried_sentinel: &str,
    action: &ElementAction,
) -> DispatchDecision {
    if !policy.enabled {
        return DispatchDecision::Refused(DispatchRefusal::NotEnabled);
    }
    if carried_sentinel.trim() != issued.observation.sentinel {
        return DispatchDecision::Refused(DispatchRefusal::StaleSentinel {
            carried: carried_sentinel.to_string(),
        });
    }
    let Some(issued_element) = issued.observation.elements.get(&action.index()) else {
        return DispatchDecision::Refused(DispatchRefusal::ElementGone {
            index: action.index(),
        });
    };
    let Some(issued_identity) = issued.identities.get(action.index()) else {
        return DispatchDecision::Refused(DispatchRefusal::ElementGone {
            index: action.index(),
        });
    };
    let Some(element) = fresh
        .elements
        .values()
        .find(|element| {
            fresh_identities.get(element.index) == Some(issued_identity)
                && element.role == issued_element.role
                && element.label == issued_element.label
        })
        .cloned()
    else {
        return DispatchDecision::Refused(DispatchRefusal::ElementGone {
            index: action.index(),
        });
    };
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
    if !element.actionable {
        return DispatchDecision::Refused(DispatchRefusal::NotActionable {
            index: element.index,
        });
    }
    if matches!(action, ElementAction::PasteClipboard { .. }) && !policy.allow_paste {
        return DispatchDecision::Refused(DispatchRefusal::Disallowed {
            reason: "paste through the model is not enabled".to_string(),
        });
    }
    DispatchDecision::Allowed {
        action: action.as_str().to_string(),
        element,
    }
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

    fn enabled_policy() -> ControlPolicy {
        ControlPolicy {
            enabled: true,
            ..ControlPolicy::default()
        }
    }

    fn issued_snapshot(sentinel: &str) -> IssuedSnapshot {
        IssuedSnapshot {
            observation: observation(sentinel, true),
            identities: vec![10, 11],
        }
    }

    #[test]
    fn an_unchanged_target_is_allowed_across_captures_with_new_sentinels() {
        let issued = issued_snapshot("s1");
        let fresh = observation("s2", true);
        let action = ElementAction::Click { index: 0 };
        let decision = resolve_issued(&enabled_policy(), &issued, &fresh, &[10, 11], "s1", &action);
        assert!(matches!(
            decision,
            DispatchDecision::Allowed { ref element, .. } if element.index == 0
        ));
    }

    #[test]
    fn the_carried_token_must_match_the_issued_snapshot_not_the_fresh_one() {
        let issued = issued_snapshot("s1");
        let fresh = observation("s2", true);
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_issued(&enabled_policy(), &issued, &fresh, &[10, 11], "s2", &action),
            DispatchDecision::Refused(DispatchRefusal::StaleSentinel {
                carried: "s2".into()
            })
        );
    }

    #[test]
    fn a_substituted_element_at_a_reused_index_is_refused() {
        let issued = issued_snapshot("s1");
        let fresh = observation("s2", true);
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_issued(&enabled_policy(), &issued, &fresh, &[99, 11], "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::ElementGone { index: 0 })
        );
    }

    #[test]
    fn a_reused_index_with_a_different_label_is_refused() {
        let issued = issued_snapshot("s1");
        let fresh = Observation::capture(
            "s2",
            200,
            "Editor",
            vec![ObservedElement {
                index: 0,
                role: "button".into(),
                label: "Delete".into(),
                actionable: true,
            }],
        );
        let action = ElementAction::Click { index: 0 };
        assert_eq!(
            resolve_issued(&enabled_policy(), &issued, &fresh, &[10], "s1", &action),
            DispatchDecision::Refused(DispatchRefusal::ElementGone { index: 0 })
        );
    }

    #[test]
    fn a_target_that_moved_to_another_index_is_allowed_at_its_fresh_index() {
        let issued = issued_snapshot("s1");
        let fresh = Observation::capture(
            "s2",
            200,
            "Editor",
            vec![
                ObservedElement {
                    index: 0,
                    role: "text".into(),
                    label: "Article body".into(),
                    actionable: true,
                },
                ObservedElement {
                    index: 1,
                    role: "button".into(),
                    label: "Save".into(),
                    actionable: true,
                },
            ],
        );
        let action = ElementAction::Click { index: 0 };
        let decision = resolve_issued(&enabled_policy(), &issued, &fresh, &[11, 10], "s1", &action);
        assert!(matches!(
            decision,
            DispatchDecision::Allowed { ref element, .. } if element.index == 1
        ));
    }
}
