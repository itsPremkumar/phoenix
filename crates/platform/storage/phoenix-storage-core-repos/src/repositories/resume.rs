//! Interrupted-run resume predicates.
//!
//! A run interrupted by a process stop is settled to `paused` only when it can
//! safely continue: the run (and, for a subagent, every persisted ancestor)
//! must be paused without a cancellation request, must carry its originating
//! user message, must not be linked to a durable task or wait on a tool
//! approval, and every bot identity in the chain must be dispatchable.
//!
//! These predicates are the single source of truth for both startup recovery
//! and the typed `RunRepository` resume checks that the resume routes use.

use std::collections::HashSet;

use surrealdb::types::{RecordId, SurrealValue};

use crate::engine::value;
use crate::error::{SurrealError, SurrealResult};
use crate::repositories::common::record_key_from_id;
use crate::repositories::core::{RunRecord, SurrealCoreStore};

/// Maximum persisted ancestry walked by the resume predicates. The live
/// resume path enforces a tighter delegation depth; this bound only stops a
/// corrupt parent chain from looping forever.
const MAX_RESUME_ANCESTRY: usize = 64;

/// The two interrupted-run shapes recovery distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResumeShape {
    RootChat,
    Subagent,
}

/// Related-record evidence for a resume candidate, gathered in one query.
#[derive(Debug, Clone, Default, SurrealValue)]
pub(crate) struct ResumeEvidence {
    user_message_runs: Vec<RecordId>,
    task_linked_runs: Vec<RecordId>,
    approval_runs: Vec<RecordId>,
    active_bots: Vec<RecordId>,
}

/// One query gathers every related-record fact the predicates need. Only
/// records of `$runs` (the candidate plus its ancestry) and `$bots` (their bot
/// identities) are inspected, and every set is owner-scoped.
const RESUME_EVIDENCE_SQL: &str = r#"
RETURN [{
    user_message_runs: (SELECT VALUE run_id FROM message WHERE owner_id = $owner AND run_id IN $runs AND role = 'user'),
    task_linked_runs: (SELECT VALUE out FROM task_run WHERE owner_id = $owner AND out IN $runs),
    approval_runs: (SELECT VALUE run_id FROM approval WHERE owner_id = $owner AND run_id IN $runs AND state IN ['pending', 'approved']),
    active_bots: (SELECT VALUE id FROM bot WHERE owner_id = $owner AND id IN $bots AND state IN ['active', 'sleeping'] AND paused_at = NONE)
}];
"#;

fn run_key(run: &RunRecord) -> String {
    record_key_from_id(&run.id)
}

/// Shape, state and cancellation gate for one run of the chain. `expected_state`
/// is `running` while recovery classifies an interrupted process, and `paused`
/// once the run has been settled and a resume route re-checks it.
pub(crate) fn resume_shape_allowed(
    shape: ResumeShape,
    run: &RunRecord,
    expected_state: &str,
) -> bool {
    run.state == expected_state
        && !run.cancel_requested
        && run.goal_id.is_none()
        && match shape {
            ResumeShape::RootChat => run.parent_run_id.is_none() && run.agent_id.is_none(),
            ResumeShape::Subagent => run.parent_run_id.is_some() && run.agent_id.is_some(),
        }
}

/// Full admission decision over one walked chain (`chain[0]` is the candidate,
/// the last entry is the root) and the gathered related-record evidence.
pub(crate) fn resume_evidence_allows(
    shape: ResumeShape,
    chain: &[RunRecord],
    evidence: &ResumeEvidence,
    expected_state: &str,
) -> bool {
    let Some(subject) = chain.first() else {
        return false;
    };
    if !resume_shape_allowed(shape, subject, expected_state) {
        return false;
    }
    let chain_keys = chain.iter().map(run_key).collect::<HashSet<_>>();
    if evidence
        .task_linked_runs
        .iter()
        .any(|id| chain_keys.contains(&record_key_from_id(id)))
    {
        return false;
    }
    if evidence
        .approval_runs
        .iter()
        .any(|id| chain_keys.contains(&record_key_from_id(id)))
    {
        return false;
    }
    let active_bots = evidence
        .active_bots
        .iter()
        .map(record_key_from_id)
        .collect::<HashSet<_>>();
    if chain
        .iter()
        .filter_map(|run| run.agent_id.as_deref())
        .any(|bot| !active_bots.contains(bot))
    {
        return false;
    }
    let has_user_message = |run: &RunRecord| {
        evidence
            .user_message_runs
            .iter()
            .any(|id| run_key(run) == record_key_from_id(id))
    };
    match shape {
        ResumeShape::RootChat => has_user_message(subject),
        ResumeShape::Subagent => {
            let Some(root) = chain.last() else {
                return false;
            };
            chain.len() > 1
                && root.parent_run_id.is_none()
                && root.agent_id.is_none()
                && chain[1..].iter().all(|ancestor| {
                    ancestor.state == expected_state
                        && !ancestor.cancel_requested
                        && ancestor.goal_id.is_none()
                        && if ancestor.parent_run_id.is_none() {
                            ancestor.agent_id.is_none()
                        } else {
                            ancestor.agent_id.is_some()
                        }
                })
                && has_user_message(root)
        }
    }
}

impl SurrealCoreStore {
    /// The candidate run followed by its persisted ancestors, nearest first.
    /// `None` when the chain is broken (a missing ancestor) or corrupt (a
    /// cycle or an implausibly deep chain): such a run must never resume.
    async fn resume_chain(
        &self,
        owner_id: &str,
        run_id: &str,
    ) -> SurrealResult<Option<Vec<RunRecord>>> {
        let mut chain = Vec::new();
        let mut next = Some(run_id.to_string());
        let mut seen = HashSet::new();
        while let Some(id) = next {
            if !seen.insert(id.clone()) || chain.len() >= MAX_RESUME_ANCESTRY {
                return Ok(None);
            }
            let Some(run) = self.get_run_for_owner(&id, owner_id).await? else {
                return Ok(None);
            };
            next = run.parent_run_id.as_ref().map(record_key_from_id);
            chain.push(run);
        }
        Ok(Some(chain))
    }

    async fn resume_evidence(
        &self,
        owner_id: &str,
        chain: &[RunRecord],
    ) -> SurrealResult<ResumeEvidence> {
        let runs = chain.iter().map(|run| run.id.clone()).collect::<Vec<_>>();
        let bots = chain
            .iter()
            .filter_map(|run| run.agent_id.as_deref())
            .map(|bot| RecordId::new("bot", bot))
            .collect::<Vec<_>>();
        let rows: Vec<ResumeEvidence> = self
            .engine()
            .query_with(
                RESUME_EVIDENCE_SQL,
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("runs", value(runs)),
                    ("bots", value(bots)),
                ],
            )
            .await?;
        rows.into_iter()
            .next()
            .ok_or_else(|| SurrealError::Query("resume evidence query returned no row".into()))
    }

    async fn resumable_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
        shape: ResumeShape,
        expected_state: &str,
    ) -> SurrealResult<bool> {
        let Some(chain) = self.resume_chain(owner_id, run_id).await? else {
            return Ok(false);
        };
        let evidence = self.resume_evidence(owner_id, &chain).await?;
        Ok(resume_evidence_allows(
            shape,
            &chain,
            &evidence,
            expected_state,
        ))
    }

    /// Whether a paused root-chat run still satisfies the safe-resume rules.
    pub async fn is_resumable_root_chat_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> SurrealResult<bool> {
        self.resumable_for_owner(
            run_id,
            owner_id,
            ResumeShape::RootChat,
            phoenix_core::RunState::Paused.as_str(),
        )
        .await
    }

    /// Whether a paused subagent run and its persisted ancestry can resume
    /// together.
    pub async fn is_resumable_subagent_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> SurrealResult<bool> {
        self.resumable_for_owner(
            run_id,
            owner_id,
            ResumeShape::Subagent,
            phoenix_core::RunState::Paused.as_str(),
        )
        .await
    }

    /// Startup-recovery classification: the shape of an interrupted run that
    /// may be settled to `paused`, or `None` when it must fail closed.
    pub(crate) async fn classify_interrupted_run(
        &self,
        run: &RunRecord,
        owner_id: &str,
    ) -> SurrealResult<Option<ResumeShape>> {
        let shape = match (run.parent_run_id.is_some(), run.agent_id.is_some()) {
            (false, false) => ResumeShape::RootChat,
            (true, true) => ResumeShape::Subagent,
            _ => return Ok(None),
        };
        let resumable = self
            .resumable_for_owner(
                &run_key(run),
                owner_id,
                shape,
                phoenix_core::RunState::Running.as_str(),
            )
            .await?;
        Ok(resumable.then_some(shape))
    }

    /// True when the run still waits on a pending or approved tool approval.
    /// Recovery leaves such runs alone: they are continued through the
    /// approval they are waiting on, never restarted behind its back.
    pub(crate) async fn has_blocking_approval_for_owner(
        &self,
        run_id: &str,
        owner_id: &str,
    ) -> SurrealResult<bool> {
        #[derive(surrealdb::types::SurrealValue)]
        struct ApprovalCount {
            total: i64,
        }
        let rows: Vec<ApprovalCount> = self
            .engine()
            .query_with(
                "SELECT count() AS total FROM approval WHERE owner_id = $owner AND run_id = $run AND state IN ['pending','approved'] GROUP ALL;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("run", value(RecordId::new("run", run_id))),
                ],
            )
            .await?;
        Ok(rows.first().is_some_and(|row| row.total > 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use surrealdb::types::Datetime;

    fn run(id: &str, state: &str) -> RunRecord {
        RunRecord {
            id: RecordId::new("run", id),
            record_id: id.to_string(),
            owner_id: "owner".into(),
            thread_id: Some(RecordId::new("thread", "thread")),
            goal_id: None,
            parent_run_id: None,
            agent_id: None,
            state: state.into(),
            input: None,
            output: None,
            error: None,
            failure_class: None,
            model: None,
            created_at: Datetime::now(),
            updated_at: None,
            started_at: Datetime::now(),
            ended_at: None,
            finished_at: None,
            steps: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            cancel_requested: false,
            checkpoint: None,
        }
    }

    fn child(id: &str, parent: &str, state: &str, bot: &str) -> RunRecord {
        RunRecord {
            parent_run_id: Some(RecordId::new("run", parent)),
            agent_id: Some(bot.into()),
            ..run(id, state)
        }
    }

    fn evidence(
        user: &[&str],
        tasks: &[&str],
        approvals: &[&str],
        bots: &[&str],
    ) -> ResumeEvidence {
        ResumeEvidence {
            user_message_runs: user.iter().map(|id| RecordId::new("run", *id)).collect(),
            task_linked_runs: tasks.iter().map(|id| RecordId::new("run", *id)).collect(),
            approval_runs: approvals
                .iter()
                .map(|id| RecordId::new("run", *id))
                .collect(),
            active_bots: bots.iter().map(|id| RecordId::new("bot", *id)).collect(),
        }
    }

    #[test]
    fn root_chat_requires_a_settled_pause_with_its_user_message() {
        let chain = [run("root", "paused")];
        assert!(resume_evidence_allows(
            ResumeShape::RootChat,
            &chain,
            &evidence(&["root"], &[], &[], &[]),
            "paused"
        ));
        assert!(!resume_evidence_allows(
            ResumeShape::RootChat,
            &chain,
            &evidence(&[], &[], &[], &[]),
            "paused"
        ));
        // Still running is only admissible while recovery classifies it.
        assert!(resume_evidence_allows(
            ResumeShape::RootChat,
            &[run("root", "running")],
            &evidence(&["root"], &[], &[], &[]),
            "running"
        ));
        // A cancelled or task-owned run is never resumed.
        let cancelled = RunRecord {
            cancel_requested: true,
            ..run("root", "paused")
        };
        assert!(!resume_evidence_allows(
            ResumeShape::RootChat,
            &[cancelled],
            &evidence(&["root"], &[], &[], &[]),
            "paused"
        ));
        assert!(!resume_evidence_allows(
            ResumeShape::RootChat,
            &chain,
            &evidence(&["root"], &["root"], &[], &[]),
            "paused"
        ));
        assert!(!resume_evidence_allows(
            ResumeShape::RootChat,
            &chain,
            &evidence(&["root"], &[], &["root"], &[]),
            "paused"
        ));
        // A root chat has no bot identity.
        assert!(!resume_evidence_allows(
            ResumeShape::RootChat,
            &[child("root", "none", "paused", "bot")],
            &evidence(&["root"], &[], &[], &["bot"]),
            "paused"
        ));
    }

    #[test]
    fn subagent_requires_a_paused_clean_chain_with_dispatchable_bots() {
        let chain = [
            child("child", "root", "paused", "bot"),
            run("root", "paused"),
        ];
        let clean = evidence(&["root"], &[], &[], &["bot"]);
        assert!(resume_evidence_allows(
            ResumeShape::Subagent,
            &chain,
            &clean,
            "paused"
        ));
        // The whole ancestry must be settled: a running ancestor refuses.
        let running_ancestor = [
            child("child", "root", "paused", "bot"),
            run("root", "running"),
        ];
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &running_ancestor,
            &clean,
            "paused"
        ));
        // A paused bot identity is not dispatchable.
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &chain,
            &evidence(&["root"], &[], &[], &[]),
            "paused"
        ));
        // The root must carry the originating user message.
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &chain,
            &evidence(&[], &[], &[], &["bot"]),
            "paused"
        ));
        // A task claim or approval anywhere in the chain refuses the resume.
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &chain,
            &evidence(&["root"], &["root"], &[], &["bot"]),
            "paused"
        ));
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &chain,
            &evidence(&["root"], &[], &["child"], &["bot"]),
            "paused"
        ));
        // A malformed ancestry (root with a bot identity) is refused.
        let bad_root = [
            child("child", "root", "paused", "bot"),
            child("root", "x", "paused", "bot"),
        ];
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &bad_root,
            &evidence(&["x"], &[], &[], &["bot"]),
            "paused"
        ));
        // A subagent without a parent is not a subagent.
        assert!(!resume_evidence_allows(
            ResumeShape::Subagent,
            &[child("child", "root", "paused", "bot")],
            &evidence(&["root"], &[], &[], &["bot"]),
            "paused"
        ));
    }
}
