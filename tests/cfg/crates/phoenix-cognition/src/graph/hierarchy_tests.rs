// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\graph\hierarchy.rs
// original inline module name: tests

    use super::*;

    fn node(level: i64, content: &str) -> HierarchyNode {
        HierarchyNode {
            record_id: format!("n{level}"),
            level,
            parent_id: None,
            content: content.into(),
            covers_from: None,
            covers_to: None,
            source_ids: vec![],
            token_count: tokens(content),
            created_at: "2026-01-01T00:00:00Z".into(),
        }
