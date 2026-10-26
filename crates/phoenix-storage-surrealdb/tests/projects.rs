use phoenix_storage::{ProjectRepository, ProjectRow};
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::json;

fn project(id: &str, name: &str) -> ProjectRow {
    ProjectRow {
        id: id.to_owned(),
        name: name.to_owned(),
        description: Some("description".into()),
        constitution: "{}".into(),
        phase: "planning".into(),
        state: "active".into(),
        owner_id: None,
        created_at: "2026-10-24T00:00:00Z".into(),
        updated_at: None,
        archived_at: None,
    }
}

#[tokio::test]
async fn project_crud_is_owner_scoped_and_preserves_archive_semantics() {
    let repositories = SurrealRepositories::open_in_memory("owner-a")
        .await
        .expect("in-memory SurrealDB opens");
    let owner_a = repositories.projects.clone();
    let owner_b = owner_a.scoped_to("owner-b");

    owner_a
        .create_project(&project("project-a", "Alpha"))
        .await
        .unwrap();
    owner_b
        .create_project(&project("project-b", "Alpha"))
        .await
        .unwrap();

    assert_eq!(
        owner_a
            .get_project("project-a")
            .await
            .unwrap()
            .unwrap()
            .name,
        "Alpha"
    );
    assert!(owner_b.get_project("project-a").await.unwrap().is_none());
    assert_eq!(owner_a.list_projects(1).await.unwrap().len(), 1);
    assert_eq!(
        owner_b
            .get_project_by_name("Alpha")
            .await
            .unwrap()
            .unwrap()
            .id,
        "project-b"
    );

    assert!(
        owner_a
            .update_project("project-a", Some("Renamed"), None, None, None, None)
            .await
            .unwrap()
    );
    assert_eq!(
        owner_a
            .get_project("project-a")
            .await
            .unwrap()
            .unwrap()
            .name,
        "Renamed"
    );
    assert!(
        !owner_b
            .update_project("project-a", Some("stolen"), None, None, None, None)
            .await
            .unwrap()
    );
    assert!(
        owner_a
            .set_project_archived("project-a", true)
            .await
            .unwrap()
    );
    let archived = owner_a.get_project("project-a").await.unwrap().unwrap();
    assert_eq!(archived.state, "archived");
    assert!(archived.archived_at.is_some());
    assert!(
        owner_a
            .set_project_archived("project-a", false)
            .await
            .unwrap()
    );
    let restored = owner_a.get_project("project-a").await.unwrap().unwrap();
    assert_eq!(restored.state, "active");
    assert!(restored.archived_at.is_none());
}

#[tokio::test]
async fn project_event_journal_allocates_ordered_owner_scoped_sequences() {
    let repositories = SurrealRepositories::open_in_memory("owner-a")
        .await
        .expect("in-memory SurrealDB opens");
    let projects = repositories.projects.clone();
    projects
        .create_project(&project("project-events", "Event log"))
        .await
        .unwrap();

    for id in ["event-1", "event-2"] {
        projects
            .put_domain_row(
                "events",
                json!({
                    "id": id,
                    "project_id": "project-events",
                    "seq": 0,
                    "kind": "project.updated",
                    "actor": "operator",
                    "message": null,
                    "payload": "{}",
                    "created_at": "2026-10-24T00:00:00Z"
                }),
            )
            .await
            .unwrap();
    }

    let events = projects
        .list_domain_rows("events", "project-events")
        .await
        .unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["seq"], 1);
    assert_eq!(events[1]["seq"], 2);

    let owner_b = projects.scoped_to("owner-b");
    assert!(
        owner_b
            .list_domain_rows("events", "project-events")
            .await
            .unwrap()
            .is_empty()
    );
}
