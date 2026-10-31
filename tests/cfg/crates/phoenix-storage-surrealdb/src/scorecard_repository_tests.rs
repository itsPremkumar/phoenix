// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\scorecard_repository.rs
// original inline module name: tests

    use super::*;

    fn scorecard() -> TurnScorecard {
        TurnScorecard {
            id: None,
            run_id: "run-1".into(),
            thread_id: "thread-1".into(),
            turn: 2,
            verdict: ScorecardVerdict::Effective,
            goal_adherence: 90,
            tool_efficiency: 70,
            verification_evidence: 85,
            what_worked: "the patch applied first try".into(),
            what_failed: "one stale test needed a second run".into(),
            next_turn_improvement: "run the suite before claiming done".into(),
            proposals: vec!["verify-before-done".into()],
            model: Some("gpt-4o-mini".into()),
            duration_ms: 1_500,
            created_at: None,
        }
    }

    #[tokio::test]
    async fn scorecards_round_trip_and_aggregate() {
        let engine = crate::SurrealEngine::open_in_memory()
            .await
            .expect("engine");
        let repository = SurrealScorecardRepository::new(engine, "owner-a");

        let id = repository
            .record_scorecard(&scorecard())
            .await
            .expect("recorded");
        let mut second = scorecard();
        second.turn = 3;
        second.verdict = ScorecardVerdict::Ineffective;
        repository
            .record_scorecard(&second)
            .await
            .expect("recorded");

        let listed = repository
            .list_thread_scorecards("thread-1", 10)
            .await
            .expect("listed");
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].turn, 2, "oldest first");
        assert_eq!(listed[0].verdict, ScorecardVerdict::Effective);
        assert_eq!(listed[0].proposals, vec!["verify-before-done".to_string()]);

        let averages = repository.average_scores(10).await.expect("averaged");
        assert_eq!(averages.turns, 2);
        assert_eq!(averages.effective_rate_bp, 5_000.0);
        assert_eq!(averages.goal_adherence, 90.0);

        // Another owner sees nothing.
        let other_engine = crate::SurrealEngine::open_in_memory()
            .await
            .expect("engine");
        let other = SurrealScorecardRepository::new(other_engine, "owner-b");
        assert!(other.recent_scorecards(10).await.unwrap().is_empty());

        // A scoped copy reads the original owner's rows.
        assert_eq!(
            repository
                .scoped_to("owner-a")
                .recent_scorecards(10)
                .await
                .unwrap()
                .len(),
            2
        );
        let _ = id;
    }
