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

    fn admission(bot_id: &str, active_children: u32, requested_children: u32) -> BatchAdmission {
        BatchAdmission {
            active_children,
            requested_children,
            ..BatchAdmission::new(bot_id)
        }
    }

    #[test]
    fn bot_a_at_its_cap_is_refused_while_bot_b_with_a_different_policy_is_admitted() {
        let policies = BotDelegationPolicies::new()
            .with("bot-a", policy(true, 2))
            .with("bot-b", policy(true, 5));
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
    fn a_cancelled_batch_retried_stays_cancelled() {
        let policies = BotDelegationPolicies::new().with("bot-a", policy(true, 4));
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
        let policies = policies.with("bot-a", policy(false, 4));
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
