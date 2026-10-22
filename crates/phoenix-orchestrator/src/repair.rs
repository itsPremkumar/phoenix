//! The test-driven self-healing loop.
//!
//! The loop runs the tests, reads the failure, proposes a fix and runs the tests again.
//! It is bounded: a loop that can try forever is a loop that burns a budget without
//! saying so. When the bound is reached, or when the failure is one no automatic fix
//! is known for, the work is handed to a human instead of being dropped.
//!
//! The loop never proposes a fix that routes around a containment boundary. A sandbox
//! refusal, a missing credential and an unknown cause are handed over, not retried with
//! a cleverer command.

use phoenix_core::failure::NodeFailureClass;

/// What one run of the tests saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestOutcome {
    /// Whether the tests passed.
    pub passed: bool,
    /// What the run printed.
    pub output: String,
}

impl TestOutcome {
    /// A passing run.
    pub fn passed(output: impl Into<String>) -> Self {
        Self {
            passed: true,
            output: output.into(),
        }
    }

    /// A failing run.
    pub fn failed(output: impl Into<String>) -> Self {
        Self {
            passed: false,
            output: output.into(),
        }
    }
}

/// The fix the loop proposes for a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateFix {
    /// The class of the failure the fix is for.
    pub failure_class: NodeFailureClass,
    /// What the fix does, in the operator's terms.
    pub description: String,
    /// The command that applies it.
    pub command: String,
}

/// One attempt the loop made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iteration {
    /// The attempt number, starting at one.
    pub index: u32,
    /// `passed`, `failed` or `error`.
    pub outcome: String,
    /// The class the failure was given, when the attempt failed.
    pub failure_class: Option<String>,
    /// What the attempt saw.
    pub detail: String,
    /// The fix that was applied, when one was.
    pub applied: Option<String>,
}

/// The loop's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairConfig {
    /// The command that runs the tests.
    pub test_command: String,
    /// How many attempts at most.
    pub max_iterations: u32,
}

impl Default for RepairConfig {
    fn default() -> Self {
        Self {
            test_command: "cargo test".to_string(),
            max_iterations: 3,
        }
    }
}

/// The result of the loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairResult {
    /// The loop's identifier.
    pub loop_id: String,
    /// Whether the tests passed before the loop stopped.
    pub fixed: bool,
    /// Whether the work was handed to a human.
    pub handed_off: bool,
    /// The attempts, in order.
    pub iterations: Vec<Iteration>,
    /// Why the loop stopped.
    pub reason: String,
}

/// Classify what a test run printed.
///
/// The classification uses the shared taxonomy rather than a vocabulary of its own, so a
/// failure that reaches the operator through the repair queue is the same failure that
/// reaches them through the run's failure class. A cause that matches no rule is
/// `unknown`, which asks for a human rather than guessing.
pub fn classify_output(output: &str) -> NodeFailureClass {
    let lower = output.to_lowercase();
    if lower.contains("permission denied")
        || lower.contains("access is denied")
        || lower.contains("sandbox denied")
        || lower.contains("outside the sandbox")
    {
        NodeFailureClass::SandboxDenied
    } else if lower.contains("unauthorized")
        || lower.contains("forbidden")
        || lower.contains("authentication failed")
        || lower.contains("invalid api key")
    {
        NodeFailureClass::Auth
    } else if lower.contains("timed out") || lower.contains("deadline exceeded") {
        NodeFailureClass::Timeout
    } else if lower.contains("no such file")
        || lower.contains("not found")
        || lower.contains("could not find")
    {
        NodeFailureClass::NotFound
    } else if lower.contains("could not compile")
        || lower.contains("error[e")
        || lower.contains("assertion")
        || lower.contains("test failed")
        || lower.contains("panicked at")
    {
        NodeFailureClass::ToolFailed
    } else {
        NodeFailureClass::Unknown
    }
}

/// The fix the loop proposes for a failure, if it knows one.
///
/// `None` means the failure is for a human. The rule table is deliberately short: a
/// proposal the loop cannot justify is a proposal that guesses, and a guess applied to
/// a codebase is worse than a question.
pub fn propose_fix(class: NodeFailureClass, output: &str) -> Option<CandidateFix> {
    let lower = output.to_lowercase();
    match class {
        // A containment boundary is not something a repair loop gets to argue with.
        NodeFailureClass::SandboxDenied | NodeFailureClass::SecurityBlock => None,
        // A credential is for a person with access to the secret, not for a retry.
        NodeFailureClass::Auth => None,
        // An unknown cause is not a cause.
        NodeFailureClass::Unknown => None,
        NodeFailureClass::ToolFailed => {
            if lower.contains("could not find value") || lower.contains("cannot find value") {
                Some(CandidateFix {
                    failure_class: class,
                    description: "define the value the code refers to".to_string(),
                    command: "define the missing value".to_string(),
                })
            } else if lower.contains("index out of bounds") {
                Some(CandidateFix {
                    failure_class: class,
                    description: "guard the index that ran past the end".to_string(),
                    command: "guard the out-of-range index".to_string(),
                })
            } else if lower.contains("could not compile") || lower.contains("error[e") {
                Some(CandidateFix {
                    failure_class: class,
                    description: "correct the code that does not compile".to_string(),
                    command: "fix the compile error".to_string(),
                })
            } else if lower.contains("assertion") {
                Some(CandidateFix {
                    failure_class: class,
                    description: "correct the expectation that no longer holds".to_string(),
                    command: "correct the failing expectation".to_string(),
                })
            } else {
                None
            }
        }
        NodeFailureClass::NotFound => Some(CandidateFix {
            failure_class: class,
            description: "restore the file the work refers to".to_string(),
            command: "restore the missing file".to_string(),
        }),
        _ => None,
    }
}

/// The first lines of what a run printed, so a handoff says something useful.
pub fn summarize(output: &str, max_lines: usize) -> String {
    let mut summary = String::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if !summary.is_empty() {
            summary.push('\n');
        }
        summary.push_str(line);
        if summary.lines().count() >= max_lines.max(1) {
            break;
        }
    }
    if summary.len() > 4_000 {
        summary.truncate(4_000);
    }
    summary
}

/// Run the loop.
///
/// `run_test` runs the tests and reports what it saw; `apply_fix` applies a proposed
/// fix and reports whether it did. The loop decides nothing else: it reads the
/// classification, asks for a fix, and stops when the tests pass, when the bound is
/// reached, or when the failure is one no automatic fix is known for.
pub fn run_loop(
    loop_id: &str,
    config: &RepairConfig,
    run_test: &mut dyn FnMut(&str) -> TestOutcome,
    apply_fix: &mut dyn FnMut(&CandidateFix) -> bool,
) -> RepairResult {
    let mut iterations: Vec<Iteration> = Vec::new();
    let max = config.max_iterations.max(1);
    for index in 1..=max {
        let outcome = run_test(&config.test_command);
        if outcome.passed {
            iterations.push(Iteration {
                index,
                outcome: "passed".to_string(),
                failure_class: None,
                detail: summarize(&outcome.output, 4),
                applied: None,
            });
            return RepairResult {
                loop_id: loop_id.to_string(),
                fixed: true,
                handed_off: false,
                iterations,
                reason: "the tests passed".to_string(),
            };
        }
        let class = classify_output(&outcome.output);
        let detail = summarize(&outcome.output, 8);
        let Some(fix) = propose_fix(class, &outcome.output) else {
            iterations.push(Iteration {
                index,
                outcome: "failed".to_string(),
                failure_class: Some(class.as_str().to_string()),
                detail,
                applied: None,
            });
            return RepairResult {
                loop_id: loop_id.to_string(),
                fixed: false,
                handed_off: true,
                iterations,
                reason: format!(
                    "the failure is {} and no automatic fix is known for it",
                    class.as_str()
                ),
            };
        };
        let applied = apply_fix(&fix);
        iterations.push(Iteration {
            index,
            outcome: "failed".to_string(),
            failure_class: Some(class.as_str().to_string()),
            detail,
            applied: if applied {
                Some(fix.description.clone())
            } else {
                None
            },
        });
        if !applied {
            return RepairResult {
                loop_id: loop_id.to_string(),
                fixed: false,
                handed_off: true,
                iterations,
                reason: format!("the proposed fix could not be applied: {}", fix.description),
            };
        }
    }
    RepairResult {
        loop_id: loop_id.to_string(),
        fixed: false,
        handed_off: true,
        iterations,
        reason: format!("the loop ran out of attempts after {max}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_loop_stops_when_the_tests_pass() {
        let mut calls = 0;
        let mut outcome = TestOutcome::failed("assertion failed: expected 1, got 2");
        let result = run_loop(
            "loop-1",
            &RepairConfig {
                test_command: "cargo test".into(),
                max_iterations: 3,
            },
            &mut |_| {
                calls += 1;
                std::mem::replace(
                    &mut outcome,
                    TestOutcome::passed("test result: ok"),
                )
            },
            &mut |_| true,
        );
        assert!(result.fixed);
        assert!(!result.handed_off);
        assert_eq!(calls, 2);
        assert_eq!(result.iterations.len(), 2);
    }

    #[test]
    fn the_loop_is_bounded() {
        let result = run_loop(
            "loop-1",
            &RepairConfig {
                test_command: "cargo test".into(),
                max_iterations: 2,
            },
            &mut |_| TestOutcome::failed("assertion failed"),
            &mut |_| true,
        );
        assert!(!result.fixed);
        assert!(result.handed_off);
        assert_eq!(result.iterations.len(), 2);
        assert!(result.reason.contains("ran out of attempts"));
    }

    #[test]
    fn a_sandbox_refusal_is_handed_over_rather_than_retried() {
        let mut attempts = 0;
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| {
                attempts += 1;
                TestOutcome::failed("permission denied: outside the sandbox")
            },
            &mut |_| true,
        );
        assert_eq!(attempts, 1);
        assert!(result.handed_off);
        assert_eq!(
            result.iterations[0].failure_class.as_deref(),
            Some("sandbox_denied")
        );
    }

    #[test]
    fn an_unknown_cause_is_handed_over() {
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| TestOutcome::failed("something entirely new happened"),
            &mut |_| true,
        );
        assert!(result.handed_off);
        assert_eq!(result.iterations[0].failure_class.as_deref(), Some("unknown"));
    }

    #[test]
    fn the_loop_does_not_ask_for_a_fix_it_cannot_justify() {
        let fixes = RefCell::new(Vec::new());
        let result = run_loop(
            "loop-1",
            &RepairConfig::default(),
            &mut |_| TestOutcome::failed("the disk is on fire"),
            &mut |fix| {
                fixes.borrow_mut().push(fix.clone());
                true
            },
        );
        assert!(fixes.borrow().is_empty());
        assert!(result.handed_off);
    }
}
