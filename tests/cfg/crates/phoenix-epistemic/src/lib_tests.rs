// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-epistemic\src\lib.rs
// original inline module name: tests

    use super::*;

    /// Move a belief's clock into the past, so the age rules can be exercised.
    fn backdate(store: &mut EpistemicStore, key: &str, days: i64) {
        if let Some(belief) = store.beliefs.get_mut(key) {
            let then = Utc::now() - Duration::days(days);
            belief.source.recorded_at = then;
            belief.source.last_verified = then;
            belief.last_used = Some(then);
        }
    }

    #[test]
    fn a_belief_is_recorded_with_its_source() {
        let mut store = EpistemicStore::new();
        assert_eq!(
            store.add_belief(
                "project:acme:ip",
                "10.0.0.1",
                Confidence::Inferred,
                "user:test"
            ),
            ContradictionResult::NoContradiction
        );
        let belief = store.get("project:acme:ip").expect("recorded");
        assert_eq!(belief.value, "10.0.0.1");
        assert_eq!(belief.confidence, Confidence::Inferred);
        assert_eq!(belief.source.origin, "user:test");
        assert_eq!(belief.hits, 0);
    }

    #[test]
    fn a_conflicting_value_archives_the_old_belief() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "old", Confidence::Verified, "user:a");
        let result = store.add_belief("k", "new", Confidence::Inferred, "user:b");
        assert_eq!(
            result,
            ContradictionResult::Contradicted {
                old_value: "old".into(),
                new_value: "new".into(),
            }
        );
        assert_eq!(store.get("k").unwrap().value, "new");
        // The old belief is archived, and the archive key does not keep matching a
        // prefix query for the original key.
        let archived = store
            .beliefs
            .values()
            .find(|belief| belief.value == "old")
            .expect("archived");
        assert!(archived.key.starts_with("contradicted:"));
        assert_eq!(archived.confidence, Confidence::Contradicted);
        let live = store.list_by_key_prefix("k");
        assert_eq!(
            live.len(),
            1,
            "the archive must not match the original prefix"
        );
    }

    #[test]
    fn recording_the_same_value_is_not_a_contradiction() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        let result = store.add_belief("k", "v", Confidence::Verified, "user:b");
        assert_eq!(result, ContradictionResult::NoContradiction);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
    }

    #[test]
    fn a_verified_belief_is_immune_to_decay() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Verified, "user:a");
        backdate(&mut store, "k", 100);
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
    }

    #[test]
    fn an_unverified_belief_decays_one_step_at_a_time() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "k", 100);
        let decayed = store.apply_decay(30);
        assert_eq!(decayed.len(), 1);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Uncertain);
        store.apply_decay(30);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Contradicted);
        // The floor holds.
        store.apply_decay(30);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Contradicted);
    }

    #[test]
    fn a_belief_younger_than_the_window_does_not_decay() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Inferred);
    }

    #[test]
    fn a_recently_used_belief_does_not_decay_even_when_it_is_old() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "k", 100);
        // The belief is used today, so the decay rule's clock is today, not the day it
        // was recorded.
        store.touch("k");
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Inferred);
    }

    #[test]
    fn verifying_a_belief_raises_it_to_verified() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Uncertain, "user:a");
        assert!(store.verify("k"));
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
        assert!(!store.verify("missing"));
    }

    #[test]
    fn a_cold_belief_is_removed_and_a_used_one_survives() {
        let mut store = EpistemicStore::new();
        store.add_belief("cold", "v", Confidence::Inferred, "user:a");
        store.add_belief("used", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "cold", 100);
        backdate(&mut store, "used", 100);
        store.touch("used");
        let removed = store.delete_cold_beliefs(90);
        assert!(removed.contains(&"cold".to_string()));
        assert!(
            !removed.contains(&"used".to_string()),
            "a belief that was used is not cold"
        );
        assert!(store.get("cold").is_none());
        assert!(store.get("used").is_some());
    }

    #[test]
    fn a_backfill_indexes_the_sections_and_skips_the_stubs() {
        let mut store = EpistemicStore::new();
        let content = "\
# Memory

## Rules

Never commit directly to the release branch.

## Empty

##
";
        let added = store.backfill_from_content(content);
        assert_eq!(added, 1);
        assert!(store.get("MEMORY.md##rules").is_some());
    }

    #[test]
    fn a_backfill_never_overwrites_an_existing_belief() {
        let mut store = EpistemicStore::new();
        store.add_belief(
            "MEMORY.md##rules",
            "something else",
            Confidence::Verified,
            "user:a",
        );
        let added = store.backfill_from_content("## Rules\n\nA long enough body to be indexed.\n");
        assert_eq!(added, 0);
        assert_eq!(
            store.get("MEMORY.md##rules").unwrap().confidence,
            Confidence::Verified
        );
    }

    #[test]
    fn the_confidence_ladder_parses_and_prints() {
        for confidence in [
            Confidence::Contradicted,
            Confidence::Uncertain,
            Confidence::Inferred,
            Confidence::Verified,
        ] {
            assert_eq!(Confidence::parse(confidence.as_str()), Some(confidence));
        }
        assert_eq!(Confidence::parse("nonsense"), None);
    }

    #[test]
    fn the_archived_contradictions_are_pruned_after_the_retention() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "old", Confidence::Inferred, "user:a");
        store.add_belief("k", "new", Confidence::Inferred, "user:b");
        assert_eq!(store.list_contradictions().len(), 1);
        let pruned = prune_contradictions(&mut store, 0);
        assert_eq!(pruned.len(), 1);
        assert!(store.list_contradictions().is_empty());
    }

    #[test]
    fn the_digest_distinguishes_the_key_from_the_value() {
        assert_eq!(belief_digest("k", "v"), belief_digest("k", "v"));
        assert_ne!(belief_digest("k", "v"), belief_digest("k", "w"));
        assert_ne!(belief_digest("k", "v"), belief_digest("x", "v"));
    }
