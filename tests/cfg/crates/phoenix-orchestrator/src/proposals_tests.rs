// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\proposals.rs
// original inline module name: tests

    use super::*;

    fn pair() -> ProposalPair {
        ProposalPair::new(
            Proposal::new(
                "general",
                ProposalScope::General,
                "the change does not alter the public interface",
                "the public interface changed",
            ),
            Proposal::new(
                "scoped",
                ProposalScope::Task,
                "the parser handles the empty input",
                "the parser rejects the empty input",
            )
            .with_target("parser"),
        )
    }

    #[test]
    fn a_well_formed_pair_validates() {
        assert!(pair().validate().is_ok());
    }

    #[test]
    fn a_proposal_without_a_falsification_condition_is_refused() {
        let mut broken = pair();
        broken.scoped.falsification = "  ".into();
        let error = broken.validate().unwrap_err();
        assert!(error.contains("falsification"));
    }

    #[test]
    fn a_scoped_proposal_that_names_nothing_is_refused() {
        let mut broken = pair();
        broken.scoped.target = None;
        assert!(broken.validate().is_err());
    }

    #[test]
    fn two_general_proposals_are_refused() {
        let mut broken = pair();
        broken.scoped.scope = ProposalScope::General;
        assert!(broken.validate().is_err());
    }

    #[test]
    fn the_falsification_condition_proves_the_hypothesis_wrong() {
        let pair = pair();
        let (general, scoped) = judge_pair(&pair, "the public interface changed");
        assert_eq!(general, ProposalVerdict::Falsified);
        assert_eq!(scoped, ProposalVerdict::Supported);
    }

    #[test]
    fn the_scoped_proposal_is_falsified_by_its_own_condition() {
        let pair = pair();
        let (_, scoped) = judge_pair(&pair, "the parser rejects the empty input");
        assert_eq!(scoped, ProposalVerdict::Falsified);
    }
