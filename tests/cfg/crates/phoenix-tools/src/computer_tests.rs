// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\computer.rs
// original inline module name: tests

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
