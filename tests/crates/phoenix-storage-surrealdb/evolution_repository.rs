use phoenix_storage_surrealdb::{
    EvolutionCandidateSpec, EvolutionCandidateTransition, EvolutionCommitSpec,
    EvolutionDecisionSpec, EvolutionEvaluationSpec, EvolutionVersionChange, SurrealRepositories,
};

#[tokio::test]
async fn experiments_candidates_and_promotions_round_trip_in_surreal() {
    let repositories = SurrealRepositories::open_isolated("evolution-storage-test")
        .await
        .unwrap();
    let repository = repositories.evolution.scoped_to("owner");
    let experiment = repository
        .create_evolution_experiment("exp-1", "prompt", "system", "{}", None, Some("owner"))
        .await
        .unwrap();
    assert_eq!(experiment.id, "exp-1");
    repository
        .insert_evolution_candidate(EvolutionCandidateSpec {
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
        .insert_evolution_candidate(EvolutionCandidateSpec {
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
        .insert_evolution_evaluation(EvolutionEvaluationSpec {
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
        .commit_evolution_decision(EvolutionCommitSpec {
            decision: EvolutionDecisionSpec {
                id: "private-decision".into(),
                experiment_id: "private-exp".into(),
                candidate_id: Some("private-candidate".into()),
                decision: "approved".into(),
                reason: None,
                decided_by: None,
                actor_role: None,
                baseline_version: Some(0),
                candidate_digest: None,
            },
            version_change: None,
            candidate: None,
            expected_live_version: None,
        })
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

#[tokio::test]
async fn a_commit_publishes_the_version_and_the_audit_together() {
    let repositories = SurrealRepositories::open_isolated("evolution-commit-test")
        .await
        .unwrap();
    let repository = repositories.evolution.scoped_to("owner-commit");
    repository
        .create_evolution_experiment("exp-commit", "prompt", "commit", "{}", None, None)
        .await
        .unwrap();
    repository
        .insert_evolution_candidate(EvolutionCandidateSpec {
            id: "candidate-commit",
            experiment_id: "exp-commit",
            iteration: 1,
            target_kind: "prompt",
            target_name: "commit",
            body: "the candidate",
            parent_id: None,
            state: "approved",
            score_json: None,
            composite: Some(0.9),
            constraints_json: "[]",
            rejection_reason: None,
            rationale: None,
        })
        .await
        .unwrap();
    repository
        .push_evolution_version("version-1", "prompt", "commit", "v1", None, None)
        .await
        .unwrap();

    let outcome = repository
        .commit_evolution_decision(EvolutionCommitSpec {
            decision: EvolutionDecisionSpec {
                id: "decision-commit".into(),
                experiment_id: "exp-commit".into(),
                candidate_id: Some("candidate-commit".into()),
                decision: "promoted".into(),
                reason: Some("it improved".into()),
                decided_by: Some("usr_reviewer".into()),
                actor_role: Some("operator".into()),
                baseline_version: Some(1),
                candidate_digest: Some("digest".into()),
            },
            version_change: Some(EvolutionVersionChange::Publish {
                id: "version-2".into(),
                target_kind: "prompt".into(),
                target_name: "commit".into(),
                body: "v2".into(),
                note: Some("it improved".into()),
            }),
            candidate: Some(EvolutionCandidateTransition {
                candidate_id: "candidate-commit".into(),
                expected_state: "approved".into(),
                next_state: "promoted".into(),
                rejection_reason: None,
            }),
            expected_live_version: Some(1),
        })
        .await
        .unwrap();

    let version = outcome.version.unwrap();
    assert_eq!(version.version, 2);
    assert!(version.live);
    assert_eq!(outcome.decision.decided_by.as_deref(), Some("usr_reviewer"));
    assert_eq!(outcome.decision.actor_role.as_deref(), Some("operator"));
    assert_eq!(outcome.decision.baseline_version, Some(1));
    assert_eq!(outcome.decision.result_version, Some(2));
    assert_eq!(outcome.decision.candidate_digest.as_deref(), Some("digest"));
    assert_eq!(
        repository
            .list_evolution_candidates("exp-commit")
            .await
            .unwrap()[0]
            .state,
        "promoted"
    );
}

#[tokio::test]
async fn a_stale_baseline_commit_writes_nothing() {
    let repositories = SurrealRepositories::open_isolated("evolution-stale-test")
        .await
        .unwrap();
    let repository = repositories.evolution.scoped_to("owner-stale");
    repository
        .create_evolution_experiment("exp-stale", "prompt", "stale", "{}", None, None)
        .await
        .unwrap();
    repository
        .push_evolution_version("version-1", "prompt", "stale", "v1", None, None)
        .await
        .unwrap();

    let error = repository
        .commit_evolution_decision(EvolutionCommitSpec {
            decision: EvolutionDecisionSpec {
                id: "decision-stale".into(),
                experiment_id: "exp-stale".into(),
                candidate_id: None,
                decision: "promoted".into(),
                reason: None,
                decided_by: Some("usr_reviewer".into()),
                actor_role: Some("operator".into()),
                baseline_version: Some(0),
                candidate_digest: None,
            },
            version_change: Some(EvolutionVersionChange::Publish {
                id: "version-2".into(),
                target_kind: "prompt".into(),
                target_name: "stale".into(),
                body: "v2".into(),
                note: None,
            }),
            candidate: None,
            expected_live_version: Some(0),
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("moved from 0 to 1"), "{error}");
    assert_eq!(
        repository
            .list_evolution_versions("prompt", "stale")
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(repository
        .list_evolution_decisions("exp-stale")
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn an_audit_only_decision_guards_the_live_baseline() {
    let repositories = SurrealRepositories::open_isolated("evolution-approve-guard-test")
        .await
        .unwrap();
    let repository = repositories.evolution.scoped_to("owner-approve");
    repository
        .create_evolution_experiment("exp-approve", "prompt", "approve", "{}", None, None)
        .await
        .unwrap();
    repository
        .push_evolution_version("version-1", "prompt", "approve", "v1", None, None)
        .await
        .unwrap();

    let spec = |id: &str, expected: i64| EvolutionCommitSpec {
        decision: EvolutionDecisionSpec {
            id: id.into(),
            experiment_id: "exp-approve".into(),
            candidate_id: None,
            decision: "approved".into(),
            reason: None,
            decided_by: Some("usr_reviewer".into()),
            actor_role: Some("operator".into()),
            baseline_version: Some(0),
            candidate_digest: None,
        },
        version_change: None,
        candidate: None,
        expected_live_version: Some(expected),
    };
    let error = repository
        .commit_evolution_decision(spec("decision-approve-stale", 0))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("moved from 0 to 1"), "{error}");
    assert!(repository
        .list_evolution_decisions("exp-approve")
        .await
        .unwrap()
        .is_empty());

    let outcome = repository
        .commit_evolution_decision(spec("decision-approve-ok", 1))
        .await
        .unwrap();
    assert_eq!(outcome.decision.decided_by.as_deref(), Some("usr_reviewer"));
    assert_eq!(outcome.decision.result_version, None);
    assert_eq!(
        repository
            .list_evolution_decisions("exp-approve")
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_rejection_commit_persists_the_reason_on_the_candidate() {
    let repositories = SurrealRepositories::open_isolated("evolution-reject-test")
        .await
        .unwrap();
    let repository = repositories.evolution.scoped_to("owner-reject");
    repository
        .create_evolution_experiment("exp-reject", "prompt", "reject", "{}", None, None)
        .await
        .unwrap();
    repository
        .insert_evolution_candidate(EvolutionCandidateSpec {
            id: "candidate-reject",
            experiment_id: "exp-reject",
            iteration: 1,
            target_kind: "prompt",
            target_name: "reject",
            body: "the candidate",
            parent_id: None,
            state: "approved",
            score_json: None,
            composite: None,
            constraints_json: "[]",
            rejection_reason: None,
            rationale: None,
        })
        .await
        .unwrap();

    let outcome = repository
        .commit_evolution_decision(EvolutionCommitSpec {
            decision: EvolutionDecisionSpec {
                id: "decision-reject".into(),
                experiment_id: "exp-reject".into(),
                candidate_id: Some("candidate-reject".into()),
                decision: "rejected".into(),
                reason: Some("it regressed".into()),
                decided_by: Some("usr_reviewer".into()),
                actor_role: Some("operator".into()),
                baseline_version: Some(0),
                candidate_digest: Some("digest".into()),
            },
            version_change: None,
            candidate: Some(EvolutionCandidateTransition {
                candidate_id: "candidate-reject".into(),
                expected_state: "approved".into(),
                next_state: "rejected".into(),
                rejection_reason: Some("it regressed".into()),
            }),
            expected_live_version: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(outcome.decision.decision, "rejected");
    let candidate = repository
        .list_evolution_candidates("exp-reject")
        .await
        .unwrap()
        .remove(0);
    assert_eq!(candidate.state, "rejected");
    assert_eq!(candidate.rejection_reason.as_deref(), Some("it regressed"));
}
