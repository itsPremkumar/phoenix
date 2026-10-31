// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\reflection.rs
// original inline module name: tests

    use super::*;

    fn node(depth: i64, statement: &str, importance: f64) -> ReflectionRecord {
        ReflectionRecord {
            record_id: format!("r{depth}"),
            tree_id: "main".into(),
            parent_id: None,
            depth,
            question: None,
            statement: statement.into(),
            evidence_ids: Vec::new(),
            importance,
            kind: ReflectionKind::Reflection,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
