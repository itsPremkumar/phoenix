// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\registry.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    async fn registry() -> (tempfile::TempDir, CandidateRegistry) {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("evolution.db")).unwrap());
        (dir, CandidateRegistry::new(store))
    }

    #[tokio::test]
    async fn an_experiment_round_trips_through_the_registry() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        let record = registry
            .create_experiment("exp-1", &target, "{}", Some("synthetic"), Some("owner"))
            .await
            .unwrap();
        assert_eq!(record.target, target);
        assert_eq!(record.status, "running");

        registry.set_stage("exp-1", "generating", 1).await.unwrap();
        let record = registry.experiment("exp-1").await.unwrap().unwrap();
        assert_eq!(record.stage, "generating");
        assert_eq!(record.iteration, 1);
    }

    #[tokio::test]
    async fn a_candidate_round_trips_through_the_registry() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let mut candidate = Candidate::proposed(
            "cand-1",
            "exp-1",
            0,
            TargetKind::Skill,
            "release",
            "the body",
        );
        candidate.composite = Some(0.75);
        candidate.score = Some(FitnessScore {
            correctness: 0.8,
            procedure_following: 0.7,
            conciseness: 0.6,
            length_penalty: 0.0,
            feedback: "fine".into(),
        });
        registry.store_candidate(&candidate).await.unwrap();

        let stored = registry.candidates("exp-1").await.unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].body, "the body");
        assert_eq!(stored[0].composite, Some(0.75));
        assert_eq!(stored[0].score.as_ref().unwrap().correctness, 0.8);
    }

    #[tokio::test]
    async fn a_version_is_pushed_and_rolled_back() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .push_version("v-1", &target, "body one", None, Some("initial"))
            .await
            .unwrap();
        let second = registry
            .push_version("v-2", &target, "body two", Some("cand-1"), None)
            .await
            .unwrap();
        assert_eq!(second.version, 2);
        assert!(second.live);

        let live = registry.live_version(&target).await.unwrap().unwrap();
        assert_eq!(live.body, "body two");

        let restored = registry.rollback(&target, 1).await.unwrap();
        assert_eq!(restored.body, "body one");
        assert!(restored.live);

        let versions = registry.versions(&target).await.unwrap();
        assert_eq!(versions.len(), 2);
    }

    #[tokio::test]
    async fn rolling_back_to_a_missing_version_is_refused() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        assert!(registry.rollback(&target, 7).await.is_err());
    }

    #[tokio::test]
    async fn a_decision_is_recorded() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .store_decision(
                "dec-1",
                "exp-1",
                Some("cand-1"),
                "approved",
                Some("it improved"),
                Some("operator"),
            )
            .await
            .unwrap();
        let decisions = registry.decisions("exp-1").await.unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].decision, "approved");
    }

    #[tokio::test]
    async fn examples_and_traces_are_stored() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        registry
            .store_examples(
                "exp-1",
                "default",
                &[(
                    "ex-1".into(),
                    "train".into(),
                    "synthetic".into(),
                    "task".into(),
                    "rubric".into(),
                )],
            )
            .await
            .unwrap();
        registry
            .store_traces(
                "exp-1",
                None,
                &[(
                    "trace-1".into(),
                    Some("ex-1".into()),
                    false,
                    0.1,
                    5,
                    "{}".into(),
                )],
            )
            .await
            .unwrap();
        let stored = registry
            .store
            .list_evolution_examples("exp-1")
            .await
            .unwrap();
        assert_eq!(stored.len(), 1);
        let traces = registry
            .store
            .list_evolution_traces("exp-1", 10)
            .await
            .unwrap();
        assert_eq!(traces.len(), 1);
    }

    #[tokio::test]
    async fn a_candidate_state_can_be_moved_forward() {
        let (_dir, registry) = registry().await;
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        registry
            .create_experiment("exp-1", &target, "{}", None, None)
            .await
            .unwrap();
        let candidate =
            Candidate::proposed("cand-1", "exp-1", 0, TargetKind::Skill, "release", "body");
        registry.store_candidate(&candidate).await.unwrap();
        registry
            .set_candidate_state("cand-1", CandidateState::Approved, Some(0.9), None)
            .await
            .unwrap();
        let stored = registry.candidates("exp-1").await.unwrap();
        assert_eq!(stored[0].state, CandidateState::Approved);
        assert_eq!(stored[0].composite, Some(0.9));
    }

    #[tokio::test]
    async fn an_experiment_survives_a_restart() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("evolution.db");
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        {
            let store = Arc::new(Store::new(&path).unwrap());
            let registry = CandidateRegistry::new(store);
            registry
                .create_experiment("exp-1", &target, "{}", None, None)
                .await
                .unwrap();
            registry
                .push_version("v-1", &target, "body one", None, None)
                .await
                .unwrap();
        }
        let store = Arc::new(Store::new(&path).unwrap());
        let registry = CandidateRegistry::new(store);
        let record = registry.experiment("exp-1").await.unwrap().unwrap();
        assert_eq!(record.target.name, "release");
        let versions = registry.versions(&target).await.unwrap();
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].body, "body one");
