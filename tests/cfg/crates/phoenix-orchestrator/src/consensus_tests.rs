// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\consensus.rs
// original inline module name: tests

    use super::*;

    fn vote(voter: &str, stance: &str) -> ConsensusVote {
        ConsensusVote {
            voter: voter.to_string(),
            stance: stance.to_string(),
            weight: None,
            evidence: None,
        }
    }

    #[test]
    fn quorum_and_threshold_produce_approval() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("b", "approve"),
                vote("c", "reject"),
            ],
            &policy,
        );
        // 2/3 counted quorum ≥ 0.5; agreement 2/3 = 0.667 < 0.75 threshold.
        assert_eq!(result.status, "rejected");
        assert_eq!(result.reason, "approval threshold was not met");
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("b", "approve"),
                vote("c", "approve"),
                vote("d", "reject"),
            ],
            &policy,
        );
        assert_eq!(result.status, "approved");
        assert!(result.approved);
        assert!((result.agreement.unwrap() - 0.75).abs() < 1e-9);
    }

    #[test]
    fn a_duplicate_voter_cannot_manufacture_quorum() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(
            &[
                vote("a", "approve"),
                vote("a", "approve"),
                vote("a", "approve"),
            ],
            &policy,
        );
        // Two of the three rows are neutralized to unknown, so only one usable
        // voter remains — below min_voters, and unresolved with an unknown
        // weight in the mix.
        assert_eq!(result.status, "unresolved");
        assert!(result.duplicate_voters.contains(&"a".to_string()));
        assert!(!result.approved);
    }

    #[test]
    fn missing_evidence_blocks_approval_when_the_policy_requires_it() {
        let policy = ConsensusPolicy {
            require_evidence: true,
            ..ConsensusPolicy::default()
        };
        let result = evaluate_consensus(&[vote("a", "approve"), vote("b", "approve")], &policy);
        assert_eq!(result.status, "unresolved");
        assert!(result.reason.contains("missing evidence from: a, b"));
    }

    #[test]
    fn alias_spellings_coerce_to_stances() {
        assert_eq!(VoteStance::coerce("+1"), VoteStance::Approve);
        assert_eq!(VoteStance::coerce("Against"), VoteStance::Reject);
        assert_eq!(VoteStance::coerce("abstained"), VoteStance::Abstain);
        assert_eq!(VoteStance::coerce("nonsense"), VoteStance::Unknown);
    }

    #[test]
    fn no_votes_is_unresolved_not_approved() {
        let policy = ConsensusPolicy::default();
        let result = evaluate_consensus(&[], &policy);
        assert_eq!(result.status, "unresolved");
        assert_eq!(result.reason, "no votes were supplied");
        assert!(!result.approved);
    }
