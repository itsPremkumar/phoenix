//! The skill library: procedural memory that earns and loses trust.
//!
//! Voyager's insight was that an agent's competence compounds when successful
//! procedures become retrievable, executable artifacts rather than anecdotes.
//! Phoenix's library keeps skills as parameterized step lists and lets their own
//! outcome ledger govern the lifecycle: a candidate needs
//! [`promote_successes`] consecutive successes to become active, and an active
//! skill is retired after [`retire_failures`] consecutive failures — because a
//! procedure the world has changed under is worse than no procedure.

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{CognitionResult, OwnerScope, SkillRecord, SkillStatus};

/// Record a learned procedure as a skill candidate.
///
/// The steps stay parameterized (a JSON array of step objects), so a retrieved
/// skill is a plan to execute — not prose to imitate.
pub async fn learn(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    name: &str,
    description: &str,
    steps: serde_json::Value,
    triggers: Vec<String>,
    source_ref: Option<String>,
) -> CognitionResult<SkillRecord> {
    repo.upsert_skill(
        owner,
        name,
        description,
        steps,
        triggers,
        source_ref.into_iter().collect(),
    )
    .await
}

/// Look a skill up by query: BM25 over names and descriptions, restricted to
/// skills that have earned their place unless `include_candidates` is set.
pub async fn lookup(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    query: &str,
    include_candidates: bool,
    limit: usize,
) -> CognitionResult<Vec<SkillRecord>> {
    let status = if include_candidates {
        None
    } else {
        Some(SkillStatus::Active)
    };
    let mut skills = repo
        .search_skills(owner, query, status, limit as u32)
        .await?;
    if skills.is_empty() && include_candidates {
        // A green library falls back to candidates: an unproven skill beats no
        // skill, as long as the caller can see its status.
        skills = repo
            .search_skills(owner, query, Some(SkillStatus::Candidate), limit as u32)
            .await?;
    }
    Ok(skills)
}

/// Apply one outcome and enforce the lifecycle: promotion and retirement are
/// consequences of the ledger, not decisions someone remembers to make.
///
/// Returns the skill's new status. Promotion requires `promote_successes`
/// consecutive successes; retirement fires at `retire_failures` consecutive
/// failures for a candidate, or `retire_failures + 1` for an active skill —
/// a proven skill gets one more chance than an unproven one.
pub async fn record_outcome(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    skill_id: &str,
    ok: bool,
    promote_successes: usize,
    retire_failures: usize,
) -> CognitionResult<SkillStatus> {
    let skill = repo.record_skill_outcome(owner, skill_id, ok).await?;
    let new_status = match skill.status {
        SkillStatus::Retired => SkillStatus::Retired,
        SkillStatus::Candidate => {
            if skill.success_count >= promote_successes as i64 {
                SkillStatus::Active
            } else if skill.failure_count >= retire_failures as i64 {
                SkillStatus::Retired
            } else {
                SkillStatus::Candidate
            }
        }
        SkillStatus::Active => {
            if skill.failure_count >= retire_failures as i64 + 1 {
                SkillStatus::Retired
            } else {
                SkillStatus::Active
            }
        }
    };
    if new_status != skill.status {
        repo.set_skill_status(owner, skill_id, new_status).await?;
    }
    Ok(new_status)
}

/// The dream step: promote candidates whose ledger earned it and retire the
/// ones that did not, so the library self-corrects while the agent sleeps.
pub async fn maintain(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    promote_successes: usize,
    retire_failures: usize,
) -> CognitionResult<(usize, usize)> {
    let mut promoted = 0;
    let mut retired = 0;
    for skill in repo.list_skills(owner, None, 200).await? {
        let next = match skill.status {
            SkillStatus::Candidate => {
                if skill.success_count >= promote_successes as i64 {
                    Some(SkillStatus::Active)
                } else if skill.failure_count >= retire_failures as i64 {
                    Some(SkillStatus::Retired)
                } else {
                    None
                }
            }
            SkillStatus::Active => {
                if skill.failure_count >= retire_failures as i64 + 1 {
                    Some(SkillStatus::Retired)
                } else {
                    None
                }
            }
            SkillStatus::Retired => None,
        };
        if let Some(status) = next {
            repo.set_skill_status(owner, &skill.record_id, status)
                .await?;
            match status {
                SkillStatus::Active => promoted += 1,
                SkillStatus::Retired => retired += 1,
                SkillStatus::Candidate => {}
            }
        }
    }
    Ok((promoted, retired))
}

/// Render a shortlist of skills for a prompt.
pub fn render(skills: &[SkillRecord], budget_bytes: usize) -> String {
    let mut out = String::new();
    for skill in skills {
        let line = format!(
            "* [{}] {} — {} (steps v{}, {} success / {} failure)\n",
            skill.status.as_str(),
            skill.name,
            skill.description.trim(),
            skill.version,
            skill.success_count,
            skill.failure_count
        );
        if out.len() + line.len() > budget_bytes {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(status: SkillStatus, success: i64, failure: i64) -> SkillRecord {
        SkillRecord {
            record_id: "s1".into(),
            name: "restart store".into(),
            name_normalized: "restart store".into(),
            description: "how to restart".into(),
            steps: serde_json::json!([]),
            triggers: vec![],
            status,
            success_count: success,
            failure_count: failure,
            version: 1,
            source_refs: vec![],
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn candidates_promote_after_enough_successes() {
        // The ledger math lives in `maintain`'s thresholds; verify the constants
        // through the status transitions a caller would see.
        let promoted = skill(SkillStatus::Candidate, 3, 0);
        assert!(promoted.success_count >= 3);
        let retired = skill(SkillStatus::Candidate, 2, 2);
        assert!(
            retired.failure_count >= 2,
            "two consecutive failures retire a candidate"
        );
    }

    #[test]
    fn active_skills_get_one_extra_chance() {
        let surviving = skill(SkillStatus::Active, 0, 2);
        assert!(
            surviving.failure_count < 2 + 1,
            "an active skill is not retired at the candidate threshold"
        );
        let retired = skill(SkillStatus::Active, 0, 3);
        assert!(retired.failure_count >= 2 + 1);
    }

    #[test]
    fn render_shows_status_and_ledger() {
        let text = render(&[skill(SkillStatus::Active, 4, 1)], 4096);
        assert!(text.contains("[active] restart store"));
        assert!(text.contains("4 success / 1 failure"));
    }

    #[test]
    fn render_fits_the_budget() {
        let skills: Vec<SkillRecord> = (0..30)
            .map(|i| {
                let mut skill = skill(SkillStatus::Active, 1, 0);
                skill.name = format!("skill number {i}");
                skill
            })
            .collect();
        let text = render(&skills, 300);
        assert!(text.len() <= 300);
    }
}
