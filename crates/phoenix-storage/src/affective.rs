//! Affective memory and scenario memory.
//!
//! * **Affective memory** records the mood a scope was in when something happened: how
//!   positive or negative the exchange was, how strongly, and why. It is an observation
//!   with its provenance, not a judgement about the person.
//! * **Scenario memory** records a situation the system has seen before and the response
//!   that worked. It is recalled by the words of the situation, so the recall is
//!   deterministic and a scenario is never retrieved because a model felt like it.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{Row, params};

/// One mood observation.
#[derive(Debug, Clone, PartialEq)]
pub struct AffectiveRow {
    /// The observation's identifier.
    pub id: String,
    /// The scope the observation belongs to.
    pub scope: String,
    /// The mood: `positive`, `neutral` or `negative`.
    pub mood: String,
    /// How strongly the mood was felt, between zero and one.
    pub intensity: f64,
    /// Why the mood was recorded.
    pub reason: Option<String>,
    /// Where the observation came from.
    pub source_kind: Option<String>,
    /// When it was recorded.
    pub created_at: String,
}

/// One remembered scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct ScenarioRow {
    /// The scenario's identifier.
    pub id: String,
    /// The scope the scenario belongs to.
    pub scope: String,
    /// The situation.
    pub situation: String,
    /// The response that worked.
    pub response: String,
    /// What the response achieved.
    pub outcome: Option<String>,
    /// How often the scenario was recalled.
    pub hits: i64,
    /// When it was recorded.
    pub created_at: String,
    /// When it was last changed.
    pub updated_at: Option<String>,
}

const AFFECTIVE_COLUMNS: &str = "id, scope, mood, intensity, reason, source_kind, created_at";
const SCENARIO_COLUMNS: &str =
    "id, scope, situation, response, outcome, hits, created_at, updated_at";

/// The words that carry no meaning when a scenario is recalled.
const COMMON_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "was", "were", "has", "have", "are",
    "not", "but", "you", "your", "our", "its", "into", "when", "then", "than", "also", "can",
    "will", "would", "should", "could", "been", "being", "does", "did", "any", "all", "some",
    "there", "their", "them", "they", "what", "which", "while", "about", "over", "under",
];

fn affective_row(row: &Row<'_>) -> rusqlite::Result<AffectiveRow> {
    Ok(AffectiveRow {
        id: row.get(0)?,
        scope: row.get(1)?,
        mood: row.get(2)?,
        intensity: row.get(3)?,
        reason: row.get(4)?,
        source_kind: row.get(5)?,
        created_at: row.get(6)?,
    })
}

fn scenario_row(row: &Row<'_>) -> rusqlite::Result<ScenarioRow> {
    Ok(ScenarioRow {
        id: row.get(0)?,
        scope: row.get(1)?,
        situation: row.get(2)?,
        response: row.get(3)?,
        outcome: row.get(4)?,
        hits: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

impl crate::Store {
    /// Record a mood.
    pub async fn record_affective(
        &self,
        scope: &str,
        mood: &str,
        intensity: f64,
        reason: Option<&str>,
        source_kind: Option<&str>,
    ) -> Result<AffectiveRow> {
        let scope = scope.trim();
        if scope.is_empty() || scope.len() > 128 {
            return Err(PhoenixError::Invalid(
                "a mood needs a scope of at most 128 bytes".into(),
            ));
        }
        let mood = mood.trim();
        if !["positive", "neutral", "negative"].contains(&mood) {
            return Err(PhoenixError::Invalid(format!(
                "unknown mood `{mood}`; expected positive, neutral or negative"
            )));
        }
        if !intensity.is_finite() || !(0.0..=1.0).contains(&intensity) {
            return Err(PhoenixError::Invalid(
                "a mood's intensity must be a finite value in [0, 1]".into(),
            ));
        }
        if reason.is_some_and(|value| value.len() > 2_048) {
            return Err(PhoenixError::Invalid(
                "a mood's reason must be at most 2048 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let scope = scope.to_string();
        let mood = mood.to_string();
        let reason = reason.map(|value| value.to_string());
        let source_kind = source_kind.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_scope = scope.clone();
        let stored_mood = mood.clone();
        let stored_reason = reason.clone();
        let stored_source_kind = source_kind.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_affective (id, scope, mood, intensity, reason, source_kind, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                        params![stored_id, stored_scope, stored_mood, intensity, stored_reason, stored_source_kind, stored_created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(AffectiveRow {
            id,
            scope,
            mood,
            intensity,
            reason,
            source_kind,
            created_at,
        })
    }

    /// The moods of a scope, newest first.
    pub async fn list_affective(&self, scope: &str, limit: usize) -> Result<Vec<AffectiveRow>> {
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AFFECTIVE_COLUMNS} FROM memory_affective WHERE scope = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![scope, limit.clamp(1, 500) as i64], affective_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The mean mood of a scope.
    ///
    /// The mean is reported with the number of observations behind it, so a mood derived
    /// from one exchange is not read as a trend.
    pub async fn mean_mood(&self, scope: &str) -> Result<(f64, usize)> {
        let observations = self.list_affective(scope, 500).await?;
        if observations.is_empty() {
            return Ok((0.0, 0));
        }
        let total: f64 = observations
            .iter()
            .map(|observation| match observation.mood.as_str() {
                "positive" => observation.intensity,
                "negative" => -observation.intensity,
                _ => 0.0,
            })
            .sum();
        Ok((total / observations.len() as f64, observations.len()))
    }

    /// Remember a situation and the response that worked.
    pub async fn insert_scenario(
        &self,
        scope: &str,
        situation: &str,
        response: &str,
        outcome: Option<&str>,
    ) -> Result<ScenarioRow> {
        let scope = scope.trim();
        if scope.is_empty() || scope.len() > 128 {
            return Err(PhoenixError::Invalid(
                "a scenario needs a scope of at most 128 bytes".into(),
            ));
        }
        let situation = situation.trim();
        let response = response.trim();
        if situation.is_empty() || situation.len() > 8_192 {
            return Err(PhoenixError::Invalid(
                "a scenario needs a situation of at most 8192 bytes".into(),
            ));
        }
        if response.is_empty() || response.len() > 8_192 {
            return Err(PhoenixError::Invalid(
                "a scenario needs a response of at most 8192 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let scope = scope.to_string();
        let situation = situation.to_string();
        let response = response.to_string();
        let outcome = outcome.map(|value| value.to_string());
        let pool = self.pool.clone();
        let stored_id = id.clone();
        let stored_created_at = created_at.clone();
        let stored_scope = scope.clone();
        let stored_situation = situation.clone();
        let stored_response = response.clone();
        let stored_outcome = outcome.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO memory_scenarios (id, scope, situation, response, outcome, hits, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
                        params![stored_id, stored_scope, stored_situation, stored_response, stored_outcome, stored_created_at],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ScenarioRow {
            id,
            scope,
            situation,
            response,
            outcome,
            hits: 0,
            created_at,
            updated_at: None,
        })
    }

    /// Recall the scenarios whose situation matches a text.
    ///
    /// The recall is by the words of the situation, so the same text always recalls the
    /// same scenarios. The common words are left out: a scenario that shares only "the"
    /// with the query has not been recalled.
    pub async fn recall_scenarios(
        &self,
        scope: &str,
        text: &str,
        limit: usize,
    ) -> Result<Vec<ScenarioRow>> {
        let scenarios = self.list_scenarios(scope, 500).await?;
        let words: Vec<String> = text
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| word.len() > 2 && !COMMON_WORDS.contains(&word.to_lowercase().as_str()))
            .map(|word| word.to_lowercase())
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut scored: Vec<(usize, ScenarioRow)> = scenarios
            .into_iter()
            .map(|scenario| {
                let lowered =
                    format!("{} {}", scenario.situation, scenario.response).to_lowercase();
                let mentions = words
                    .iter()
                    .filter(|word| lowered.contains(word.as_str()))
                    .count();
                (mentions, scenario)
            })
            .filter(|(mentions, _)| *mentions > 0)
            .collect();
        scored.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then_with(|| right.1.hits.cmp(&left.1.hits))
                .then_with(|| left.1.id.cmp(&right.1.id))
        });
        scored.truncate(limit.clamp(1, 100));
        let recalled: Vec<ScenarioRow> = scored.into_iter().map(|(_, scenario)| scenario).collect();
        if !recalled.is_empty() {
            self.touch_scenarios(&recalled).await?;
        }
        Ok(recalled)
    }

    /// The scenarios of a scope.
    pub async fn list_scenarios(&self, scope: &str, limit: usize) -> Result<Vec<ScenarioRow>> {
        let pool = self.pool.clone();
        let scope = scope.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {SCENARIO_COLUMNS} FROM memory_scenarios WHERE scope = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![scope, limit.clamp(1, 500) as i64], scenario_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Count a recall against the scenarios that were recalled.
    async fn touch_scenarios(&self, scenarios: &[ScenarioRow]) -> Result<()> {
        let ids: Vec<String> = scenarios
            .iter()
            .map(|scenario| scenario.id.clone())
            .collect();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                for id in &ids {
                    connection
                        .execute(
                            "UPDATE memory_scenarios SET hits = hits + 1, updated_at = datetime('now') WHERE id = ?1",
                            params![id],
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_mood_is_recorded_and_averaged() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("affective.db")).unwrap();
        store
            .record_affective("workspace", "positive", 0.8, Some("the fix landed"), None)
            .await
            .unwrap();
        store
            .record_affective("workspace", "negative", 0.4, Some("the test failed"), None)
            .await
            .unwrap();
        let (mean, count) = store.mean_mood("workspace").await.unwrap();
        assert_eq!(count, 2);
        assert!((mean - 0.2).abs() < f64::EPSILON);
    }

    #[tokio::test]
    async fn a_scenario_is_recalled_by_what_it_names() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("scenarios.db")).unwrap();
        store
            .insert_scenario(
                "workspace",
                "the parser fails on an empty file",
                "read the file before parsing it",
                Some("fixed"),
            )
            .await
            .unwrap();
        store
            .insert_scenario(
                "workspace",
                "the build is slow",
                "use the release profile",
                None,
            )
            .await
            .unwrap();
        let recalled = store
            .recall_scenarios("workspace", "the parser fails again", 5)
            .await
            .unwrap();
        assert_eq!(recalled.len(), 1);
        assert!(recalled[0].situation.contains("parser"));
        // A recall counts against the scenario.
        let again = store
            .recall_scenarios("workspace", "the parser fails again", 5)
            .await
            .unwrap();
        assert_eq!(again[0].hits, 1);
    }

    #[tokio::test]
    async fn an_unknown_mood_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("affective.db")).unwrap();
        assert!(
            store
                .record_affective("workspace", "exhausted", 0.5, None, None)
                .await
                .is_err()
        );
    }
}
