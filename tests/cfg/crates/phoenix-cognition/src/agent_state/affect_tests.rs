// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\agent_state\affect.rs
// original inline module name: tests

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
        for _ in 0..30 {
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
        for _ in 0..30 {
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
