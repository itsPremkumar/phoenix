// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\acceptance.rs
// original inline module name: tests

    use super::*;
    use crate::TaskExecutionOutcome;
    use async_trait::async_trait;
    use phoenix_core::TaskState;
    use phoenix_storage::TaskRow;
    use tempfile::tempdir;

    fn evidence(criterion: &str, measured: bool, source: &str) -> EvidenceRecord {
        EvidenceRecord {
            criterion: criterion.into(),
            kind: EvidenceKind::ObservedFact,
            measured,
            source: source.into(),
            scope: "test".into(),
            detail: "measured by test fixture".into(),
            recorded_at: unix_now(),
        }
    }

    #[test]
    fn empty_missing_duplicate_and_failed_criteria_never_pass() {
        assert!(!evaluate_trusted_acceptance(&[], &[], "test").passed());
        assert!(!evaluate_trusted_acceptance(&["criterion".into()], &[], "test").passed());
        assert!(!evaluate_trusted_acceptance(
            &["criterion".into(), " criterion ".into()],
            &[evidence("criterion", true, "fixture")],
            "test"
        )
        .passed());
        assert!(!evaluate_trusted_acceptance(
            &["criterion".into()],
            &[evidence("criterion", false, "fixture")],
            "test"
        )
        .passed());
    }

    #[test]
    fn duplicate_or_unmatched_evidence_cannot_decide_a_criterion() {
        let criterion = "the artifact is correct".to_owned();
        let duplicate = evaluate_trusted_acceptance(
            std::slice::from_ref(&criterion),
            &[
                evidence(&criterion, true, "first probe"),
                evidence(&criterion, true, "second probe"),
            ],
            "test",
        );
        assert!(!duplicate.passed());
        assert_eq!(duplicate.criteria[0].verdict, CriterionVerdict::Unverified);

        let unmatched = evaluate_trusted_acceptance(
            std::slice::from_ref(&criterion),
            &[evidence("typo criterion", true, "probe")],
            "test",
        );
        assert!(!unmatched.passed());
        assert_eq!(unmatched.criteria[0].verdict, CriterionVerdict::Unverified);
        assert!(unmatched
            .notes
            .iter()
            .any(|note| note.contains("undeclared")));
    }

    #[test]
    fn versioned_criteria_parse_without_interpreting_their_prose() {
        assert_eq!(
            parse_criteria(Some(r#"{"version":1,"criteria":["tests pass"]}"#)).unwrap(),
            vec!["tests pass"]
        );
        assert_eq!(
            parse_criteria(Some("tests pass")).unwrap(),
            vec!["tests pass"]
        );
        assert!(parse_criteria(Some(r#"{"version":2,"criteria":[]}"#)).is_err());
        assert!(parse_criteria(None).unwrap().is_empty());
    }

    #[test]
    fn artifact_collector_is_rooted_bounded_and_hashes_bytes() {
        let root = tempdir().unwrap();
        fs::create_dir(root.path().join("out")).unwrap();
        fs::write(root.path().join("out/result.txt"), b"real result").unwrap();
        let collected =
            collect_artifact_digest(root.path(), "out/result.txt", "artifact exists", "result")
                .unwrap()
                .unwrap();
        assert!(collected.measured);
        assert!(collected.detail.contains("sha256="));
        assert!(collect_artifact_digest(root.path(), "../outside", "c", "s").is_err());
        assert!(collect_artifact_digest(root.path(), "missing", "c", "s")
            .unwrap()
            .is_none());
    }

    #[test]
    fn test_exit_report_collector_requires_integer_exit_code() {
        let root = tempdir().unwrap();
        fs::write(
            root.path().join("passed.json"),
            br#"{"exit_code":0,"failed":0}"#,
        )
        .unwrap();
        fs::write(root.path().join("invalid.json"), br#"{"exit_code":true}"#).unwrap();
        let passed = collect_test_exit_report(root.path(), "passed.json", "tests pass", "ci")
            .unwrap()
            .unwrap();
        assert!(passed.measured);
        assert!(passed.detail.contains("exit_code=0"));
        assert!(
            collect_test_exit_report(root.path(), "invalid.json", "tests pass", "ci")
                .unwrap()
                .is_none()
        );
    }

    struct CriterionEvidenceCollector {
        provide_evidence: bool,
    }

    #[async_trait]
    impl TaskEvidenceCollector for CriterionEvidenceCollector {
        async fn collect(
            &self,
            claim: &TaskClaim,
            _agent_output: &MessageRow,
            _cancellation: CancellationToken,
        ) -> Result<Vec<EvidenceRecord>> {
            Ok(if self.provide_evidence {
                vec![evidence(
                    claim.task.acceptance.as_deref().unwrap_or_default(),
                    true,
                    "controlled test probe",
                )]
            } else {
                Vec::new()
            })
        }
