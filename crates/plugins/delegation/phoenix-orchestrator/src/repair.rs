use phoenix_core::failure::NodeFailureClass;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestOutcome {
    pub passed: bool,
    pub output: String,
}

impl TestOutcome {
    pub fn passed(output: impl Into<String>) -> Self {
        Self {
            passed: true,
            output: output.into(),
        }
    }

    pub fn failed(output: impl Into<String>) -> Self {
        Self {
            passed: false,
            output: output.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateFix {
    pub failure_class: NodeFailureClass,
    pub description: String,
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iteration {
    pub index: u32,
    pub outcome: String,
    pub failure_class: Option<String>,
    pub detail: String,
    pub applied: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairConfig {
    pub test_command: String,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairResult {
    pub loop_id: String,
    pub fixed: bool,
    pub handed_off: bool,
    pub iterations: Vec<Iteration>,
    pub reason: String,
}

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

pub fn propose_fix(class: NodeFailureClass, output: &str) -> Option<CandidateFix> {
    let lower = output.to_lowercase();
    match class {
        NodeFailureClass::SandboxDenied | NodeFailureClass::SecurityBlock => None,
        NodeFailureClass::Auth => None,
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
                std::mem::replace(&mut outcome, TestOutcome::passed("test result: ok"))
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
        assert_eq!(
            result.iterations[0].failure_class.as_deref(),
            Some("unknown")
        );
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
