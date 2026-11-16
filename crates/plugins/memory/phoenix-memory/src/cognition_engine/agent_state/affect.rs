use std::collections::HashMap;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{AffectLabel, AffectState, CognitionResult, ScoredMemory};

const MOOD_CARRY: f64 = 0.7;
const MOOD_INPUT: f64 = 0.3;

const SIGNAL_CLEAN_TURN: f64 = 0.4;
const SIGNAL_FAILED_TURN: f64 = -0.5;
const SIGNAL_TOOL_ERRORS: f64 = -0.2;

pub fn from_turn_outcome(
    prev: Option<&AffectState>,
    turn_ok: bool,
    tool_errors: i64,
    novelty: f64,
) -> AffectState {
    let signal = if !turn_ok {
        SIGNAL_FAILED_TURN
    } else if tool_errors > 0 {
        SIGNAL_TOOL_ERRORS
    } else {
        SIGNAL_CLEAN_TURN
    };
    let prev_valence = prev.map(|state| state.valence).unwrap_or(0.0);
    let prev_arousal = prev.map(|state| state.arousal).unwrap_or(0.0);
    let valence = (prev_valence * MOOD_CARRY + signal * MOOD_INPUT).clamp(-1.0, 1.0);
    let pressure = (tool_errors as f64 * 0.2 + novelty).min(1.0);
    let arousal = (prev_arousal * MOOD_CARRY + pressure * MOOD_INPUT).clamp(0.0, 1.0);
    let label = AffectLabel::classify(valence, arousal);
    let cause = if !turn_ok {
        "turn failed"
    } else if tool_errors > 0 {
        "turn completed with tool errors"
    } else {
        "turn completed cleanly"
    };
    AffectState {
        valence,
        arousal,
        label,
        mood_note: Some(format!(
            "{cause}; tool errors: {tool_errors}; novelty: {novelty:.2}"
        )),
        updated_at: chrono::Utc::now().to_rfc3339(),
    }
}

pub fn congruence_multiplier(item_valence: f64, mood_valence: f64, bias: f64) -> f64 {
    let distance = (item_valence - mood_valence).abs();
    (1.0 - bias + bias * (1.0 - distance / 2.0)).max(0.0)
}

pub fn bias_scores(
    scores: &mut [ScoredMemory],
    item_valences: &HashMap<String, f64>,
    mood_valence: f64,
    bias: f64,
) {
    for memory in scores.iter_mut() {
        if let Some(item_valence) = item_valences.get(&memory.record_id) {
            memory.score *= congruence_multiplier(*item_valence, mood_valence, bias);
        }
    }
}

pub async fn load(
    repo: &CognitionRepo,
    owner_id: &str,
    agent_id: &str,
) -> CognitionResult<Option<AffectState>> {
    repo.get_affect(owner_id, agent_id).await
}

pub async fn apply(
    repo: &CognitionRepo,
    owner_id: &str,
    agent_id: &str,
    state: &AffectState,
) -> CognitionResult<()> {
    repo.save_affect(owner_id, agent_id, state).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(valence: f64, arousal: f64) -> AffectState {
        AffectState {
            valence,
            arousal,
            label: AffectLabel::classify(valence, arousal),
            mood_note: None,
            updated_at: String::new(),
        }
    }

    #[test]
    fn a_clean_first_turn_seeds_a_positive_mood() {
        let next = from_turn_outcome(None, true, 0, 0.0);
        assert!((next.valence - (0.4 * 0.3)).abs() < 1e-9);
        assert!((next.arousal - 0.0).abs() < 1e-9);
        assert_eq!(next.label, AffectLabel::Neutral);
        assert!(next.mood_note.as_deref().unwrap().contains("cleanly"));
        assert!(next.updated_at.ends_with('Z') || next.updated_at.contains('T'));
    }

    #[test]
    fn repeated_success_converges_to_confident_or_positive() {
        let mut mood = from_turn_outcome(None, true, 0, 0.0);
        for _ in 0..60 {
            mood = from_turn_outcome(Some(&mood), true, 0, 0.0);
        }
        assert!((mood.valence - 0.4).abs() < 1e-6);
        assert!((mood.arousal - 0.0).abs() < 1e-9);
        assert_eq!(mood.label, AffectLabel::Positive);
    }

    #[test]
    fn failures_drive_the_mood_negative_and_frustrated() {
        let mut mood = from_turn_outcome(None, false, 4, 0.0);
        for _ in 0..60 {
            mood = from_turn_outcome(Some(&mood), false, 4, 0.0);
        }
        assert!((mood.valence - (-0.5)).abs() < 1e-6);
        assert!((mood.arousal - 0.8).abs() < 1e-6);
        assert_eq!(mood.label, AffectLabel::Frustrated);
    }

    #[test]
    fn one_bad_turn_nudges_but_never_swings() {
        let happy = state(0.9, 0.1);
        let nudged = from_turn_outcome(Some(&happy), false, 0, 0.0);
        assert!(nudged.valence < happy.valence);
        assert!(nudged.valence > 0.0);
        assert!((nudged.valence - (0.9 * 0.7 + (-0.5) * 0.3)).abs() < 1e-9);
    }

    #[test]
    fn tool_errors_dampen_valence_and_raise_arousal() {
        let next = from_turn_outcome(None, true, 5, 0.5);
        assert!((next.valence - (-0.06)).abs() < 1e-9);
        assert!((next.arousal - 0.3).abs() < 1e-9);
        assert!(next.mood_note.as_deref().unwrap().contains("tool errors"));
    }

    #[test]
    fn arousal_and_valence_stay_clamped() {
        let extreme = state(-1.0, 1.0);
        for (turn_ok, errors, novelty) in [
            (false, 9, 5.0),
            (true, 9, -3.0),
            (true, 0, -2.0),
            (false, 0, 0.0),
        ] {
            let next = from_turn_outcome(Some(&extreme), turn_ok, errors, novelty);
            assert!((-1.0..=1.0).contains(&next.valence));
            assert!((0.0..=1.0).contains(&next.arousal));
        }
    }

    #[test]
    fn congruence_multiplier_spans_the_bias_axis() {
        assert!((congruence_multiplier(1.0, -1.0, 0.0) - 1.0).abs() < 1e-12);
        assert!((congruence_multiplier(0.4, 0.4, 0.5) - 1.0).abs() < 1e-12);
        assert!(congruence_multiplier(1.0, -1.0, 1.0) < 1e-9);
        assert!((congruence_multiplier(1.0, -1.0, 0.5) - 0.5).abs() < 1e-9);
        assert_eq!(congruence_multiplier(50.0, -50.0, 1.0), 0.0);
    }

    #[test]
    fn bias_scores_touches_only_valenced_memories() {
        let mut scores = vec![
            ScoredMemory {
                record_id: "congruent".into(),
                content: String::new(),
                summary: None,
                memory_type: "semantic".into(),
                importance: 0.5,
                salience: 0.5,
                relevance: 0.5,
                recency: 0.5,
                score: 1.0,
            },
            ScoredMemory {
                record_id: "opposite".into(),
                content: String::new(),
                summary: None,
                memory_type: "semantic".into(),
                importance: 0.5,
                salience: 0.5,
                relevance: 0.5,
                recency: 0.5,
                score: 1.0,
            },
            ScoredMemory {
                record_id: "unknown".into(),
                content: String::new(),
                summary: None,
                memory_type: "semantic".into(),
                importance: 0.5,
                salience: 0.5,
                relevance: 0.5,
                recency: 0.5,
                score: 1.0,
            },
        ];
        let mut valences = HashMap::new();
        valences.insert("congruent".to_string(), 0.4);
        valences.insert("opposite".to_string(), -0.4);
        bias_scores(&mut scores, &valences, 0.4, 0.6);
        assert!((scores[0].score - 1.0).abs() < 1e-12);
        assert!((scores[1].score - 0.76).abs() < 1e-9);
        assert!((scores[2].score - 1.0).abs() < 1e-12);
    }

    #[test]
    fn congruent_memories_outscore_incongruent_ones() {
        let mut scores = vec![
            ScoredMemory {
                record_id: "mood-matched".into(),
                content: String::new(),
                summary: None,
                memory_type: "semantic".into(),
                importance: 0.5,
                salience: 0.5,
                relevance: 0.5,
                recency: 0.5,
                score: 0.9,
            },
            ScoredMemory {
                record_id: "mood-opposed".into(),
                content: String::new(),
                summary: None,
                memory_type: "semantic".into(),
                importance: 0.5,
                salience: 0.5,
                relevance: 0.5,
                recency: 0.5,
                score: 0.9,
            },
        ];
        let mut valences = HashMap::new();
        valences.insert("mood-matched".to_string(), 0.8);
        valences.insert("mood-opposed".to_string(), -0.8);
        bias_scores(&mut scores, &valences, 0.8, 0.8);
        assert!(scores[0].score > scores[1].score);
    }
}
