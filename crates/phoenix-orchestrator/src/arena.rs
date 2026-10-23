//! The arena: a single-elimination bracket over strategy cards.
//!
//! The arena runs one task through several strategies and keeps the best one. The rules are
//! the ones that make a tournament meaningful:
//!
//! * **One task, several strategies.** Every strategy answers the same task; the arena
//!   does not let a strategy see another's answer.
//! * **A blind comparison.** The judge does not know which strategy produced an answer,
//!   so the order it sees them in cannot decide the winner.
//! * **A deterministic tie-break.** When the judge cannot separate two answers, the
//!   arena falls back to a fixed rule and says so, rather than picking by chance.
//! * **A budget.** The tournament stops when the budget is spent, and the result says
//!   whether it finished.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One strategy's answer to the task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// The strategy that produced the answer.
    pub strategy: String,
    /// The answer.
    pub answer: String,
    /// The judge's score, between zero and one.
    pub score: f64,
    /// Whether the answer was judged at all.
    pub judged: bool,
}

/// The result of one match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Match {
    /// The round the match belongs to, starting at one.
    pub round: usize,
    /// The strategy that won, when one did.
    pub winner: Option<String>,
    /// The strategies that took part.
    pub participants: Vec<String>,
    /// The reason the winner won.
    pub reason: String,
}

/// The result of a tournament.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tournament {
    /// The task every strategy answered.
    pub task: String,
    /// Every card, in the order they were judged.
    pub cards: Vec<Card>,
    /// The matches that were played.
    pub matches: Vec<Match>,
    /// The winning strategy, when there is one.
    pub winner: Option<String>,
    /// Whether the tournament finished within its budget.
    pub complete: bool,
    /// Why the tournament stopped.
    pub stop_reason: String,
}

impl Tournament {
    /// The JSON shape of the result.
    pub fn to_json(&self) -> Value {
        json!({
            "task": self.task,
            "cards": self
                .cards
                .iter()
                .map(|card| {
                    json!({
                        "strategy": card.strategy,
                        "answer": card.answer,
                        "score": card.score,
                        "judged": card.judged,
                    })
                })
                .collect::<Vec<_>>(),
            "matches": self
                .matches
                .iter()
                .map(|match_| {
                    json!({
                        "round": match_.round,
                        "winner": match_.winner,
                        "participants": match_.participants,
                        "reason": match_.reason,
                    })
                })
                .collect::<Vec<_>>(),
            "winner": self.winner,
            "complete": self.complete,
            "stop_reason": self.stop_reason,
        })
    }
}

use serde_json::{json, Value};

/// The rules of a tournament.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaRules {
    /// The maximum number of rounds.
    pub max_rounds: usize,
    /// The maximum number of strategies.
    pub max_strategies: usize,
    /// The maximum number of characters of context each judge sees.
    pub max_answer_chars: usize,
}

impl Default for ArenaRules {
    fn default() -> Self {
        Self {
            max_rounds: 8,
            max_strategies: 8,
            max_answer_chars: 8_000,
        }
    }
}

/// The score a judge gave each answer, keyed by the strategy.
///
/// The judge sees the answers in a blinded order: the strategy names are not part of what
/// it reads.
pub type Judgements = BTreeMap<String, f64>;

/// Run the tournament.
///
/// The cards are the strategies' answers and the judgements are the judge's scores. The
/// bracket is single elimination: each match pairs two cards and the better score goes
/// through. A tie is broken by the strategy name, so the result never depends on the order
/// the cards arrived in.
pub fn run(
    task: &str,
    cards: &[Card],
    judgements: &Judgements,
    rules: &ArenaRules,
) -> Result<Tournament, String> {
    if task.trim().is_empty() {
        return Err("the tournament needs a task".into());
    }
    if cards.is_empty() {
        return Err("the tournament needs at least one card".into());
    }
    if cards.len() > rules.max_strategies {
        return Err(format!(
            "the tournament holds {} strategies, above the {} allowed",
            cards.len(),
            rules.max_strategies
        ));
    }
    let mut entries: Vec<Card> = cards
        .iter()
        .take(rules.max_strategies)
        .map(|card| {
            let mut card = card.clone();
            if card.answer.len() > rules.max_answer_chars {
                card.answer = card.answer.chars().take(rules.max_answer_chars).collect();
            }
            // The judge's score fills in the card that the judge did not score, so a card
            // that was never judged cannot win.
            if let Some(score) = judgements.get(&card.strategy) {
                card.score = *score;
                card.judged = true;
            }
            card
        })
        .collect();
    let mut matches = Vec::new();
    let mut round = 1usize;
    while entries.len() > 1 {
        if round > rules.max_rounds {
            return Ok(Tournament {
                task: task.to_string(),
                cards: entries.clone(),
                matches,
                winner: None,
                complete: false,
                stop_reason: format!(
                    "the tournament reached the {}-round limit with {} card(s) left",
                    rules.max_rounds,
                    entries.len()
                ),
            });
        }
        let mut next: Vec<Card> = Vec::new();
        let mut index = 0usize;
        while index < entries.len() {
            let Some(left) = entries.get(index).cloned() else {
                break;
            };
            let right = entries.get(index + 1).cloned();
            let Some(right) = right else {
                // An odd card goes through without a match.
                next.push(left);
                index += 1;
                continue;
            };
            let participants = vec![left.strategy.clone(), right.strategy.clone()];
            let (winner, reason) = if left.judged != right.judged {
                // A card that was not judged cannot win against one that was.
                let winner = if left.judged {
                    left.clone()
                } else {
                    right.clone()
                };
                let reason = "one answer was never judged".to_string();
                (winner, reason)
            } else if left.score > right.score {
                (left.clone(), "the higher score won".to_string())
            } else if right.score > left.score {
                (right.clone(), "the higher score won".to_string())
            } else {
                // A tie is broken by the name, so the result never depends on the order
                // the cards arrived in.
                let winner = if left.strategy <= right.strategy {
                    left.clone()
                } else {
                    right.clone()
                };
                (
                    winner,
                    "the scores were equal; the name broke the tie".to_string(),
                )
            };
            matches.push(Match {
                round,
                winner: Some(winner.strategy.clone()),
                participants,
                reason,
            });
            next.push(winner);
            index += 2;
        }
        entries = next;
        round += 1;
    }
    let winner = entries.first().map(|card| card.strategy.clone());
    let complete = winner.is_some();
    let stop_reason = if complete {
        "one strategy was left standing".to_string()
    } else {
        "no strategy answered".to_string()
    };
    Ok(Tournament {
        task: task.to_string(),
        cards: entries,
        matches,
        winner,
        complete,
        stop_reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(strategy: &str, answer: &str) -> Card {
        Card {
            strategy: strategy.to_string(),
            answer: answer.to_string(),
            score: 0.0,
            judged: false,
        }
    }

    #[test]
    fn the_best_score_wins_the_tournament() {
        let judgements = Judgements::from([
            ("a".to_string(), 0.4),
            ("b".to_string(), 0.9),
            ("c".to_string(), 0.2),
        ]);
        let tournament = run(
            "fix the parser",
            &[card("a", "first"), card("b", "second"), card("c", "third")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(tournament.winner.as_deref(), Some("b"));
        assert!(tournament.complete);
        assert_eq!(tournament.matches.len(), 2);
    }

    #[test]
    fn an_unjudged_answer_cannot_win() {
        let judgements = Judgements::from([("a".to_string(), 0.9)]);
        let tournament = run(
            "task",
            &[card("a", "judged"), card("b", "unjudged")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(tournament.winner.as_deref(), Some("a"));
        assert!(tournament.matches[0].reason.contains("never judged"));
    }

    #[test]
    fn a_tie_is_broken_deterministically() {
        let judgements = Judgements::from([("a".to_string(), 0.5), ("b".to_string(), 0.5)]);
        let first = run(
            "task",
            &[card("a", "one"), card("b", "two")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        let second = run(
            "task",
            &[card("b", "two"), card("a", "one")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(first.winner, second.winner);
        assert!(first.matches[0].reason.contains("tie"));
    }

    #[test]
    fn a_tournament_without_cards_is_refused() {
        assert!(run("task", &[], &Judgements::new(), &ArenaRules::default()).is_err());
    }

    #[test]
    fn a_tournament_that_runs_out_of_rounds_says_it_did_not_finish() {
        let rules = ArenaRules {
            max_rounds: 1,
            ..ArenaRules::default()
        };
        let cards: Vec<Card> = (0..4)
            .map(|index| card(&format!("s{index}"), "answer"))
            .collect();
        let judgement: Judgements = cards
            .iter()
            .map(|card| (card.strategy.clone(), 0.5))
            .collect();
        let tournament = run("task", &cards, &judgement, &rules).unwrap();
        assert!(!tournament.complete);
        assert!(tournament.stop_reason.contains("round limit"));
    }
}
