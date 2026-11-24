use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{AgentModel, CognitionResult, OwnerScope};

pub struct Interaction<'a> {
    pub ok: bool,
    pub skill_tag: Option<&'a str>,
    pub note: Option<&'a str>,
}

const TRUST_PREVIOUS_WEIGHT: f64 = 0.8;

fn trust_signal(ok: bool) -> f64 {
    if ok {
        1.0
    } else {
        0.0
    }
}

pub async fn record(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject_agent: &str,
    observer_agent: &str,
    interaction: &Interaction<'_>,
) -> CognitionResult<AgentModel> {
    let mut model = repo
        .upsert_agent_model(owner, subject_agent, observer_agent)
        .await?;
    model.trust = (model.trust * TRUST_PREVIOUS_WEIGHT
        + trust_signal(interaction.ok) * (1.0 - TRUST_PREVIOUS_WEIGHT))
        .clamp(0.0, 1.0);
    if let Some(tag) = interaction.skill_tag {
        let tag = tag.trim().to_lowercase();
        if !tag.is_empty() && !model.skill_tags.iter().any(|existing| existing == &tag) {
            model.skill_tags.push(tag);
            let excess = model.skill_tags.len().saturating_sub(6);
            model.skill_tags.drain(0..excess);
        }
    }
    let mut ledger = model
        .reliability_events
        .as_array()
        .cloned()
        .unwrap_or_default();
    ledger.push(serde_json::json!({
        "ok": interaction.ok,
        "at": chrono::Utc::now().to_rfc3339(),
        "note": interaction.note,
    }));
    let excess = ledger.len().saturating_sub(32);
    ledger.drain(0..excess);
    model.reliability_events = serde_json::Value::Array(ledger);
    model.collaboration_count += 1;
    repo.save_agent_model(owner, &model).await?;
    Ok(model)
}

pub async fn model_of(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    subject_agent: &str,
    observer_agent: &str,
) -> CognitionResult<AgentModel> {
    repo.upsert_agent_model(owner, subject_agent, observer_agent)
        .await
}

pub async fn routing_table(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    observer_agent: &str,
    limit: usize,
) -> CognitionResult<Vec<AgentModel>> {
    repo.list_agent_models(owner, observer_agent, limit as u32)
        .await
}

pub fn render(models: &[AgentModel], budget_bytes: usize) -> String {
    let mut out = String::new();
    for model in models {
        let tags = if model.skill_tags.is_empty() {
            String::new()
        } else {
            format!("; skills: {}", model.skill_tags.join(", "))
        };
        let line = format!(
            "- {} (trust {:.2}, {} collaborations{})\n",
            model.subject_agent, model.trust, model.collaboration_count, tags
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

    #[test]
    fn trust_moves_toward_the_outcome_not_to_it() {
        let after_one =
            0.5 * TRUST_PREVIOUS_WEIGHT + trust_signal(true) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_one - 0.6).abs() < 1e-9);
        let after_two =
            after_one * TRUST_PREVIOUS_WEIGHT + trust_signal(true) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_two - 0.68).abs() < 1e-9);
    }

    #[test]
    fn failures_pull_trust_down_symmetrically() {
        let after_one =
            0.5 * TRUST_PREVIOUS_WEIGHT + trust_signal(false) * (1.0 - TRUST_PREVIOUS_WEIGHT);
        assert!((after_one - 0.4).abs() < 1e-9);
    }

    #[test]
    fn render_shows_trust_counts_and_skills() {
        let model = AgentModel {
            subject_agent: "bot-db".into(),
            observer_agent: "bot-main".into(),
            trust: 0.72,
            skill_tags: vec!["surrealdb".into(), "migrations".into()],
            reliability_events: serde_json::Value::Array(Vec::new()),
            collaboration_count: 9,
            updated_at: "2026-01-01T00:00:00Z".into(),
            notes: None,
        };
        let text = render(&[model], 4096);
        assert!(
            text.contains("- bot-db (trust 0.72, 9 collaborations; skills: surrealdb, migrations)")
        );
    }

    #[test]
    fn render_fits_the_budget() {
        let models: Vec<AgentModel> = (0..20)
            .map(|i| AgentModel {
                subject_agent: format!("agent-{i}"),
                observer_agent: "observer".into(),
                trust: 0.5,
                skill_tags: vec![],
                reliability_events: serde_json::Value::Array(Vec::new()),
                collaboration_count: i,
                updated_at: String::new(),
                notes: None,
            })
            .collect();
        let text = render(&models, 200);
        assert!(text.len() <= 200);
    }
}
