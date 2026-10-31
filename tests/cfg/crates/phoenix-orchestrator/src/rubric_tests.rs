// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\rubric.rs
// original inline module name: tests

    use super::*;
    use crate::acceptance::EvidenceKind;

    fn record(criterion: &str, measured: bool) -> EvidenceRecord {
        EvidenceRecord {
            criterion: criterion.to_string(),
            kind: EvidenceKind::TestExitReport,
            measured,
            source: "cargo test --test parser".to_string(),
            scope: "crates/parser".to_string(),
            detail: String::new(),
            recorded_at: 1_700_000_000,
        }
    }

    fn rubric() -> Rubric {
        Rubric {
            id: "parser".to_string(),
            criteria: vec![
                RubricCriterion {
                    id: "compiles".to_string(),
                    description: "the parser compiles".to_string(),
                    weight: 2,
                    required: true,
                },
                RubricCriterion {
                    id: "handles-empty".to_string(),
                    description: "the parser handles empty input".to_string(),
                    weight: 3,
                    required: true,
                },
                RubricCriterion {
                    id: "is-documented".to_string(),
                    description: "the parser is documented".to_string(),
                    weight: 1,
                    required: false,
                },
            ],
        }
