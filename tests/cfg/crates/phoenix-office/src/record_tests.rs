// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-office\src\record.rs
// original inline module name: tests

    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 20, 12, 0, 0).unwrap()
    }

    #[test]
    fn urgency_is_inferred_from_the_deadline() {
        let now = now();
        assert_eq!(
            Urgency::from_due(Some("2026-10-19"), now),
            Urgency::Critical,
            "an overdue commitment is critical"
        );
        assert_eq!(
            Urgency::from_due(Some("2026-10-20"), now),
            Urgency::Critical
        );
        assert_eq!(Urgency::from_due(Some("2026-10-22"), now), Urgency::High);
        assert_eq!(Urgency::from_due(Some("2026-10-30"), now), Urgency::Medium);
        assert_eq!(Urgency::from_due(Some("2027-01-01"), now), Urgency::Low);
        assert_eq!(Urgency::from_due(None, now), Urgency::Low);
    }

    #[test]
    fn a_commitment_round_trips_through_markdown() {
        let mut commitment = Commitment::new("Ship the release");
        commitment.status = CommitmentStatus::Waiting;
        commitment.urgency = Urgency::High;
        commitment.due = Some("2026-10-25".to_string());
        commitment.delegated_to = Some("sarah".to_string());
        commitment.resolution_path = Some(ResolutionPath::NeedsReply);
        commitment.tags = vec!["release".to_string()];
        commitment.body = "Waiting on the release notes.".to_string();

        let parsed = Commitment::parse(&commitment.to_markdown()).unwrap();
        assert_eq!(parsed.title, "Ship the release");
        assert_eq!(parsed.status, CommitmentStatus::Waiting);
        assert_eq!(parsed.urgency, Urgency::High);
        assert_eq!(parsed.due.as_deref(), Some("2026-10-25"));
        assert_eq!(parsed.delegated_to.as_deref(), Some("sarah"));
        assert_eq!(parsed.resolution_path, Some(ResolutionPath::NeedsReply));
        assert_eq!(parsed.tags, vec!["release"]);
        assert_eq!(parsed.body.trim(), "Waiting on the release notes.");
    }

    #[test]
    fn a_commitment_past_its_staleness_date_is_stale() {
        let mut commitment = Commitment::new("Old thing");
        commitment.stale_after = Some("2026-10-01".to_string());
        assert!(commitment.is_stale(now()));
        commitment.stale_after = Some("2026-12-01".to_string());
        assert!(!commitment.is_stale(now()));
    }

    #[test]
    fn an_unknown_status_falls_back_to_open_rather_than_vanishing() {
        let document = "---\ntitle: X\nstatus: something-new\n---\nbody\n";
        let commitment = Commitment::parse(document).unwrap();
        assert_eq!(commitment.status, CommitmentStatus::Open);
    }

    #[test]
    fn a_debt_record_round_trips() {
        let mut debt = DebtRecord::new("The parser is quadratic", "2026-10-01");
        debt.severity = DebtSeverity::High;
        debt.category = DebtCategory::Performance;
        debt.repo = Some("nearai-ironclaw".to_string());
        let parsed = DebtRecord::parse(&debt.to_markdown()).unwrap();
        assert_eq!(parsed.severity, DebtSeverity::High);
        assert_eq!(parsed.category, DebtCategory::Performance);
        assert_eq!(parsed.repo.as_deref(), Some("nearai-ironclaw"));
    }

    #[test]
    fn a_decision_round_trips() {
        let mut decision = Decision::new("Use SQLite", "2026-10-01");
        decision.reversible = true;
        decision.confidence = Some(0.8);
        decision.participants = vec!["prem".to_string()];
        let parsed = Decision::parse(&decision.to_markdown()).unwrap();
        assert!(parsed.reversible);
        assert_eq!(parsed.confidence, Some(0.8));
        assert_eq!(parsed.participants, vec!["prem"]);
    }

    #[test]
    fn a_parked_idea_round_trips() {
        let mut idea = ParkedIdea::new("Rewrite the router", "2026-10-01");
        idea.relevance = Relevance::High;
        idea.tags = vec!["architecture".to_string()];
        let parsed = ParkedIdea::parse(&idea.to_markdown()).unwrap();
        assert_eq!(parsed.relevance, Relevance::High);
        assert_eq!(parsed.tags, vec!["architecture"]);
    }

    #[test]
    fn a_record_without_a_title_is_not_a_record() {
        assert!(Commitment::parse("---\nstatus: open\n---\nbody\n").is_none());
    }
