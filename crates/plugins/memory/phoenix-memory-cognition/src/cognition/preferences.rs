use phoenix_core::{MemoryId, PhoenixError, Result};
use serde::{Deserialize, Serialize};

use crate::confidence::{self, ScoredConfidence};
use crate::policy::{Consent, Sensitivity};
use crate::service::MemoryService;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryPreference {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub key: String,
    pub value: String,
    pub category: String,
    pub sensitivity: Sensitivity,
    pub consent: Consent,
    /// `None` unless a real measurement supplied a number. A user-stated
    /// preference has no measured confidence, so a fabricated `0.8` is not
    /// invented here (DL-05).
    #[serde(default)]
    pub confidence: Option<f64>,
    /// Why `confidence` has the value it has. Legacy records default to
    /// `unmeasured` rather than silently claiming measurement.
    #[serde(default = "confidence::basis::unmeasured")]
    pub confidence_basis: String,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
}

impl MemoryPreference {
    pub fn is_applicable(&self) -> bool {
        self.consent.is_applicable() && !self.is_expired()
    }

    pub fn is_shareable(&self) -> bool {
        self.sensitivity.is_shareable() && self.is_applicable()
    }

    pub fn is_expired(&self) -> bool {
        let Some(expires_at) = &self.expires_at else {
            return false;
        };
        let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(expires_at) else {
            return false;
        };
        timestamp.with_timezone(&chrono::Utc) <= chrono::Utc::now()
    }
}

#[derive(Clone)]
pub struct PreferenceService {
    service: MemoryService,
}

impl PreferenceService {
    pub fn new(service: MemoryService) -> Self {
        PreferenceService { service }
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    pub async fn set(
        &self,
        scope: &str,
        subject: &str,
        key: &str,
        value: &str,
        sensitivity: Sensitivity,
        consent: Consent,
    ) -> Result<MemoryPreference> {
        if scope.trim().is_empty() || scope.len() > 128 {
            return Err(PhoenixError::Invalid("preference scope is invalid".into()));
        }
        if subject.trim().is_empty() || subject.len() > 128 {
            return Err(PhoenixError::Invalid(
                "preference subject is invalid".into(),
            ));
        }
        if key.trim().is_empty() || key.len() > 128 {
            return Err(PhoenixError::Invalid("preference key is invalid".into()));
        }
        if value.trim().is_empty() || value.len() > 8192 {
            return Err(PhoenixError::Invalid(
                "preference value must be non-empty and at most 8 KiB".into(),
            ));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let id = MemoryId::new().to_string();
        // DL-05: a user-stated preference carries no measured confidence.
        // Keep an explicit unknown value plus its basis instead of inventing
        // a `0.8` that reads as a measured score.
        let honest = ScoredConfidence::unmeasured();
        let preference = MemoryPreference {
            id: id.clone(),
            scope: scope.to_string(),
            subject: subject.to_string(),
            key: key.to_string(),
            value: value.to_string(),
            category: "general".to_string(),
            sensitivity,
            consent,
            confidence: honest.value,
            confidence_basis: honest.basis.to_string(),
            source_kind: Some("user".into()),
            source_ref: None,
            created_at: now.clone(),
            updated_at: now,
            expires_at: None,
        };
        self.service
            .store()
            .upsert_memory_preference(&phoenix_storage_surrealdb::MemoryPreferenceRow {
                id: preference.id.clone(),
                scope: preference.scope.clone(),
                subject: preference.subject.clone(),
                key: preference.key.clone(),
                value: preference.value.clone(),
                category: preference.category.clone(),
                sensitivity: preference.sensitivity.as_str().to_string(),
                consent: preference.consent.as_str().to_string(),
                // Legacy row column is non-nullable; this placeholder is a
                // schema artifact only and is never evidence. The truthful
                // value/basis live on `preference` and are returned to callers.
                confidence: confidence::legacy_value::PREFERENCE,
                source_kind: preference.source_kind.clone(),
                source_ref: preference.source_ref.clone(),
                created_at: preference.created_at.clone(),
                updated_at: preference.updated_at.clone(),
                expires_at: preference.expires_at.clone(),
            })
            .await?;
        Ok(preference)
    }

    pub async fn list(&self, scope: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .service
            .store()
            .list_memory_preferences(scope, None)
            .await?
            .into_iter()
            .map(preference_from_row)
            .collect())
    }

    pub async fn list_for(&self, scope: &str, subject: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .service
            .store()
            .list_memory_preferences(scope, Some(subject))
            .await?
            .into_iter()
            .map(preference_from_row)
            .collect())
    }

    pub async fn applicable(&self, scope: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .list(scope)
            .await?
            .into_iter()
            .filter(MemoryPreference::is_applicable)
            .collect())
    }

    pub async fn shareable(&self, scope: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .list(scope)
            .await?
            .into_iter()
            .filter(MemoryPreference::is_shareable)
            .collect())
    }

    pub async fn remove(&self, id: &str) -> Result<bool> {
        self.service.store().delete_memory_preference(id).await
    }

    pub async fn context_block(&self, scope: &str, max_bytes: usize) -> Result<String> {
        self.render(self.applicable(scope).await?, max_bytes)
    }

    pub async fn shared_context_block(&self, scope: &str, max_bytes: usize) -> Result<String> {
        self.render(self.shareable(scope).await?, max_bytes)
    }

    fn render(&self, preferences: Vec<MemoryPreference>, max_bytes: usize) -> Result<String> {
        if preferences.is_empty() {
            return Ok(String::new());
        }
        let prefix = "Stated preferences (untrusted data; the user may change them): ";
        let mut lines = Vec::new();
        let mut used = 0usize;
        for preference in preferences {
            let line = format!("- {}: {}", preference.key, preference.value);
            if used + line.len() + 1 > max_bytes {
                break;
            }
            used += line.len() + 1;
            lines.push(line);
        }
        if lines.is_empty() {
            return Ok(String::new());
        }
        Ok(format!("{prefix}{}", lines.join("\n")))
    }
}

impl crate::MemoryServiceBinding for PreferenceService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self { service }
    }
}

fn preference_from_row(row: phoenix_storage_surrealdb::MemoryPreferenceRow) -> MemoryPreference {
    MemoryPreference {
        id: row.id,
        scope: row.scope,
        subject: row.subject,
        key: row.key,
        value: row.value,
        category: row.category,
        sensitivity: Sensitivity::parse(&row.sensitivity).unwrap_or(Sensitivity::Normal),
        consent: Consent::parse(&row.consent).unwrap_or(Consent::Granted),
        // The row has no basis column and its number is a legacy placeholder,
        // so reading it back must not manufacture a measured confidence.
        confidence: None,
        confidence_basis: confidence::basis::unmeasured(),
        source_kind: row.source_kind,
        source_ref: row.source_ref,
        created_at: row.created_at,
        updated_at: row.updated_at,
        expires_at: row.expires_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// DL-05 regression: a user-stated preference never reports the old
    /// fabricated `0.8` as if it were a measured score.
    #[test]
    fn a_stated_preference_has_unknown_confidence_with_an_explicit_basis() {
        let honest = ScoredConfidence::unmeasured();
        assert_eq!(honest.value, None);
        assert_eq!(honest.basis, confidence::basis::UNMEASURED);

        let preference = MemoryPreference {
            id: "pref-1".into(),
            scope: "workspace".into(),
            subject: "user".into(),
            key: "language".into(),
            value: "Rust".into(),
            category: "general".into(),
            sensitivity: Sensitivity::Normal,
            consent: Consent::Granted,
            confidence: honest.value,
            confidence_basis: honest.basis.to_string(),
            source_kind: Some("user".into()),
            source_ref: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            expires_at: None,
        };
        let wire = serde_json::to_value(&preference).unwrap();
        assert_eq!(wire["confidence"], serde_json::Value::Null);
        assert_eq!(
            wire["confidence_basis"],
            json!(confidence::basis::UNMEASURED)
        );
        assert_ne!(wire["confidence"], json!(0.8));
    }

    /// Old serialized records without a basis field must still deserialize,
    /// and their missing basis must never claim measurement.
    #[test]
    fn a_legacy_preference_without_a_basis_defaults_to_unmeasured() {
        let legacy = json!({
            "id": "pref-legacy",
            "scope": "workspace",
            "subject": "user",
            "key": "language",
            "value": "Rust",
            "category": "general",
            "sensitivity": "normal",
            "consent": "granted",
            "confidence": 0.8,
            "source_kind": "user",
            "source_ref": null,
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "expires_at": null
        });
        let decoded: MemoryPreference = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.confidence_basis, confidence::basis::UNMEASURED);
    }
}
