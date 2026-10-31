// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-proactive\src\brief.rs
// original inline module name: tests

    use super::*;
    use crate::item::ItemStatus;

    fn item(title: &str) -> ProactiveItem {
        ProactiveItem {
            id: "item-1".into(),
            owner_id: None,
            kind: "run_failed".into(),
            severity: "notable".into(),
            tier: "safe".into(),
            signature: "run-failed:abc".into(),
            title: title.into(),
            body: "the run failed".into(),
            rationale: "because".into(),
            judged_by: "heuristic".into(),
            proposals: Default::default(),
            status: ItemStatus::Pending.as_str().into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            decided_at: None,
            decided_by: None,
            decision_note: None,
            snooze_until: None,
            expires_at: None,
        }
    }

    #[test]
    fn empty_brief_still_renders() {
        let brief = render(BriefKind::Morning, &BriefInputs::default(), chrono::Utc::now());
        assert!(brief.text.contains("morning brief"));
        assert_eq!(brief.pending_count, 0);
    }

    #[test]
    fn approvals_lead_and_buffer_counts_group() {
        let inputs = BriefInputs {
            pending: vec![item("a failing run")],
            buffered: vec![
                ("run_completed".into(), "s1".into(), "run one finished".into()),
                ("run_completed".into(), "s2".into(), "run two finished".into()),
                ("run_cancelled".into(), "s3".into(), "run three cancelled".into()),
            ],
            pending_approvals: 2,
            failed_runs_24h: 3,
            completed_runs_24h: 9,
            ..Default::default()
        };
        let brief = render(BriefKind::Evening, &inputs, chrono::Utc::now());
        assert!(brief.text.contains("**2 approvals waiting**"));
        assert!(brief.text.contains("Waiting on you (1)"));
        assert!(brief.text.contains("`run_completed` × 2"));
        assert!(brief.text.contains("failure rate: 25%"));
    }

    #[test]
    fn kinds_round_trip() {
        assert_eq!(BriefKind::parse("morning"), Some(BriefKind::Morning));
        assert_eq!(BriefKind::parse("on_demand"), Some(BriefKind::OnDemand));
        assert_eq!(BriefKind::parse("lunch"), None);
    }
