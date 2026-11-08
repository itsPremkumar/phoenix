//! Distilled profiles: the standing summary of a subject.
//!
//! A profile is what Letta calls core memory and what a dossier is to a person: the
//! short, always-fresh summary of one subject — a user, an agent, a bot, a project —
//! built from the facts the graph has accumulated. Facts append (deduplicated);
//! the summary is re-distilled by dreaming, by a model when one is configured and
//! by an extractive fallback when one is not, so a profile is never blocked on an
//! API being reachable.

use crate::cognition_engine::graph::CognitionLlm;
use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionResult, OwnerScope, ProfileFact, ProfileKind, ProfileRecord,
};

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Append one fact, distilled from free text, to a subject's profile.
///
/// The fact is deduplicated on its text, so re-ingesting the same episode does not
/// stack the same sentence twice.
pub async fn distill_from_text(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject: &str,
    kind: ProfileKind,
    text: &str,
    source_ref: Option<String>,
) -> CognitionResult<ProfileRecord> {
    let fact = ProfileFact {
        text: text.trim().to_string(),
        source_ref,
        confidence: 0.6,
        observed_at: now_rfc3339(),
    };
    distill_from_facts(repo, owner, subject, kind, vec![fact]).await
}

/// Append facts (deduplicated) to a subject's profile.
pub async fn distill_from_facts(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject: &str,
    kind: ProfileKind,
    facts: Vec<ProfileFact>,
) -> CognitionResult<ProfileRecord> {
    let mut profile = repo.upsert_profile(owner, subject, kind).await?;
    for fact in facts {
        if fact.text.is_empty()
            || profile
                .facts
                .iter()
                .any(|existing| existing.text == fact.text)
        {
            continue;
        }
        profile.source_refs.extend(fact.source_ref.clone());
        profile.facts.push(fact);
    }
    profile.source_refs.sort();
    profile.source_refs.dedup();
    repo.save_profile(owner, &profile).await?;
    Ok(profile)
}

/// Re-distill a subject's summary.
///
/// With a model: a standing summary in the model's own words, capped at sixty
/// words. Without one: the first fact stands in, with a count of what else is
/// known. Both are honest — the fallback says what it is.
pub async fn summarize(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject: &str,
    kind: ProfileKind,
    llm: Option<&dyn CognitionLlm>,
) -> CognitionResult<ProfileRecord> {
    let mut profile = repo.upsert_profile(owner, subject, kind).await?;
    if profile.facts.is_empty() {
        return Ok(profile);
    }
    let summary = match llm {
        Some(llm) if profile.facts.len() >= 3 => {
            let system = "You distill a dossier into a standing summary. \
                          Reply with at most 60 words, third person, no preamble, no list.";
            let user = profile
                .facts
                .iter()
                .map(|fact| format!("- {}", fact.text))
                .collect::<Vec<_>>()
                .join("\n");
            match llm.complete(system, &user).await {
                Ok(answer) => answer.trim().to_string(),
                Err(_) => extractive_summary(&profile),
            }
        }
        _ => extractive_summary(&profile),
    };
    if !summary.is_empty() {
        profile.summary = summary;
        repo.save_profile(owner, &profile).await?;
    }
    Ok(profile)
}

fn extractive_summary(profile: &ProfileRecord) -> String {
    let head = profile
        .facts
        .first()
        .map(|fact| fact.text.clone())
        .unwrap_or_default();
    if profile.facts.len() > 1 {
        format!("{head} (+{} more facts)", profile.facts.len() - 1)
    } else {
        head
    }
}

/// Load a subject's profile, creating an empty one when absent.
pub async fn load(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject: &str,
    kind: ProfileKind,
) -> CognitionResult<ProfileRecord> {
    repo.upsert_profile(owner, subject, kind).await
}

/// Render profiles for a prompt: one block per subject, budget-trimmed.
pub fn render(profiles: &[ProfileRecord], budget_bytes: usize) -> String {
    let mut out = String::new();
    for profile in profiles {
        let block_start = out.len();
        let mut block = format!("## {} ({})\n", profile.subject, profile.kind.as_str());
        if !profile.summary.trim().is_empty() {
            block.push_str(profile.summary.trim());
            block.push('\n');
        }
        for fact in &profile.facts {
            block.push_str(&format!("- {}\n", fact.text.trim()));
        }
        if out.len() + block.len() > budget_bytes {
            // A single block larger than the whole budget still renders its head,
            // trimmed on a char boundary, so a subject is never silently absent.
            if block_start == 0 && budget_bytes > 4 {
                let mut end = block.len().min(budget_bytes);
                while !block.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&block[..end]);
            }
            break;
        }
        out.push_str(&block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(text: &str) -> ProfileFact {
        ProfileFact {
            text: text.into(),
            source_ref: None,
            confidence: 0.6,
            observed_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn profile(facts: Vec<ProfileFact>, summary: &str) -> ProfileRecord {
        ProfileRecord {
            record_id: "p".into(),
            subject: "alice".into(),
            kind: ProfileKind::User,
            display_name: None,
            summary: summary.into(),
            facts,
            version: 1,
            source_refs: Vec::new(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn extractive_summary_counts_the_rest() {
        let text = extractive_summary(&profile(vec![fact("a"), fact("b"), fact("c")], ""));
        assert_eq!(text, "a (+2 more facts)");
        assert_eq!(extractive_summary(&profile(vec![fact("only")], "")), "only");
    }

    #[test]
    fn render_shows_subject_kind_summary_and_facts() {
        let record = profile(vec![fact("prefers tabs")], "A careful engineer.");
        let text = render(&[record], 4096);
        assert!(text.contains("## alice (user)"));
        assert!(text.contains("A careful engineer."));
        assert!(text.contains("- prefers tabs"));
    }

    #[test]
    fn render_trims_to_the_budget() {
        let long: Vec<ProfileFact> = (0..50).map(|i| fact(&format!("fact number {i}"))).collect();
        let text = render(&[profile(long, "")], 200);
        assert!(text.len() <= 200, "got {} bytes", text.len());
    }
}
