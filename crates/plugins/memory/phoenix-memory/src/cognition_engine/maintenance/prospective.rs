//! The prospective cue engine: memory of the future.
//!
//! Prospective memory is remembering to act when the moment comes — "when the
//! release ships, tell the user" is a memory about an intention, not a fact. The
//! store side already exists (`memory_prospective`); this module is the firing
//! side: every turn, each pending intention's trigger is checked against the clock
//! and the turn's text, and a fire is logged once, with a cooldown, so a keyword
//! that appears in every step of a long task does not nag the agent on all of them.

use surrealdb::types::SurrealValue;

use crate::cognition_engine::repo::CognitionRepo;
use crate::cognition_engine::types::{
    CognitionError, CognitionResult, CueHit, CueKind, OwnerScope,
};

/// A prospective trigger: keywords to watch for, and an optional due time.
#[derive(Debug, Clone, Default)]
pub struct Trigger {
    /// Lowercased keywords; any one of them can fire the intention.
    pub keywords: Vec<String>,
    /// When the intention is due, RFC 3339.
    pub due_at: Option<String>,
}

/// Parse a trigger from its stored JSON. Anything unreadable is an empty trigger —
/// a malformed cue must disable firing, never crash the turn.
pub fn parse_trigger(json: &str) -> Trigger {
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(_) => return Trigger::default(),
    };
    let keywords = value
        .get("keywords")
        .and_then(|keywords| keywords.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.to_lowercase())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let due_at = value
        .get("due_at")
        .and_then(|due| due.as_str())
        .map(|due| due.to_string());
    Trigger { keywords, due_at }
}

/// Whether any keyword appears in the text; returns the keyword and its byte offset.
fn keyword_matches(text: &str, keywords: &[String]) -> Option<(String, usize)> {
    let lower = text.to_lowercase();
    keywords
        .iter()
        .filter_map(|keyword| lower.find(keyword.as_str()).map(|at| (keyword.clone(), at)))
        .min_by_key(|(_, at)| *at)
}

/// What the cue engine did this turn.
#[derive(Debug, Clone, Default)]
pub struct CueEngineReport {
    /// How many pending intentions were considered.
    pub scanned: usize,
    /// The cues that fired.
    pub fired: Vec<CueHit>,
}

/// Check every pending intention and fire the cues that are due.
///
/// Firing logs the hit; it deliberately does not complete the intention. The agent
/// decides whether the moment really arrived — a cue is a tap on the shoulder, not
/// an action.
pub async fn fire_due(
    repo: &CognitionRepo,
    owner: &OwnerScope,
    now: chrono::DateTime<chrono::Utc>,
    turn_text: &str,
    cooldown_seconds: i64,
) -> CognitionResult<CueEngineReport> {
    #[derive(SurrealValue, serde::Deserialize)]
    struct Row {
        record_id: String,
        #[allow(dead_code)]
        intent: String,
        trigger: String,
        due_at: Option<surrealdb::types::Datetime>,
    }
    let rows: Vec<Row> = repo
        .engine()
        .query_with(
            "SELECT record_id, intent, trigger, due_at FROM memory_prospective \
             WHERE owner_id = $owner AND scope = $scope AND state = 'pending';",
            vec![
                (
                    "owner",
                    phoenix_storage_surrealdb::engine::value(owner.owner_id.clone()),
                ),
                (
                    "scope",
                    phoenix_storage_surrealdb::engine::value(owner.scope.clone()),
                ),
            ],
        )
        .await
        .map_err(|error| CognitionError::Storage(error.to_string()))?;
    let mut report = CueEngineReport {
        scanned: rows.len(),
        fired: Vec::new(),
    };
    for row in rows {
        let trigger = parse_trigger(&row.trigger);
        let (cue, kind, snippet) = if let Some(due) = trigger.due_at.as_deref() {
            match chrono::DateTime::parse_from_rfc3339(due) {
                Ok(due) if now >= due.with_timezone(&chrono::Utc) => {
                    (due.to_string(), CueKind::Time, None)
                }
                _ => continue,
            }
        } else if let Some((keyword, at)) = keyword_matches(turn_text, &trigger.keywords) {
            // The offset came from the lowercased text, which can shift byte
            // boundaries for some scripts; `get` yields None instead of panicking.
            let window = turn_text
                .get(at.saturating_sub(30)..(at + 90).min(turn_text.len()))
                .unwrap_or("");
            (keyword, CueKind::Keyword, Some(window.to_string()))
        } else {
            continue;
        };
        if repo
            .has_recent_cue_hit(owner, &row.record_id, cooldown_seconds)
            .await?
        {
            continue;
        }
        let hit = CueHit {
            prospective_id: row.record_id.clone(),
            cue,
            cue_kind: kind,
            context_snippet: snippet,
        };
        repo.log_cue_hit(owner, &hit).await?;
        report.fired.push(hit);
    }
    Ok(report)
}

/// Render fired cues for a prompt.
pub fn render(hits: &[CueHit]) -> String {
    hits.iter()
        .map(|hit| {
            format!(
                "* prospective {} fired on {} cue '{}'",
                hit.prospective_id,
                hit.cue_kind.as_str(),
                hit.cue
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_trigger_reads_keywords_and_due_at() {
        let trigger =
            parse_trigger(r#"{"keywords": ["Release", "ship"], "due_at": "2026-01-02T03:04:05Z"}"#);
        assert_eq!(trigger.keywords, vec!["release", "ship"]);
        assert_eq!(trigger.due_at.as_deref(), Some("2026-01-02T03:04:05Z"));
    }

    #[test]
    fn parse_trigger_is_tolerant_of_garbage() {
        let trigger = parse_trigger("not json at all");
        assert!(trigger.keywords.is_empty());
        assert!(trigger.due_at.is_none());
        let trigger = parse_trigger("{}");
        assert!(trigger.keywords.is_empty());
    }

    #[test]
    fn keyword_matches_finds_the_earliest_match_case_insensitively() {
        let (keyword, at) = keyword_matches(
            "The Release notes mention SHIP day",
            &["ship".to_string(), "release".to_string()],
        )
        .expect("a match");
        assert_eq!(keyword, "release");
        assert_eq!(at, 4);
    }

    #[test]
    fn keyword_matches_returns_none_without_a_hit() {
        assert!(keyword_matches("nothing here", &["ship".to_string()]).is_none());
        assert!(keyword_matches("ship here", &[]).is_none());
    }

    #[test]
    fn render_names_the_intention_and_the_cue() {
        let hits = vec![CueHit {
            prospective_id: "p1".into(),
            cue: "release".into(),
            cue_kind: CueKind::Keyword,
            context_snippet: None,
        }];
        let text = render(&hits);
        assert_eq!(text, "* prospective p1 fired on keyword cue 'release'");
    }
}
