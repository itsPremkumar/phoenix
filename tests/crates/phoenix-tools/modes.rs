//! The session mode fold, as the registry applies it.
//!
//! The mode is the baseline a call is judged against. These tests pin the two
//! invariants the whole feature rests on: a refusal is terminal in every mode, and a
//! mode may only widen what the policy asked about.

use phoenix_core::{RiskLevel, ToolDecision};
use phoenix_tools::{ToolPolicyConfig, ToolRegistry};
use serde_json::json;

/// A registry with the workspace tools.
fn registry() -> ToolRegistry {
    let config = ToolPolicyConfig {
        roots: vec![std::env::temp_dir()],
        ..Default::default()
    };
    ToolRegistry::with_policy(&config).expect("a registry")
}

#[test]
fn a_denial_is_terminal_in_every_mode() {
    for mode in phoenix_trust::SessionMode::all() {
        let decision = phoenix_trust::fold_mode(
            *mode,
            ToolDecision::Deny {
                reason: "forbidden".into(),
            },
            phoenix_trust::CapabilityClass::Edit,
            RiskLevel::Mutating,
            Some(RiskLevel::Privileged),
        );
        assert_eq!(
            decision,
            ToolDecision::Deny {
                reason: "forbidden".into()
            },
            "{mode:?} widened a denial"
        );
    }
}

#[test]
fn accept_edits_approves_an_edit_and_leaves_a_command_alone() {
    let edit = phoenix_trust::fold_mode(
        phoenix_trust::SessionMode::AcceptEdits,
        ToolDecision::Ask {
            reason: "needs a decision".into(),
        },
        phoenix_trust::CapabilityClass::Edit,
        RiskLevel::Mutating,
        None,
    );
    assert_eq!(edit, ToolDecision::Allow);

    let command = phoenix_trust::fold_mode(
        phoenix_trust::SessionMode::AcceptEdits,
        ToolDecision::Ask {
            reason: "needs a decision".into(),
        },
        phoenix_trust::CapabilityClass::Execute,
        RiskLevel::Destructive,
        None,
    );
    assert!(matches!(command, ToolDecision::Ask { .. }));
}

#[test]
fn plan_mode_refuses_a_write_and_permits_a_read() {
    let write = phoenix_trust::fold_mode(
        phoenix_trust::SessionMode::Plan,
        ToolDecision::Allow,
        phoenix_trust::CapabilityClass::Edit,
        RiskLevel::Mutating,
        None,
    );
    assert!(matches!(write, ToolDecision::Deny { .. }));

    let read = phoenix_trust::fold_mode(
        phoenix_trust::SessionMode::Plan,
        ToolDecision::Allow,
        phoenix_trust::CapabilityClass::Read,
        RiskLevel::ReadOnly,
        None,
    );
    assert_eq!(read, ToolDecision::Allow);
}

#[test]
fn dont_ask_refuses_rather_than_asking() {
    let decision = phoenix_trust::fold_mode(
        phoenix_trust::SessionMode::DontAsk,
        ToolDecision::Ask {
            reason: "needs a decision".into(),
        },
        phoenix_trust::CapabilityClass::Execute,
        RiskLevel::Destructive,
        None,
    );
    assert!(matches!(decision, ToolDecision::Deny { .. }));
}

#[test]
fn the_registry_answers_the_same_way_under_the_mode() {
    let registry = registry();

    // The pre-flight answer and the dispatch answer must agree, or a run parks for a
    // decision the registry would not have asked for.
    let ask = registry.decision_in_mode("fs_write", phoenix_tools::SessionMode::Default);
    let plan = registry.decision_in_mode("fs_write", phoenix_tools::SessionMode::Plan);
    assert!(matches!(plan, ToolDecision::Deny { .. }));
    assert!(!matches!(ask, ToolDecision::Deny { .. }));
}
