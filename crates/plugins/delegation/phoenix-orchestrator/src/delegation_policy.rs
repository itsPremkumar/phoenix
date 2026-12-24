//! Per-bot delegation policy and batch-admission decisions.
//!
//! A bot's delegation policy answers three questions before any subagent
//! batch is admitted: may this bot delegate at all, how many child runs may
//! it have outstanding, and how much budget may its delegation tree spend?
//! The decision is typed: a refused bot receives a reason carrying the real
//! numbers, and an admitted bot proceeds with its request unchanged - the
//! child count is never silently clamped to the remaining headroom.
//!
//! Durable batch admission (the host route and the batch repository) lives
//! outside this crate; this module is the policy authority it calls.

use std::collections::BTreeMap;

use phoenix_core::{Budget, BudgetSnapshot};
use thiserror::Error;

/// One durable subagent-batch state, mirroring the `subagent_batch.state`
/// values of the storage schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchLifecycle {
    Planning,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl BatchLifecycle {
    pub const ALL: [BatchLifecycle; 5] = [
        BatchLifecycle::Planning,
        BatchLifecycle::Running,
        BatchLifecycle::Completed,
        BatchLifecycle::Failed,
        BatchLifecycle::Cancelled,
    ];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "planning" => Some(BatchLifecycle::Planning),
            "running" => Some(BatchLifecycle::Running),
            "completed" => Some(BatchLifecycle::Completed),
            "failed" => Some(BatchLifecycle::Failed),
            "cancelled" => Some(BatchLifecycle::Cancelled),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            BatchLifecycle::Planning => "planning",
            BatchLifecycle::Running => "running",
            BatchLifecycle::Completed => "completed",
            BatchLifecycle::Failed => "failed",
            BatchLifecycle::Cancelled => "cancelled",
        }
    }

    /// Whether a retry of this batch must be refused.
    ///
    /// `cancelled` and `failed` are final: the durable store refuses to leave
    /// them, so a retry must never resurrect them. `completed` is deliberately
    /// retryable because the store reopens it to `running` to finish tasks
    /// stranded by an earlier terminal write.
    pub fn is_terminal(self) -> bool {
        matches!(self, BatchLifecycle::Failed | BatchLifecycle::Cancelled)
    }
}

impl std::fmt::Display for BatchLifecycle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The budget dimension that ran out, named so a refusal says what to raise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetDimension {
    InputTokens,
    OutputTokens,
    TotalTokens,
    CostMicros,
    Steps,
    ToolCalls,
    WallClockSecs,
}

impl BudgetDimension {
    pub fn as_str(self) -> &'static str {
        match self {
            BudgetDimension::InputTokens => "input tokens",
            BudgetDimension::OutputTokens => "output tokens",
            BudgetDimension::TotalTokens => "total tokens",
            BudgetDimension::CostMicros => "cost (micros)",
            BudgetDimension::Steps => "steps",
            BudgetDimension::ToolCalls => "tool calls",
            BudgetDimension::WallClockSecs => "wall clock (seconds)",
        }
    }
}

impl std::fmt::Display for BudgetDimension {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why one budget check refused admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetExhaustion {
    /// The dimension's spend reached its limit.
    Exceeded {
        dimension: BudgetDimension,
        spent: u64,
        limit: u64,
    },
    /// The usage counters overflowed `u64`, so the spend cannot be proven
    /// within any limit.
    Overflow { dimension: BudgetDimension },
}

/// The first exhausted dimension of `budget`, measured by `spent`.
///
/// A dimension is exhausted once the spend reaches the limit: there is no
/// headroom left to admit another child. Uncapped dimensions never exhaust.
/// Reserved in-flight cost counts as spent so the same headroom cannot be
/// promised twice. A token or cost sum that overflows `u64` is reported as an
/// overflow, never silently saturated: an unprovable spend is refused.
pub fn budget_exhaustion(budget: &Budget, spent: &BudgetSnapshot) -> Option<BudgetExhaustion> {
    let total_tokens = match spent.input_tokens.checked_add(spent.output_tokens) {
        Some(total) => total,
        None => {
            return Some(BudgetExhaustion::Overflow {
                dimension: BudgetDimension::TotalTokens,
            })
        }
    };
    let cost = match spent.cost_micros.checked_add(spent.reserved_cost_micros) {
        Some(cost) => cost,
        None => {
            return Some(BudgetExhaustion::Overflow {
                dimension: BudgetDimension::CostMicros,
            })
        }
    };
    let wall_clock_secs = spent.elapsed_ms / 1_000;
    [
        (
            BudgetDimension::InputTokens,
            budget.max_input_tokens,
            spent.input_tokens,
        ),
        (
            BudgetDimension::OutputTokens,
            budget.max_output_tokens,
            spent.output_tokens,
        ),
        (
            BudgetDimension::TotalTokens,
            budget.max_total_tokens,
            total_tokens,
        ),
        (BudgetDimension::CostMicros, budget.max_cost_micros, cost),
        (BudgetDimension::Steps, budget.max_steps, spent.steps),
        (
            BudgetDimension::ToolCalls,
            budget.max_tool_calls,
            spent.tool_calls,
        ),
        (
            BudgetDimension::WallClockSecs,
            budget.max_wall_clock_secs,
            wall_clock_secs,
        ),
    ]
    .into_iter()
    .find_map(|(dimension, limit, used)| {
        let limit = limit?;
        (used >= limit).then_some(BudgetExhaustion::Exceeded {
            dimension,
            spent: used,
            limit,
        })
    })
}

/// One bot's delegation policy: whether it may delegate at all, how many
/// child runs it may have outstanding, and the budget its delegation tree may
/// spend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationPolicy {
    pub can_delegate: bool,
    pub max_children: u32,
    pub budget: Budget,
}

impl DelegationPolicy {
    /// A policy that refuses every delegation (the fail-closed default).
    pub fn disabled() -> Self {
        Self {
            can_delegate: false,
            max_children: 0,
            budget: Budget::default(),
        }
    }

    /// Admit the batch request, or refuse it with the specific reason.
    ///
    /// An empty bot id is refused as invalid. A terminal batch is refused
    /// before any limit check, so a cancelled batch can never be resurrected
    /// by retry even by a bot with headroom. The request is never modified: an
    /// admitted bot proceeds unchanged.
    pub fn admit(&self, request: &BatchAdmission) -> Result<(), DelegationRefusal> {
        if request.bot_id.trim().is_empty() {
            return Err(DelegationRefusal::InvalidBotId);
        }
        if let Some(existing) = request.existing {
            if existing.is_terminal() {
                return Err(DelegationRefusal::TerminalBatch { state: existing });
            }
        }
        if !self.can_delegate {
            return Err(DelegationRefusal::DelegationDisabled {
                bot_id: request.bot_id.clone(),
            });
        }
        // Checked, not saturating: `u32::MAX + 1` must refuse even when the
        // cap is `u32::MAX`, never wrap down into an admitted count.
        let Some(outstanding) = request
            .active_children
            .checked_add(request.requested_children)
        else {
            return Err(DelegationRefusal::ChildCountOverflow {
                bot_id: request.bot_id.clone(),
                active: request.active_children,
                requested: request.requested_children,
            });
        };
        if outstanding > self.max_children {
            return Err(DelegationRefusal::ChildCapReached {
                bot_id: request.bot_id.clone(),
                cap: self.max_children,
                active: request.active_children,
                requested: request.requested_children,
            });
        }
        // An indeterminate cost cannot be proven within the budget, so it
        // fails closed instead of being treated as zero.
        if request.spent.cost_indeterminate {
            return Err(DelegationRefusal::IndeterminateCost {
                bot_id: request.bot_id.clone(),
            });
        }
        match budget_exhaustion(&self.budget, &request.spent) {
            None => Ok(()),
            Some(BudgetExhaustion::Exceeded {
                dimension,
                spent,
                limit,
            }) => Err(DelegationRefusal::BudgetExhausted {
                bot_id: request.bot_id.clone(),
                dimension,
                spent,
                limit,
            }),
            Some(BudgetExhaustion::Overflow { dimension }) => {
                Err(DelegationRefusal::UsageOverflow {
                    bot_id: request.bot_id.clone(),
                    dimension,
                })
            }
        }
    }
}

/// The facts one admission decision is made from.
///
/// `active_children` and `spent` are the bot's current usage, so the child cap
/// applies across all of the bot's batches, not just the one being admitted.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchAdmission {
    pub bot_id: String,
    /// The existing batch when this is a retry or continuation; `None` for a
    /// new batch.
    pub existing: Option<BatchLifecycle>,
    /// Child runs the bot already has outstanding.
    pub active_children: u32,
    /// Child runs the batch would add. The request is never truncated.
    pub requested_children: u32,
    /// Budget already spent by the bot's delegation tree.
    pub spent: BudgetSnapshot,
}

impl BatchAdmission {
    pub fn new(bot_id: impl Into<String>) -> Self {
        Self {
            bot_id: bot_id.into(),
            existing: None,
            active_children: 0,
            requested_children: 1,
            spent: BudgetSnapshot {
                input_tokens: 0,
                output_tokens: 0,
                cost_micros: 0,
                reserved_cost_micros: 0,
                cost_indeterminate: false,
                steps: 0,
                tool_calls: 0,
                elapsed_ms: 0,
            },
        }
    }
}

/// Why a delegation batch was refused. Every variant carries the numbers the
/// decision used, so a refused bot is told the real reason and limit.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DelegationRefusal {
    #[error("a bot id must not be empty")]
    InvalidBotId,
    #[error("bot `{bot_id}` has no delegation policy")]
    UnknownBot { bot_id: String },
    #[error("bot `{bot_id}` is not allowed to delegate")]
    DelegationDisabled { bot_id: String },
    #[error(
        "bot `{bot_id}` is at its child cap of {cap}: {active} active plus {requested} requested"
    )]
    ChildCapReached {
        bot_id: String,
        cap: u32,
        active: u32,
        requested: u32,
    },
    #[error(
        "bot `{bot_id}` requested {active} + {requested} children, which overflows the child count"
    )]
    ChildCountOverflow {
        bot_id: String,
        active: u32,
        requested: u32,
    },
    #[error("bot `{bot_id}` exhausted its delegation budget: {dimension} used {spent} of {limit}")]
    BudgetExhausted {
        bot_id: String,
        dimension: BudgetDimension,
        spent: u64,
        limit: u64,
    },
    #[error("bot `{bot_id}` has an unrepresentable {dimension} spend; admission is refused")]
    UsageOverflow {
        bot_id: String,
        dimension: BudgetDimension,
    },
    #[error("bot `{bot_id}` has an indeterminate delegation cost; its budget cannot be proven")]
    IndeterminateCost { bot_id: String },
    #[error("batch is {state} and cannot be retried")]
    TerminalBatch { state: BatchLifecycle },
}

/// The per-bot delegation policies.
///
/// A bot without an entry is refused rather than admitted under an implicit
/// default: fail closed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotDelegationPolicies {
    policies: BTreeMap<String, DelegationPolicy>,
}

impl BotDelegationPolicies {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register (or replace) the policy for a bot.
    ///
    /// An empty or whitespace-only bot id is refused: it would otherwise put
    /// every nameless bot in one shared policy bucket.
    pub fn set(
        &mut self,
        bot_id: impl Into<String>,
        policy: DelegationPolicy,
    ) -> Result<Option<DelegationPolicy>, DelegationRefusal> {
        let bot_id = bot_id.into();
        if bot_id.trim().is_empty() {
            return Err(DelegationRefusal::InvalidBotId);
        }
        Ok(self.policies.insert(bot_id, policy))
    }

    pub fn with(
        mut self,
        bot_id: impl Into<String>,
        policy: DelegationPolicy,
    ) -> Result<Self, DelegationRefusal> {
        self.set(bot_id, policy)?;
        Ok(self)
    }

    /// The bot's policy, or `None` when the id is empty or unregistered.
    pub fn policy(&self, bot_id: &str) -> Option<&DelegationPolicy> {
        if bot_id.trim().is_empty() {
            return None;
        }
        self.policies.get(bot_id)
    }

    /// Resolve the bot's policy and decide the admission. An empty id is
    /// invalid and a missing policy is a typed refusal, never a silent
    /// fallback to a shared default.
    pub fn admit(&self, request: &BatchAdmission) -> Result<(), DelegationRefusal> {
        if request.bot_id.trim().is_empty() {
            return Err(DelegationRefusal::InvalidBotId);
        }
        match self.policies.get(&request.bot_id) {
            Some(policy) => policy.admit(request),
            None => Err(DelegationRefusal::UnknownBot {
                bot_id: request.bot_id.clone(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(can_delegate: bool, max_children: u32) -> DelegationPolicy {
        DelegationPolicy {
            can_delegate,
            max_children,
            budget: Budget::default(),
        }
    }

    fn registry(entries: &[(&str, DelegationPolicy)]) -> BotDelegationPolicies {
        let mut policies = BotDelegationPolicies::new();
        for (bot_id, policy) in entries {
            assert_eq!(policies.set(*bot_id, policy.clone()), Ok(None));
        }
        policies
    }

    fn admission(bot_id: &str, active_children: u32, requested_children: u32) -> BatchAdmission {
        BatchAdmission {
            active_children,
            requested_children,
            ..BatchAdmission::new(bot_id)
        }
    }

    #[test]
    fn bot_a_at_its_cap_is_refused_while_bot_b_with_a_different_policy_is_admitted() {
        let policies = registry(&[("bot-a", policy(true, 2)), ("bot-b", policy(true, 5))]);
        assert_eq!(
            policies.admit(&admission("bot-a", 2, 1)),
            Err(DelegationRefusal::ChildCapReached {
                bot_id: "bot-a".into(),
                cap: 2,
                active: 2,
                requested: 1,
            })
        );
        assert_eq!(policies.admit(&admission("bot-b", 2, 1)), Ok(()));
    }

    #[test]
    fn an_over_cap_request_is_refused_with_its_full_size_never_clamped() {
        let bot_policy = policy(true, 2);
        assert_eq!(
            bot_policy.admit(&admission("bot-a", 0, 5)),
            Err(DelegationRefusal::ChildCapReached {
                bot_id: "bot-a".into(),
                cap: 2,
                active: 0,
                requested: 5,
            })
        );
    }

    #[test]
    fn a_child_count_that_overflows_is_refused_even_at_the_maximum_cap() {
        let bot_policy = policy(true, u32::MAX);
        assert_eq!(
            bot_policy.admit(&admission("bot-a", u32::MAX, 1)),
            Err(DelegationRefusal::ChildCountOverflow {
                bot_id: "bot-a".into(),
                active: u32::MAX,
                requested: 1,
            })
        );
    }

    #[test]
    fn an_empty_bot_id_is_refused_at_registration_and_lookup() {
        let mut policies = registry(&[("bot-a", policy(true, 2))]);
        assert_eq!(
            policies.set("", policy(true, 2)),
            Err(DelegationRefusal::InvalidBotId)
        );
        assert_eq!(
            policies.set("   ", policy(true, 2)),
            Err(DelegationRefusal::InvalidBotId)
        );
        assert_eq!(policies.policy(""), None);
        assert_eq!(
            policies.admit(&admission("", 0, 1)),
            Err(DelegationRefusal::InvalidBotId)
        );
    }

    #[test]
    fn a_cancelled_batch_retried_stays_cancelled() {
        let policies = registry(&[("bot-a", policy(true, 4))]);
        let mut retry = admission("bot-a", 0, 1);
        retry.existing = Some(BatchLifecycle::Cancelled);
        assert_eq!(
            policies.admit(&retry),
            Err(DelegationRefusal::TerminalBatch {
                state: BatchLifecycle::Cancelled,
            })
        );
        retry.existing = Some(BatchLifecycle::Failed);
        assert_eq!(
            policies.admit(&retry),
            Err(DelegationRefusal::TerminalBatch {
                state: BatchLifecycle::Failed,
            })
        );
        retry.existing = Some(BatchLifecycle::Running);
        assert_eq!(policies.admit(&retry), Ok(()));
    }

    #[test]
    fn a_bot_without_a_policy_or_with_delegation_off_is_refused() {
        let policies = BotDelegationPolicies::new();
        assert_eq!(
            policies.admit(&admission("bot-a", 0, 1)),
            Err(DelegationRefusal::UnknownBot {
                bot_id: "bot-a".into(),
            })
        );
        let policies = registry(&[("bot-a", policy(false, 4))]);
        assert_eq!(
            policies.admit(&admission("bot-a", 0, 1)),
            Err(DelegationRefusal::DelegationDisabled {
                bot_id: "bot-a".into(),
            })
        );
    }

    #[test]
    fn an_exhausted_budget_dimension_is_refused_and_a_larger_budget_is_admitted() {
        let mut small = policy(true, 4);
        small.budget = Budget {
            max_total_tokens: Some(100),
            ..Budget::default()
        };
        let mut spent = admission("bot-a", 0, 1);
        spent.spent.input_tokens = 60;
        spent.spent.output_tokens = 40;
        assert_eq!(
            small.admit(&spent),
            Err(DelegationRefusal::BudgetExhausted {
                bot_id: "bot-a".into(),
                dimension: BudgetDimension::TotalTokens,
                spent: 100,
                limit: 100,
            })
        );
        let mut large = policy(true, 4);
        large.budget = Budget {
            max_total_tokens: Some(1_000),
            ..Budget::default()
        };
        assert_eq!(large.admit(&spent), Ok(()));
    }

    #[test]
    fn an_unrepresentable_budget_sum_or_indeterminate_cost_is_refused() {
        let mut bot_policy = policy(true, 4);
        bot_policy.budget = Budget {
            max_total_tokens: Some(u64::MAX),
            max_cost_micros: Some(1_000),
            ..Budget::default()
        };
        let mut spent = admission("bot-a", 0, 1);
        spent.spent.input_tokens = u64::MAX;
        spent.spent.output_tokens = 1;
        assert_eq!(
            bot_policy.admit(&spent),
            Err(DelegationRefusal::UsageOverflow {
                bot_id: "bot-a".into(),
                dimension: BudgetDimension::TotalTokens,
            })
        );
        let mut indeterminate = admission("bot-a", 0, 1);
        indeterminate.spent.cost_indeterminate = true;
        assert_eq!(
            bot_policy.admit(&indeterminate),
            Err(DelegationRefusal::IndeterminateCost {
                bot_id: "bot-a".into(),
            })
        );
    }

    #[test]
    fn lifecycles_round_trip_and_only_cancelled_and_failed_are_terminal() {
        for state in BatchLifecycle::ALL {
            assert_eq!(BatchLifecycle::parse(state.as_str()), Some(state));
        }
        assert_eq!(BatchLifecycle::parse("unknown"), None);
        assert!(BatchLifecycle::Cancelled.is_terminal());
        assert!(BatchLifecycle::Failed.is_terminal());
        assert!(!BatchLifecycle::Completed.is_terminal());
        assert!(!BatchLifecycle::Running.is_terminal());
        assert!(!BatchLifecycle::Planning.is_terminal());
    }
}
