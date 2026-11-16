use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub strategy: String,
    pub answer: String,
    pub score: f64,
    pub judged: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Match {
    pub round: usize,
    pub winner: Option<String>,
    pub participants: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tournament {
    pub task: String,
    pub cards: Vec<Card>,
    pub matches: Vec<Match>,
    pub winner: Option<String>,
    pub complete: bool,
    pub stop_reason: String,
}

impl Tournament {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArenaRules {
    pub max_rounds: usize,
    pub max_strategies: usize,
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

pub type Judgements = BTreeMap<String, f64>;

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
                next.push(left);
                index += 1;
                continue;
            };
            let participants = vec![left.strategy.clone(), right.strategy.clone()];
            let (winner, reason) = if left.judged != right.judged {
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
