//! The retrieval strategy bandit: UCB1 over the recall arms.
//!
//! Phoenix already has five ways to retrieve — lexical, vector, hybrid, graph
//! expansion, personalized PageRank — and no static choice is right for every
//! owner: one corpus is entity-dense (graph wins), another is prose-heavy
//! (hybrid wins). The multi-armed bandit learns the right arm per owner from
//! the only signal that matters, whether the recall was actually useful.
//! UCB1 is the chosen policy because it is deterministic, needs no sampling
//! machinery, and its single exploration constant has an interpretable meaning:
//! how many pulls of a losing arm the owner buys to keep learning. The
//! statistics are durable rows in `memory_bandit`; selection itself is Rust,
//! because "argmax with a bonus" is not a query.

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope, Strategy, StrategyStats};

/// Pick the next arm with UCB1: `mean_reward + c·sqrt(ln(total_pulls) / pulls)`.
///
/// Cold arms win outright — the first never-pulled arm in [`Strategy::ALL`]
/// order is returned without arithmetic — so an empty store explores in a
/// deterministic sequence instead of dividing by zero. Among warm arms the
/// bonus term shrinks as an arm is pulled, which is the whole idea: uncertainty
/// about an arm falls with evidence, so exploration gravitates to what has not
/// been tried. Ties resolve to the earlier arm in declaration order, keeping
/// the policy a pure function of the statistics.
pub fn ucb1(stats: &[StrategyStats], c: f64) -> Strategy {
    let total: i64 = stats.iter().map(|arm| arm.pulls).sum();
    // Cold start: any arm without a pull — present with zero, or absent from
    // the slice entirely — is infinite optimism and wins in declaration order.
    for strategy in Strategy::ALL {
        match stats.iter().find(|arm| arm.strategy == *strategy) {
            None => return *strategy,
            Some(arm) if arm.pulls == 0 => return *strategy,
            Some(_) => {}
        }
    }
    // Warm start: optimism in the face of uncertainty.
    let log_total = (total.max(1) as f64).ln();
    let mut best = Strategy::ALL[0];
    let mut best_score = f64::NEG_INFINITY;
    for strategy in Strategy::ALL {
        let Some(arm) = stats.iter().find(|arm| arm.strategy == *strategy) else {
            continue;
        };
        if arm.pulls <= 0 {
            continue;
        }
        let mean = arm.reward_sum / arm.pulls as f64;
        let score = mean + c * (log_total / arm.pulls as f64).sqrt();
        if score > best_score {
            best = *strategy;
            best_score = score;
        }
    }
    best
}

/// Fold one reward into an arm's statistics.
///
/// `pulls`, `reward_sum` and `reward_sq` all move; the squared sum is kept
/// because a later Thompson-sampling policy needs the variance without a
/// schema change. An arm missing from the slice is appended rather than
/// dropped, so the vector always converges to one entry per strategy.
pub fn apply_reward(stats: &mut Vec<StrategyStats>, strategy: Strategy, reward: f64) {
    if let Some(arm) = stats.iter_mut().find(|arm| arm.strategy == strategy) {
        arm.pulls += 1;
        arm.reward_sum += reward;
        arm.reward_sq += reward * reward;
    } else {
        stats.push(StrategyStats {
            strategy,
            pulls: 1,
            reward_sum: reward,
            reward_sq: reward * reward,
        });
    }
}

/// The reward for one recall outcome.
///
/// Usefulness is the dominant term (0.7) and how many of the retrieved hits
/// mattered tops it up (0.3, saturating at five hits) — a recall that surfaced
/// one good memory among ten noise rows was less useful than one that surfaced
/// five good ones. A recall judged not useful scores exactly 0.0, never
/// negative: UCB1's mean then naturally starves the arm without dragging the
/// store below zero where the exploration bonus would dominate perversely.
pub fn reward_from(useful: bool, hit_count: usize) -> f64 {
    if !useful {
        return 0.0;
    }
    0.7 + 0.3 * (hit_count.min(5) as f64) / 5.0
}

/// Load the owner's statistics, pick an arm, and record the pull.
///
/// The chosen arm is persisted immediately with `pulls + 1` so a crash between
/// selection and feedback still counts the pull — an under-counted arm is
/// over-explored forever, which is the worse failure. The returned statistics
/// are the loaded snapshot with the same increment applied, so callers see the
/// post-pull state without re-reading the store.
pub async fn select_strategy(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    c: f64,
) -> CognitionResult<(Strategy, Vec<StrategyStats>)> {
    let stats = repo.bandit_stats(owner).await?;
    let choice = ucb1(&stats, c);
    let mut live = stats.clone();
    if let Some(arm) = live.iter_mut().find(|arm| arm.strategy == choice) {
        arm.pulls += 1;
        repo.save_bandit_stats(owner, arm).await?;
    }
    Ok((choice, live))
}

/// Record the reward for a finished recall and log the feedback event.
///
/// The reward updates the arm's durable statistics, and the raw
/// useful/not-useful verdict (with the caller's note) lands in
/// `memory_recall_feedback` keyed by the retrieval trace — the audit trail
/// behind every statistic the bandit will ever act on.
pub async fn record_reward(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    strategy: Strategy,
    useful: bool,
    hit_count: usize,
    trace_id: &str,
    note: Option<String>,
) -> CognitionResult<()> {
    let mut stats = repo.bandit_stats(owner).await?;
    let reward = reward_from(useful, hit_count);
    apply_reward(&mut stats, strategy, reward);
    if let Some(arm) = stats.iter().find(|arm| arm.strategy == strategy) {
        repo.save_bandit_stats(owner, arm).await?;
    }
    repo.record_feedback(owner, trace_id, strategy.as_str(), useful, note)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm(strategy: Strategy, pulls: i64, mean: f64) -> StrategyStats {
        StrategyStats {
            strategy,
            pulls,
            reward_sum: pulls as f64 * mean,
            reward_sq: pulls as f64 * mean * mean,
        }
    }

    /// Five warm arms with one shared pull count and per-arm means, in
    /// declaration order — the shape a loaded store converges to.
    fn warm(pulls: i64, means: [f64; 5]) -> Vec<StrategyStats> {
        Strategy::ALL
            .iter()
            .zip(means)
            .map(|(strategy, mean)| arm(*strategy, pulls, mean))
            .collect()
    }

    #[test]
    fn cold_arms_win_in_declaration_order() {
        // An empty store starts with the first arm.
        assert_eq!(ucb1(&[], 1.2), Strategy::Lexical);
        // So does a store whose arms are all present but unpulled.
        let stats = warm(0, [0.0; 5]);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Lexical);
        // Once lexical has pulls, the next cold arm is next in order.
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 0, 0.0),
            arm(Strategy::Hybrid, 0, 0.0),
            arm(Strategy::Graph, 0, 0.0),
            arm(Strategy::Ppr, 0, 0.0),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 2, 0.1),
            arm(Strategy::Hybrid, 9, 0.4),
            arm(Strategy::Graph, 0, 0.0),
            arm(Strategy::Ppr, 0, 0.0),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Graph);
        // An arm absent from the slice entirely counts as cold.
        let stats = vec![
            arm(Strategy::Lexical, 4, 0.5),
            arm(Strategy::Vector, 2, 0.1),
            arm(Strategy::Hybrid, 9, 0.4),
            arm(Strategy::Graph, 3, 0.4),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Ppr);
    }

    #[test]
    fn the_better_arm_converges() {
        // Equal pull counts make the bonuses identical, so the higher mean
        // wins under any exploration constant, shy or bold.
        let stats = warm(100, [0.1, 0.8, 0.4, 0.4, 0.4]);
        assert_eq!(ucb1(&stats, 0.1), Strategy::Vector);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
        assert_eq!(ucb1(&stats, 5.0), Strategy::Vector);
    }

    #[test]
    fn an_under_pulled_arm_gets_its_bonus_back() {
        // Same mean, very different pull counts: the uncertainty bonus must
        // favor the less-sampled arm at a realistic exploration constant.
        let stats = vec![
            arm(Strategy::Lexical, 1000, 0.5),
            arm(Strategy::Vector, 5, 0.5),
            arm(Strategy::Hybrid, 100, 0.2),
            arm(Strategy::Graph, 100, 0.2),
            arm(Strategy::Ppr, 100, 0.2),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
    }

    #[test]
    fn ties_resolve_to_the_earlier_arm() {
        let stats = vec![
            arm(Strategy::Lexical, 10, 0.5),
            arm(Strategy::Vector, 20, 0.2),
            arm(Strategy::Hybrid, 10, 0.5),
            arm(Strategy::Graph, 20, 0.2),
            arm(Strategy::Ppr, 20, 0.2),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Lexical);
        let stats = vec![
            arm(Strategy::Lexical, 20, 0.1),
            arm(Strategy::Vector, 20, 0.1),
            arm(Strategy::Hybrid, 7, 0.6),
            arm(Strategy::Graph, 7, 0.6),
            arm(Strategy::Ppr, 20, 0.1),
        ];
        assert_eq!(ucb1(&stats, 1.2), Strategy::Hybrid);
    }

    #[test]
    fn reward_from_scales_with_hits_and_saturates() {
        assert!((reward_from(true, 0) - 0.7).abs() < 1e-9);
        assert!((reward_from(true, 1) - 0.76).abs() < 1e-9);
        assert!((reward_from(true, 5) - 1.0).abs() < 1e-9);
        assert!((reward_from(true, 50) - 1.0).abs() < 1e-9);
        assert_eq!(reward_from(false, 5), 0.0);
        assert_eq!(reward_from(false, 0), 0.0);
    }

    #[test]
    fn apply_reward_updates_the_matching_arm_only() {
        let mut stats = vec![
            arm(Strategy::Lexical, 3, 0.2),
            arm(Strategy::Vector, 1, 0.0),
            arm(Strategy::Hybrid, 2, 0.5),
            arm(Strategy::Graph, 1, 0.4),
            arm(Strategy::Ppr, 1, 0.3),
        ];
        apply_reward(&mut stats, Strategy::Hybrid, 1.0);
        let hybrid = stats
            .iter()
            .find(|arm| arm.strategy == Strategy::Hybrid)
            .unwrap();
        assert_eq!(hybrid.pulls, 3);
        assert!((hybrid.reward_sum - 2.0).abs() < 1e-9);
        assert!((hybrid.reward_sq - 1.5).abs() < 1e-9);
        let lexical = stats
            .iter()
            .find(|arm| arm.strategy == Strategy::Lexical)
            .unwrap();
        assert_eq!(lexical.pulls, 3);
        // A missing arm is appended, not lost.
        let mut sparse = vec![arm(Strategy::Lexical, 1, 0.0)];
        apply_reward(&mut sparse, Strategy::Ppr, 0.7);
        let ppr = sparse
            .iter()
            .find(|arm| arm.strategy == Strategy::Ppr)
            .unwrap();
        assert_eq!(ppr.pulls, 1);
        assert!((ppr.reward_sum - 0.7).abs() < 1e-9);
    }
}
