// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\merge.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn names_normalize_stably() {
        assert_eq!(normalize_name("  Phoenix  Rebuild "), "phoenix rebuild");
        assert_eq!(normalize_name("SurrealDB-3.x!"), "surrealdb 3 x");
        assert_eq!(normalize_name("Alpha"), normalize_name("ALPHA"));
    }

    #[test]
    fn entity_merge_accumulates_descriptions_and_chunks() {
        let merged = merge_entity(None, "Phoenix", "project", "first fact", "c1");
        assert_eq!(merged.source_count, 1);
        // Build a stored row from the first merge.
        let row = GraphEntityRow {
            id: surrealdb::types::RecordId::new("graph_entity", "x"),
            entity_id: "x".into(),
            owner_id: "o".into(),
            workspace: "w".into(),
            name: merged.name.clone(),
            normalized_name: "phoenix".into(),
            entity_type: merged.entity_type.clone(),
            description: merged.description.clone(),
            source_chunk_ids: merged.source_chunk_ids.clone(),
            source_count: merged.source_count,
            degree: 0,
            pagerank: 0.0,
            community_id: None,
            valid_from: None,
            valid_to: None,
            created_at: surrealdb::types::Datetime::now(),
            updated_at: surrealdb::types::Datetime::now(),
        };
        let second = merge_entity(Some(&row), "Phoenix", "project", "second fact", "c1");
        assert_eq!(second.source_count, 2, "same chunk still bumps the counter");
        assert_eq!(second.source_chunk_ids.len(), 1, "chunk list stays deduplicated");
        let third = merge_entity(Some(&row), "Phoenix", "project", "second fact", "c2");
        assert!(third.description.contains("second fact"));
        assert_eq!(third.source_chunk_ids.len(), 2);
    }
