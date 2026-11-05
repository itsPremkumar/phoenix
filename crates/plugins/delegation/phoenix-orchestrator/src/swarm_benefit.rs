//! Deterministic, explainable swarm feasibility estimates.
//!
//! This is the text-and-batch estimator used by Alpha's `/api/swarms/evaluate`
//! contract. It is advisory: it never creates work, claims capacity, or starts
//! a run. Once a dependency graph exists, structural topology analysis can
//! supersede these pre-decomposition estimates.

use serde::Serialize;

const CODE_KEYWORDS: &[&str] = &[
    "refactor",
    "codebase",
    "architecture",
    "microservices",
    "frontend and backend",
    "full stack",
    "audit",
];
const RESEARCH_KEYWORDS: &[&str] = &[
    "research",
    "investigate",
    "benchmark",
    "pros and cons",
    "competitor",
    "literature",
    "debate",
];
const NUMBERED_BATCH_TARGETS: &[&str] = &[
    "companies",
    "repositories",
    "repos",
    "urls",
    "websites",
    "documents",
    "files",
    "endpoints",
    "papers",
];
const MAX_CONCURRENCY: usize = 12;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwarmBenefitDecision {
    pub should_swarm: bool,
    pub mode: String,
    pub reason: String,
    pub estimated_serial_seconds: f64,
    pub estimated_parallel_seconds: f64,
    pub estimated_speedup: f64,
    pub recommended_workers: usize,
    pub estimated_overhead_seconds: f64,
}

/// Mirror Alpha's deterministic pre-plan estimator and response fields.
pub fn estimate_swarm_benefit(goal: &str, items: Option<&[String]>) -> SwarmBenefitDecision {
    let goal_lower = goal.to_lowercase();
    let item_count = items.map_or(0, |items| items.len());

    if item_count > 1 {
        let workers = item_count.min(MAX_CONCURRENCY);
        let serial = item_count as f64 * 20.0;
        let rounds = item_count.div_ceil(workers);
        let overhead = workers as f64 * 0.4 + 3.0;
        let parallel = rounds as f64 * 20.0 + overhead;
        let benefit = serial - parallel;
        let eligible = item_count >= 3 && benefit > 10.0;
        let reason = if eligible {
            format!("Batch workload of {item_count} items. Deploying {workers} workers reduces critical path from {serial:.0}s to {parallel:.0}s ({:.2}x speedup, saving {benefit:.0}s).", serial / parallel.max(1.0))
        } else if item_count < 3 {
            format!("Batch of {item_count} items is below the 3-item floor for swarming, so this runs as a single agent. Swarming would still measure faster ({serial:.0}s serial vs {parallel:.0}s across {workers} workers, a {benefit:.0}s saving); the floor is a fixed policy threshold, not a measured loss.")
        } else {
            format!("Batch of {item_count} items measures only a {benefit:.0}s saving ({serial:.0}s serial vs {parallel:.0}s across {workers} workers), below the 10s net-benefit floor.")
        };
        return decision(
            eligible,
            "map_reduce",
            reason,
            serial,
            parallel,
            eligible,
            workers,
            overhead,
        );
    }

    let has_code_signal = CODE_KEYWORDS
        .iter()
        .any(|keyword| goal_lower.contains(keyword));
    if has_code_signal && goal_lower.contains("frontend") && goal_lower.contains("backend") {
        let workers = 3usize;
        let serial = 180.0;
        let parallel = 65.0;
        let overhead = 15.0;
        return decision(
            true,
            "coding_worktree",
            format!("Multi-component development task identified. Worktree-isolated workers achieve estimated {:.2}x speedup.", serial / parallel),
            serial,
            parallel,
            true,
            workers,
            overhead,
        );
    }

    let has_research_signal = RESEARCH_KEYWORDS
        .iter()
        .any(|keyword| goal_lower.contains(keyword));
    if has_research_signal
        && ["vs", "compare", "debate"]
            .iter()
            .any(|keyword| goal_lower.contains(keyword))
    {
        let serial = 120.0;
        let parallel = 45.0;
        let overhead = 10.0;
        let mode = if goal_lower.contains("debate") {
            "debate"
        } else {
            "scatter_gather"
        };
        return decision(
            true,
            mode,
            format!("Multi-perspective analytical inquiry. Scatter-gather workers explore competing hypotheses concurrently ({:.2}x speedup).", serial / parallel),
            serial,
            parallel,
            true,
            4,
            overhead,
        );
    }

    if let Some(count) = numbered_batch_count(&goal_lower).filter(|count| *count >= 3) {
        let workers = count.min(MAX_CONCURRENCY);
        let serial = count as f64 * 18.0;
        let rounds = count.div_ceil(workers);
        let overhead = workers as f64 * 0.5 + 4.0;
        let parallel = rounds as f64 * 18.0 + overhead;
        return decision(
            true,
            "map_reduce",
            format!("Extracted {count} target entities from goal. Distributed map-reduce will achieve {:.2}x speedup across {workers} workers.", serial / parallel.max(1.0)),
            serial,
            parallel,
            true,
            workers,
            overhead,
        );
    }

    decision(
        false,
        "auto",
        "Goal appears focused and sequentially bounded. Swarm coordination overhead exceeds expected parallel gains; using single agent.".into(),
        15.0,
        15.0,
        false,
        1,
        0.0,
    )
}

fn decision(
    should_swarm: bool,
    mode: &str,
    reason: String,
    serial: f64,
    parallel: f64,
    measured_speedup: bool,
    workers: usize,
    overhead: f64,
) -> SwarmBenefitDecision {
    SwarmBenefitDecision {
        should_swarm,
        mode: mode.to_owned(),
        reason,
        estimated_serial_seconds: serial,
        estimated_parallel_seconds: parallel,
        estimated_speedup: if measured_speedup {
            (serial / parallel.max(1.0) * 100.0).round() / 100.0
        } else {
            1.0
        },
        recommended_workers: if should_swarm { workers } else { 1 },
        estimated_overhead_seconds: overhead,
    }
}

fn numbered_batch_count(goal: &str) -> Option<usize> {
    let tokens: Vec<&str> = goal
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '-')
        .filter(|token| !token.is_empty())
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        let Ok(count) = token.parse::<usize>() else {
            continue;
        };
        if count == 0 {
            continue;
        }
        if tokens
            .iter()
            .skip(index + 1)
            .take(5)
            .any(|candidate| NUMBERED_BATCH_TARGETS.contains(candidate))
        {
            return Some(count);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::estimate_swarm_benefit;

    #[test]
    fn explicit_batches_report_measured_speedup_and_small_batch_refusal() {
        let items = vec!["a".into(), "b".into(), "c".into()];
        let eligible = estimate_swarm_benefit("process these", Some(&items));
        assert!(eligible.should_swarm);
        assert_eq!(eligible.mode, "map_reduce");
        assert_eq!(eligible.recommended_workers, 3);
        assert!(eligible.estimated_speedup > 1.0);

        let small = vec!["a".into(), "b".into()];
        let declined = estimate_swarm_benefit("process these", Some(&small));
        assert!(!declined.should_swarm);
        assert_eq!(declined.recommended_workers, 1);
        assert!(declined.reason.contains("below the 3-item floor"));
        assert!(declined.estimated_parallel_seconds < declined.estimated_serial_seconds);
    }

    #[test]
    fn goal_signals_select_worktree_research_numeric_batch_or_direct() {
        assert_eq!(
            estimate_swarm_benefit("Refactor the frontend and backend architecture", None).mode,
            "coding_worktree"
        );
        assert_eq!(
            estimate_swarm_benefit("Research pros and cons of Rust vs Go", None).mode,
            "scatter_gather"
        );
        assert_eq!(
            estimate_swarm_benefit("Audit 20 open source repositories", None).recommended_workers,
            12
        );
        let direct = estimate_swarm_benefit("Fix one typo", None);
        assert!(!direct.should_swarm);
        assert_eq!(direct.mode, "auto");
    }
}
