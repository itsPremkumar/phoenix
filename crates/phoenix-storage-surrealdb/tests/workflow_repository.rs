use phoenix_storage::{
    WorkflowPlanRow, WorkflowQuarantineRow, WorkflowRepository, WorkflowRow, WorkflowRunEventRow,
    WorkflowRunRow, WorkflowTriggerRow, WorkflowWorktreeRow,
};
use phoenix_storage_surrealdb::SurrealRepositories;

fn workflow(id: &str) -> WorkflowRow {
    WorkflowRow {
        id: id.into(),
        name: format!("workflow-{id}"),
        description: None,
        graph: "{}".into(),
        executor: "default".into(),
        state: "draft".into(),
        owner_id: None,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: None,
    }
}

#[tokio::test]
async fn workflows_plans_runs_events_triggers_quarantine_and_worktrees_round_trip() {
    let repositories = SurrealRepositories::open_in_memory("workflow-repository-test")
        .await
        .unwrap();
    let repo = &repositories.workflows;
    let wf = workflow("wfl-test");
    repo.insert_workflow(&wf).await.unwrap();
    assert_eq!(repo.get_workflow(&wf.id).await.unwrap(), Some(wf.clone()));
    let plan = WorkflowPlanRow {
        id: "wpl-test".into(),
        workflow_id: wf.id.clone(),
        version: 1,
        graph: "{\"nodes\":{}}".into(),
        criteria: "[]".into(),
        state: "draft".into(),
        author: None,
        created_at: "2026-01-01T00:00:01Z".into(),
        approved_at: None,
    };
    repo.insert_workflow_plan(&plan).await.unwrap();
    assert_eq!(repo.get_workflow_plan(&wf.id, 1).await.unwrap(), Some(plan));
    let run = WorkflowRunRow {
        id: "wfr-test".into(),
        workflow_id: wf.id.clone(),
        plan_version: 1,
        project_id: None,
        state: "created".into(),
        current_node: None,
        results: "{}".into(),
        signals: "[]".into(),
        events: "[]".into(),
        drift: "{}".into(),
        error: None,
        created_at: "2026-01-01T00:00:02Z".into(),
        updated_at: None,
        started_at: None,
        ended_at: None,
    };
    repo.insert_workflow_run(&run).await.unwrap();
    assert!(
        repo.update_workflow_run(
            &run.id,
            Some("running"),
            Some("node-a"),
            None,
            None,
            None,
            None,
            None
        )
        .await
        .unwrap()
    );
    let updated = repo.get_workflow_run(&run.id).await.unwrap().unwrap();
    assert_eq!(updated.state, "running");
    assert_eq!(updated.current_node.as_deref(), Some("node-a"));
    for (id, kind) in [("wre-a", "node.started"), ("wre-b", "node.completed")] {
        repo.append_workflow_run_event(&WorkflowRunEventRow {
            id: id.into(),
            run_id: run.id.clone(),
            seq: 0,
            kind: kind.into(),
            node: None,
            message: None,
            payload: "{}".into(),
            created_at: "2026-01-01T00:00:03Z".into(),
        })
        .await
        .unwrap();
    }
    let events = repo.list_workflow_run_events(&run.id, 10).await.unwrap();
    assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);
    let event_a = WorkflowRunEventRow {
        id: "wre-c".into(),
        run_id: run.id.clone(),
        seq: 0,
        kind: "parallel-a".into(),
        node: None,
        message: None,
        payload: "{}".into(),
        created_at: "2026-01-01T00:00:04Z".into(),
    };
    let event_b = WorkflowRunEventRow {
        id: "wre-d".into(),
        run_id: run.id.clone(),
        seq: 0,
        kind: "parallel-b".into(),
        node: None,
        message: None,
        payload: "{}".into(),
        created_at: "2026-01-01T00:00:04Z".into(),
    };
    let (a, b) = tokio::join!(
        repo.append_workflow_run_event(&event_a),
        repo.append_workflow_run_event(&event_b)
    );
    assert_eq!(
        vec![a.unwrap(), b.unwrap()]
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        [3, 4].into_iter().collect()
    );
    let trigger = WorkflowTriggerRow {
        id: "wft-test".into(),
        workflow_id: wf.id.clone(),
        kind: "schedule".into(),
        pattern: "daily".into(),
        enabled: true,
        due_at: Some("2026-01-02T00:00:00Z".into()),
        last_fired_at: None,
        state: "armed".into(),
        payload: "{}".into(),
        created_at: "2026-01-01T00:00:04Z".into(),
    };
    repo.insert_workflow_trigger(&trigger).await.unwrap();
    assert_eq!(
        repo.get_workflow_trigger(&trigger.id).await.unwrap(),
        Some(trigger)
    );
    let quarantine = WorkflowQuarantineRow {
        id: "wfq-test".into(),
        workflow_id: Some(wf.id.clone()),
        run_id: Some(run.id.clone()),
        kind: "test".into(),
        reason: "test".into(),
        payload: "{}".into(),
        state: "held".into(),
        created_at: "2026-01-01T00:00:05Z".into(),
        resolved_at: None,
    };
    repo.insert_workflow_quarantine(&quarantine).await.unwrap();
    assert_eq!(
        repo.get_workflow_quarantine(&quarantine.id).await.unwrap(),
        Some(quarantine)
    );
    let worktree = WorkflowWorktreeRow {
        id: "wfwt-test".into(),
        run_id: run.id.clone(),
        node: "node-a".into(),
        path: "C:/tmp/worktree".into(),
        state: "held".into(),
        created_at: "2026-01-01T00:00:06Z".into(),
        released_at: None,
    };
    repo.insert_workflow_worktree(&worktree).await.unwrap();
    assert_eq!(
        repo.list_workflow_worktrees(&run.id).await.unwrap(),
        vec![worktree]
    );
    assert!(
        repo.release_workflow_worktree(&run.id, "node-a")
            .await
            .unwrap()
    );
}
