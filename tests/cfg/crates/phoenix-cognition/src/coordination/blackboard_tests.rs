// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\coordination\blackboard.rs
// original inline module name: tests

    use super::*;

    fn entry(topic: &str, key: &str, content: &str, by: &str, revision: i64) -> BlackboardRecord {
        BlackboardRecord {
            record_id: format!("rec-{revision}"),
            swarm_id: "swarm".into(),
            topic: topic.into(),
            key: key.into(),
            content: content.into(),
            content_kind: BlackboardKind::Note,
            written_by: by.into(),
            revision,
            supersedes: None,
            superseded_by: None,
            state: "active".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
