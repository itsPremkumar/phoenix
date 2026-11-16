use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope, Strategy, StrategyStats};

pub fn ucb1(stats: &[StrategyStats], c: f64) -> Strategy {
    let total: i64 = stats.iter().map(|arm| arm.pulls).sum();
    for strategy in Strategy::ALL {
        match stats.iter().find(|arm| arm.strategy == *strategy) {
            None => return *strategy,
            Some(arm) if arm.pulls == 0 => return *strategy,
            Some(_) => {}
        }
    }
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

pub fn reward_from(useful: bool, hit_count: usize) -> f64 {
    if !useful {
        return 0.0;
    }
    0.7 + 0.3 * (hit_count.min(5) as f64) / 5.0
}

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

    fn warm(pulls: i64, means: [f64; 5]) -> Vec<StrategyStats> {
        Strategy::ALL
            .iter()
            .zip(means)
            .map(|(strategy, mean)| arm(*strategy, pulls, mean))
            .collect()
    }

    #[test]
    fn cold_arms_win_in_declaration_order() {
        assert_eq!(ucb1(&[], 1.2), Strategy::Lexical);
        let stats = warm(0, [0.0; 5]);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Lexical);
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
        let stats = warm(100, [0.1, 0.8, 0.4, 0.4, 0.4]);
        assert_eq!(ucb1(&stats, 0.1), Strategy::Vector);
        assert_eq!(ucb1(&stats, 1.2), Strategy::Vector);
        assert_eq!(ucb1(&stats, 5.0), Strategy::Vector);
    }

    #[test]
    fn an_under_pulled_arm_gets_its_bonus_back() {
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
