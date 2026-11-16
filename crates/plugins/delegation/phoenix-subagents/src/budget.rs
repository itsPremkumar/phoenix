use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    pub max_steps: Option<u64>,
    pub timeout_secs: Option<u64>,
    pub max_concurrent_children: Option<u32>,
    pub max_depth: Option<u32>,
    pub max_summary_chars: Option<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            max_steps: None,
            timeout_secs: None,
            max_concurrent_children: None,
            max_depth: None,
            max_summary_chars: None,
        }
    }
}

impl Budget {
    pub fn unlimited() -> Self {
        Self::default()
    }

    pub fn with_steps(steps: u64) -> Self {
        Self {
            max_steps: Some(steps),
            ..Default::default()
        }
    }

    pub fn is_unlimited(&self) -> bool {
        *self == Self::default()
    }

    fn resolve_axis<T: Ord + Copy>(parent: Option<T>, requested: Option<T>) -> Option<T> {
        match (parent, requested) {
            (None, requested) => requested,
            (Some(parent), None) => Some(parent),
            (Some(parent), Some(requested)) => Some(parent.min(requested)),
        }
    }

    pub fn intersect(&self, requested: &Budget) -> Budget {
        Budget {
            max_steps: Self::resolve_axis(self.max_steps, requested.max_steps),
            timeout_secs: Self::resolve_axis(self.timeout_secs, requested.timeout_secs),
            max_concurrent_children: Self::resolve_axis(
                self.max_concurrent_children,
                requested.max_concurrent_children,
            ),
            max_depth: Self::resolve_axis(self.max_depth, requested.max_depth),
            max_summary_chars: Self::resolve_axis(
                self.max_summary_chars,
                requested.max_summary_chars,
            ),
        }
    }

    pub fn narrow_to(&self, requested: &Budget) -> SubagentResult<Budget> {
        let check = |name: &str, parent: Option<u64>, asked: Option<u64>| -> SubagentResult<()> {
            if let (Some(parent), Some(asked)) = (parent, asked) {
                if asked > parent {
                    return Err(SubagentError::BudgetExceeded(format!(
                        "requested {name} {asked} exceeds the parent budget's {parent}"
                    )));
                }
            }
            Ok(())
        };
        check("max_steps", self.max_steps, requested.max_steps)?;
        check("timeout_secs", self.timeout_secs, requested.timeout_secs)?;
        check(
            "max_concurrent_children",
            self.max_concurrent_children.map(u64::from),
            requested.max_concurrent_children.map(u64::from),
        )?;
        check(
            "max_depth",
            self.max_depth.map(u64::from),
            requested.max_depth.map(u64::from),
        )?;
        check(
            "max_summary_chars",
            self.max_summary_chars.map(|v| v as u64),
            requested.max_summary_chars.map(|v| v as u64),
        )?;
        Ok(self.intersect(requested))
    }

    pub fn child_budget(&self) -> Budget {
        Budget {
            max_steps: self.max_steps,
            timeout_secs: self.timeout_secs,
            max_concurrent_children: self.max_concurrent_children,
            max_depth: self.max_depth.map(|depth| depth.saturating_sub(1)),
            max_summary_chars: self.max_summary_chars,
        }
    }

    pub fn clamp_summary(&self, summary: &str) -> (String, bool) {
        match self.max_summary_chars {
            Some(limit) if summary.chars().count() > limit => {
                (summary.chars().take(limit).collect(), true)
            }
            _ => (summary.to_string(), false),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BudgetOverride {
    pub max_steps: Option<u64>,
    pub timeout_secs: Option<u64>,
    pub max_concurrent_children: Option<u32>,
    pub max_summary_chars: Option<usize>,
}

impl BudgetOverride {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn as_budget(&self) -> Budget {
        Budget {
            max_steps: self.max_steps,
            timeout_secs: self.timeout_secs,
            max_concurrent_children: self.max_concurrent_children,
            max_depth: None,
            max_summary_chars: self.max_summary_chars,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_child_never_exceeds_the_parent_on_any_axis() {
        let parent = Budget {
            max_steps: Some(100),
            timeout_secs: Some(600),
            max_concurrent_children: Some(2),
            max_depth: Some(3),
            max_summary_chars: Some(10_000),
        };
        let child = parent.intersect(&Budget {
            max_steps: Some(30),
            timeout_secs: None,
            max_concurrent_children: Some(5),
            max_depth: Some(10),
            max_summary_chars: Some(500),
        });
        assert_eq!(child.max_steps, Some(30));
        assert_eq!(child.timeout_secs, Some(600));
        assert_eq!(child.max_concurrent_children, Some(2));
        assert_eq!(child.max_depth, Some(3));
        assert_eq!(child.max_summary_chars, Some(500));
    }

    #[test]
    fn narrowing_refuses_an_explicit_widening_attempt() {
        let parent = Budget::with_steps(50);
        let error = parent
            .narrow_to(&Budget::with_steps(500))
            .expect_err("widening is refused");
        assert!(
            error
                .to_string()
                .contains("requested max_steps 500 exceeds"),
            "{error}"
        );
        assert!(parent.narrow_to(&Budget::with_steps(10)).is_ok());
        assert!(parent.narrow_to(&Budget::default()).is_ok());
    }

    #[test]
    fn depth_shrinks_by_one_for_each_generation() {
        let parent = Budget {
            max_depth: Some(3),
            ..Default::default()
        };
        assert_eq!(parent.child_budget().max_depth, Some(2));
        assert_eq!(parent.child_budget().child_budget().max_depth, Some(1));
        assert_eq!(
            parent
                .child_budget()
                .child_budget()
                .child_budget()
                .max_depth,
            Some(0)
        );
    }

    #[test]
    fn summaries_are_clamped_only_when_a_ceiling_is_set() {
        let budget = Budget {
            max_summary_chars: Some(5),
            ..Default::default()
        };
        let (clamped, truncated) = budget.clamp_summary("abcdefgh");
        assert_eq!(clamped, "abcde");
        assert!(truncated);
        let (kept, truncated) = budget.clamp_summary("abc");
        assert_eq!(kept, "abc");
        assert!(!truncated);
        let (kept, truncated) = Budget::default().clamp_summary("unbounded");
        assert_eq!(kept, "unbounded");
        assert!(!truncated);
    }

    #[test]
    fn overrides_round_trip_through_budgets() {
        let override_input = BudgetOverride {
            max_steps: Some(10),
            ..Default::default()
        };
        assert!(override_input.as_budget().max_steps == Some(10));
        assert!(override_input.as_budget().max_depth.is_none());
        assert!(BudgetOverride::default().is_empty());
    }
}
