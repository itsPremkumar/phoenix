//! Affective memory: a per-agent mood state and mood-congruent recall biasing.
//!
//! Cognitive science has a robust result here: emotional state biases retrieval
//! — memories whose valence matches the current mood are easier to reach
//! (mood-congruent memory). For an agent this is useful rather than ornamental:
//! a run of failed tool calls is evidence the next retrieval should weigh what
//! similar situations taught, and a confident streak licenses leaning on what
//! worked. The state is a two-dimensional valence/arousal pair because that is
//! the minimal axis system the circumplex model needs; it decays by exponential
//! blending so no single turn can swing the mood, and it is durable in
//! `memory_affect_state` so the mood survives a restart.

use std::collections::HashMap;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{AffectLabel, AffectState, CognitionResult, ScoredMemory};

/// How much of the previous mood survives one turn: 70% carries over, 30% is
/// this turn's evidence.
const MOOD_CARRY: f64 = 0.7;
/// How much of this turn's evidence enters the mood.
const MOOD_INPUT: f64 = 0.3;

/// The valence signal a clean turn contributes.
const SIGNAL_CLEAN_TURN: f64 = 0.4;
/// The valence signal a failed turn contributes.
const SIGNAL_FAILED_TURN: f64 = -0.5;
/// The valence signal a completed-but-erroneous turn contributes.
const SIGNAL_TOOL_ERRORS: f64 = -0.2;

/// Advance the mood by one turn's outcome.
///
/// Valence moves toward the turn's outcome signal and arousal toward the
/// turn's pressure (`tool_errors·0.2 + novelty`, capped at 1), each blended at
/// 30% against the previous state — one bad turn nudges, a streak of them
/// moves, and no single event owns the mood. The label is re-classified from
/// the new pair, and the mood note is a deterministic English sentence naming
/// the cause, so a prompt-carried mood line never contains a surprise.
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

/// The mood-congruence multiplier for one memory's valence against the mood.
///
/// The formula `1 - bias + bias·(1 - |item - mood| / 2)` interpolates between
/// no biasing (`bias = 0` → 1.0) and pure congruence (`bias = 1` → `1 - |Δ|/2`,
/// which reaches 0.0 at opposite valences). Valence spans `[-1, 1]` so the
/// difference spans 2 — the division is what keeps the multiplier
/// scale-free. The result is floored at 0.0 so a caller passing out-of-range
/// valences cannot mint a negative score and invert the ranking.
pub fn congruence_multiplier(item_valence: f64, mood_valence: f64, bias: f64) -> f64 {
    let distance = (item_valence - mood_valence).abs();
    (1.0 - bias + bias * (1.0 - distance / 2.0)).max(0.0)
}

/// Re-weight scored memories by mood congruence, in place.
///
/// Each memory whose record id has a known valence is multiplied by its
/// [`congruence_multiplier`]; memories without one are left untouched — no
/// valence is missing evidence, not a zero. The bias shrinks score spreads
/// rather than reordering by type, so the reranker's ordering survives intact
/// when the caller re-sorts.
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

/// Load an agent's persisted mood, if one exists.
///
/// A missing state is not an error: the first turn of a new agent simply has
/// no mood yet, and callers seed one from the first outcome.
pub async fn load(
    repo: &CognitionRepo,
    owner_id: &str,
    agent_id: &str,
) -> CognitionResult<Option<AffectState>> {
    repo.get_affect(owner_id, agent_id).await
}

/// Persist an agent's mood.
///
/// The store clamps the axes to their documented ranges, so a state computed
/// here can never poison the table.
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
        // 0.12 valence, 0 arousal: below every label threshold, so neutral.
        assert_eq!(next.label, AffectLabel::Neutral);
        assert!(next.mood_note.as_deref().unwrap().contains("cleanly"));
        assert!(next.updated_at.ends_with('Z') || next.updated_at.contains('T'));
    }

    #[test]
    fn repeated_success_converges_to_confident_or_positive() {
        let mut mood = from_turn_outcome(None, true, 0, 0.0);
        // Geometric convergence at a 0.7 carry needs ~36 turns to reach 1e-6.
        for _ in 0..60 {
            mood = from_turn_outcome(Some(&mood), true, 0, 0.0);
        }
        // Valence converges to 0.4 with arousal resting at 0: positive.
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
        // Valence converges to -0.5, arousal to min(1, 0.8)*0.3/0.3 = 0.8*... :
        // pressure = min(1.0, 0.8) = 0.8, arousal converges to 0.8.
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
        // A single failure is 30% of the distance to its signal.
        assert!((nudged.valence - (0.9 * 0.7 + (-0.5) * 0.3)).abs() < 1e-9);
    }

    #[test]
    fn tool_errors_dampen_valence_and_raise_arousal() {
        let next = from_turn_outcome(None, true, 5, 0.5);
        // Signal -0.2, pressure min(1, 1.0 + 0.5) = 1.0.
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
        // No bias: the multiplier is exactly 1, whatever the valences.
        assert!((congruence_multiplier(1.0, -1.0, 0.0) - 1.0).abs() < 1e-12);
        // Congruent memories keep 1.0 at any bias.
        assert!((congruence_multiplier(0.4, 0.4, 0.5) - 1.0).abs() < 1e-12);
        // Opposite valences at full bias go to 0; at half bias, halfway.
        assert!(congruence_multiplier(1.0, -1.0, 1.0) < 1e-9);
        assert!((congruence_multiplier(1.0, -1.0, 0.5) - 0.5).abs() < 1e-9);
        // Out-of-range valences still cannot go negative.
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
        // Mood-matched (distance 0): multiplier exactly 1, score untouched.
        assert!((scores[0].score - 1.0).abs() < 1e-12);
        // Opposite (distance 0.8, bias 0.6): 1 - 0.6 + 0.6 * (1 - 0.4) = 0.76.
        assert!((scores[1].score - 0.76).abs() < 1e-9);
        // No valence on record: the score is untouched.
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
