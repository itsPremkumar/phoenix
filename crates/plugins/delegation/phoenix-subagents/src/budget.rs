//! Subagent budgets: what one child may spend, and what it may hand down.
//!
//! A budget is the resource contract of a run: how many executor steps it may
//! take, how long it may run, how many children it may fan out, how deep its
//! lineage may grow, and how large its final summary may be. Every value is an
//! optional ceiling so a preset can constrain one axis and leave the rest to the
//! runtime defaults.
//!
//! The one rule that makes budgets composable is **narrowing only**: a child's
//! budget is the intersection of what its parent held and what the spawn request
//! asked for. A request that widens any axis is refused, never silently raised —
//! the same no-widening rule Phoenix applies to permissions and toolsets.

use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

/// The resource ceilings of one subagent run. `None` means "inherit"; the
/// runtime resolves every axis before the run starts, so an executing run
/// always carries a fully-resolved budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    /// The executor-step ceiling: how many model/tool turns the child may take.
    pub max_steps: Option<u64>,
    /// The wall-clock ceiling in seconds. Zero or `None` inherits; a resolved
    /// zero means unlimited only when the operator's global policy allows it.
    pub timeout_secs: Option<u64>,
    /// How many children this run may fan out to at once.
    pub max_concurrent_children: Option<u32>,
    /// How deep below this run child lineages may grow. Depth 1 means children
    /// only; a grandchild needs depth 2.
    pub max_depth: Option<u32>,
    /// The character ceiling on the summary the child returns to its parent.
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
    /// An unlimited budget: the parent grants no extra constraint beyond the
    /// operator's global ceilings.
    pub fn unlimited() -> Self {
        Self::default()
    }

    /// A preset-style budget that sets one axis and inherits the rest.
    pub fn with_steps(steps: u64) -> Self {
        Self {
            max_steps: Some(steps),
            ..Default::default()
        }
    }

    /// Whether every axis is unset.
    pub fn is_unlimited(&self) -> bool {
        *self == Self::default()
    }

    /// Resolve one axis: the child's value when the parent set none, the tighter
    /// of the two when both did, and a refusal only for an explicit attempt to
    /// exceed a parent ceiling (caught by [`Budget::narrow_to`], which has the
    /// request context to name the fix).
    fn resolve_axis<T: Ord + Copy>(parent: Option<T>, requested: Option<T>) -> Option<T> {
        match (parent, requested) {
            (None, requested) => requested,
            (Some(parent), None) => Some(parent),
            (Some(parent), Some(requested)) => Some(parent.min(requested)),
        }
    }

    /// The budget a child actually runs under: the parent's live budget
    /// intersected with what the spawn request asked for. Widening is impossible
    /// by construction here; [`Budget::narrow_to`] is the checked form callers
    /// use when they want the attempt named.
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

    /// Like [`Budget::intersect`], but an axis that asks for more than the
    /// parent grants is a named refusal instead of a silent narrowing. Use this
    /// at the authorization boundary, where the operator wants the attempt
    /// logged; use `intersect` when the tighter value is simply correct.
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

    /// The budget this run grants its own children: every axis is available to
    /// narrow again, except depth, which is one shorter — lineage grows down.
    pub fn child_budget(&self) -> Budget {
        Budget {
            max_steps: self.max_steps,
            timeout_secs: self.timeout_secs,
            max_concurrent_children: self.max_concurrent_children,
            max_depth: self.max_depth.map(|depth| depth.saturating_sub(1)),
            max_summary_chars: self.max_summary_chars,
        }
    }

    /// Truncate a summary to the budget's character ceiling, reporting whether
    /// anything was cut.
    pub fn clamp_summary(&self, summary: &str) -> (String, bool) {
        match self.max_summary_chars {
            Some(limit) if summary.chars().count() > limit => {
                (summary.chars().take(limit).collect(), true)
            }
            _ => (summary.to_string(), false),
        }
    }
}

/// A partial budget a spawn request may carry; every axis is optional and only
/// ever narrows the parent's. This is the type tool schemas expose.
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

    /// The override as a full budget, ready to intersect with a parent's.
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
            max_concurrent_children: Some(5), // wider than the parent's 2
            max_depth: Some(10),              // wider than the parent's 3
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
