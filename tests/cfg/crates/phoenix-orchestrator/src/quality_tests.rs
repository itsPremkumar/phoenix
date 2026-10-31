// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\quality.rs
// original inline module name: tests

    use super::*;
    use std::fs;

    fn task(id: &str) -> QualityTask {
        QualityTask {
            id: id.to_string(),
            title: "Read the parser source".into(),
            description: Some("Read the parser and report what it does".into()),
            role: Some("researcher".into()),
            acceptance: Some("the parser's behaviour is reported".into()),
        }
    }

    #[test]
    fn a_complete_plan_is_ready() {
        let quality = check_plan("Understand the parser", &[task("a")]);
        assert!(quality.ready);
        assert_eq!(quality.missing, 0);
        assert_eq!(quality.satisfied, 8);
    }

    #[test]
    fn a_task_without_acceptance_criteria_is_not_ready() {
        let mut incomplete = task("a");
        incomplete.acceptance = None;
        let quality = check_plan("Understand the parser", &[incomplete]);
        assert!(!quality.ready);
        assert_eq!(quality.missing, 1);
        assert!(quality
            .findings
            .iter()
            .any(|finding| finding.dimension == Dimension::EmpiricalEvidence
                && finding.verdict == Verdict::Missing));
    }

    #[test]
    fn there_are_eight_dimensions() {
        assert_eq!(Dimension::all().len(), 8);
    }

    #[test]
    fn a_claim_that_names_a_missing_file_is_unresolved() {
        let dir = tempdir();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/present.rs"), "fn main() {}").unwrap();
        let grounding = ground("I updated src/missing.rs and src/present.rs", &dir);
        assert_eq!(grounding.claims.len(), 2);
        assert_eq!(grounding.unresolved.len(), 1);
        assert!(!grounding.grounded);
    }

    #[test]
    fn a_citation_that_was_never_recorded_is_named() {
        let audit = audit_citations(
            "the run reported rcpt_1 and rcpt_9",
            &["rcpt_1".to_string()],
        );
        assert!(!audit.clean);
        assert_eq!(audit.unknown, vec!["rcpt_9".to_string()]);
        assert!(audit.uncited.is_empty());
    }

    fn tempdir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-quality-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
