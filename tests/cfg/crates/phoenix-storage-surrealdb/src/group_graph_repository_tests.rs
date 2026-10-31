// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\group_graph_repository.rs
// original inline module name: tests

    use super::*;
    use crate::SurrealEngine;

    async fn seed_group(engine: &SurrealEngine, id: &str) {
        let row = GroupRecord {
            id: RecordId::new("phoenix_group", id),
            record_id: id.to_owned(),
            name: format!("group-{id}"),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        };
        let _: Option<GroupRecord> = engine
            .db()
            .create(RecordId::new("phoenix_group", id))
            .content(row)
            .await
            .unwrap();
