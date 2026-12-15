use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn experiments_candidates_and_promotions_round_trip_in_surreal() {
    let repositories = SurrealRepositories::open_isolated("evolution-storage-test")
        .await
        .unwrap();
    let repository = &repositories.evolution;
    let experiment = repository
        .create_evolution_experiment("exp-1", "prompt", "system", "{}", None, Some("owner"))
        .await
        .unwrap();
    assert_eq!(experiment.id, "exp-1");
    repository
        .insert_evolution_candidate(phoenix_storage_surrealdb::EvolutionCandidateSpec {
            id: "candidate-1",
            experiment_id: "exp-1",
            iteration: 1,
            target_kind: "prompt",
            target_name: "system",
            body: "new prompt",
            parent_id: None,
            state: "proposed",
            score_json: None,
            composite: None,
            constraints_json: "[]",
            rejection_reason: None,
            rationale: Some("test candidate"),
        })
        .await
        .unwrap();
    repository
        .set_evolution_candidate_state("candidate-1", "approved", Some(0.9), None, None)
        .await
        .unwrap();
    let candidates = repository.list_evolution_candidates("exp-1").await.unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].state, "approved");

    repository
        .push_evolution_version(
            "version-1",
            "prompt",
            "system",
            "v1",
            Some("candidate-1"),
            None,
        )
        .await
        .unwrap();
    repository
        .push_evolution_version("version-2", "prompt", "system", "v2", None, None)
        .await
        .unwrap();
    let versions = repository
        .list_evolution_versions("prompt", "system")
        .await
        .unwrap();
    assert_eq!(
        versions.iter().map(|row| row.version).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(!versions[0].live);
    assert!(versions[1].live);

    let rolled_back = repository
        .set_evolution_live_version("prompt", "system", 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rolled_back.body, "v1");
    assert!(rolled_back.live);
}

#[tokio::test]
async fn evolution_records_are_isolated_by_repository_owner() {
    let repositories = SurrealRepositories::open_isolated("evolution-owner-test")
        .await
        .unwrap();
    let owner_a = repositories.evolution.scoped_to("owner-a");
    let owner_b = repositories.evolution.scoped_to("owner-b");
    owner_a
        .create_evolution_experiment("private-exp", "prompt", "secret", "{}", None, None)
        .await
        .unwrap();
    owner_a
        .insert_evolution_candidate(phoenix_storage_surrealdb::EvolutionCandidateSpec {
            id: "private-candidate",
            experiment_id: "private-exp",
            iteration: 1,
            target_kind: "prompt",
            target_name: "secret",
            body: "private body",
            parent_id: None,
            state: "proposed",
            score_json: None,
            composite: None,
            constraints_json: "[]",
            rejection_reason: None,
            rationale: None,
        })
        .await
        .unwrap();
    owner_a
        .insert_evolution_evaluation(phoenix_storage_surrealdb::EvolutionEvaluationSpec {
            id: "private-evaluation",
            experiment_id: "private-exp",
            candidate_id: Some("private-candidate"),
            dataset_name: "golden",
            split: "test",
            examples: 1,
            score: 0.8,
            metrics_json: "{}",
            report_json: None,
        })
        .await
        .unwrap();
    owner_a
        .insert_evolution_examples(
            "private-exp",
            "golden",
            &[(
                "private-example".into(),
                "test".into(),
                "fixture".into(),
                "input".into(),
                "expected".into(),
            )],
        )
        .await
        .unwrap();
    owner_a
        .insert_evolution_traces(
            "private-exp",
            Some("private-candidate"),
            &[(
                "private-trace".into(),
                Some("private-example".into()),
                true,
                0.8,
                12,
                "{}".into(),
            )],
        )
        .await
        .unwrap();
    owner_a
        .insert_evolution_decision(
            "private-decision",
            "private-exp",
            Some("private-candidate"),
            "approved",
            None,
            None,
        )
        .await
        .unwrap();
    owner_a
        .push_evolution_version(
            "private-version",
            "prompt",
            "secret",
            "private v1",
            None,
            None,
        )
        .await
        .unwrap();

    assert!(owner_a
        .get_evolution_experiment("private-exp")
        .await
        .unwrap()
        .is_some());
    assert!(owner_b
        .get_evolution_experiment("private-exp")
        .await
        .unwrap()
        .is_none());
    assert!(owner_b
        .list_evolution_candidates("private-exp")
        .await
        .unwrap()
        .is_empty());
    assert!(owner_b
        .list_evolution_versions("prompt", "secret")
        .await
        .unwrap()
        .is_empty());
    assert!(owner_b
        .list_evolution_evaluations("private-exp")
        .await
        .unwrap()
        .is_empty());
    assert!(owner_b
        .list_evolution_examples("private-exp")
        .await
        .unwrap()
        .is_empty());
    assert!(owner_b
        .list_evolution_traces("private-exp", 10)
        .await
        .unwrap()
        .is_empty());
    assert!(owner_b
        .list_evolution_decisions("private-exp")
        .await
        .unwrap()
        .is_empty());
    owner_b
        .set_evolution_candidate_state("private-candidate", "rejected", None, None, None)
        .await
        .unwrap();
    assert_eq!(
        owner_a
            .list_evolution_candidates("private-exp")
            .await
            .unwrap()[0]
            .state,
        "proposed"
    );
    assert!(owner_b
        .set_evolution_live_version("prompt", "secret", 1)
        .await
        .unwrap()
        .is_none());
    assert!(
        owner_a
            .list_evolution_versions("prompt", "secret")
            .await
            .unwrap()[0]
            .live
    );
}
