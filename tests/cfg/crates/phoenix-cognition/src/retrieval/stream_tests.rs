// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\retrieval\stream.rs
// original inline module name: tests

    use super::*;

    fn stamp_days_ago(days: i64) -> String {
        (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
    }

    fn candidate(
        id: &str,
        importance: f64,
        age_days: i64,
        embedding: Option<Vec<f32>>,
    ) -> StreamCandidate {
        StreamCandidate {
            record_id: id.into(),
            content: format!("content of {id}"),
            summary: None,
            memory_type: "semantic".into(),
            importance,
            salience: 0.5,
            last_touched_at: stamp_days_ago(age_days),
            affect_valence: None,
            embedding,
        }
