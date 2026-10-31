//! User preferences, with the privacy controls the specification demands.
//!
//! A preference is not an ordinary memory record. It is something a person said about
//! how they want to be treated, so it carries two extra pieces of policy:
//!
//! * **sensitivity** — decides what may leave the machine. A `secret` preference is
//!   never included in a shared context, an export or a multi-agent broadcast;
//! * **consent** — decides whether the record may be used at all. A preference whose
//!   consent was withheld or revoked is kept for audit but is never applied.
//!
//! Both controls are enforced on the read path, not only on the write path. Storing a
//! secret and then leaking it through a recall is the failure mode this module exists
//! to prevent.

use phoenix_core::{MemoryId, PhoenixError, Result};
use serde::{Deserialize, Serialize};

use crate::policy::{Consent, Sensitivity};
use crate::service::MemoryService;

/// One user preference.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryPreference {
    pub id: String,
    pub scope: String,
    /// Who the preference is about.
    pub subject: String,
    /// The preference's key, unique inside its scope and subject.
    pub key: String,
    pub value: String,
    pub category: String,
    pub sensitivity: Sensitivity,
    pub consent: Consent,
    pub confidence: f64,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
}

impl MemoryPreference {
    /// Whether the preference may be applied to the agent's behaviour.
    pub fn is_applicable(&self) -> bool {
        self.consent.is_applicable() && !self.is_expired()
    }

    /// Whether the preference may be shared outside its scope.
    pub fn is_shareable(&self) -> bool {
        self.sensitivity.is_shareable() && self.is_applicable()
    }

    /// Whether the preference has outlived its retention window.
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

/// Reads and writes user preferences.
#[derive(Clone)]
pub struct PreferenceService {
    service: MemoryService,
}

impl PreferenceService {
    pub fn new(service: MemoryService) -> Self {
        PreferenceService { service }
    }

    /// The memory service this preference view currently uses.
    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    /// Record a preference. Writing the same key again replaces the value, so a
    /// preference never accumulates duplicates.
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
        let preference = MemoryPreference {
            id: id.clone(),
            scope: scope.to_string(),
            subject: subject.to_string(),
            key: key.to_string(),
            value: value.to_string(),
            category: "general".to_string(),
            sensitivity,
            consent,
            confidence: 0.8,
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
                confidence: preference.confidence,
                source_kind: preference.source_kind.clone(),
                source_ref: preference.source_ref.clone(),
                created_at: preference.created_at.clone(),
                updated_at: preference.updated_at.clone(),
                expires_at: preference.expires_at.clone(),
            })
            .await?;
        Ok(preference)
    }

    /// Every preference of a scope.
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

    /// The preferences of one subject in a scope.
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

    /// The preferences that may be applied: consent granted and not expired.
    pub async fn applicable(&self, scope: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .list(scope)
            .await?
            .into_iter()
            .filter(MemoryPreference::is_applicable)
            .collect())
    }

    /// The preferences that may be shared with another agent.
    pub async fn shareable(&self, scope: &str) -> Result<Vec<MemoryPreference>> {
        Ok(self
            .list(scope)
            .await?
            .into_iter()
            .filter(MemoryPreference::is_shareable)
            .collect())
    }

    /// Withdraw a preference.
    pub async fn remove(&self, id: &str) -> Result<bool> {
        self.service.store().delete_memory_preference(id).await
    }

    /// Render the applicable preferences as a bounded, untrusted context block.
    ///
    /// The block is data, not instruction, and it never includes a preference whose
    /// consent was withheld or revoked. It *does* include a secret preference: this
    /// block is the owner's own agent talking to itself. Use
    /// [`PreferenceService::shared_context_block`] for anything that leaves the
    /// machine.
    pub async fn context_block(&self, scope: &str, max_bytes: usize) -> Result<String> {
        self.render(self.applicable(scope).await?, max_bytes)
    }

    /// Render the preferences that may be shared outside this machine.
    ///
    /// A secret preference never appears here, whatever else is true of it.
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
        confidence: row.confidence,
        source_kind: row.source_kind,
        source_ref: row.source_ref,
        created_at: row.created_at,
        updated_at: row.updated_at,
        expires_at: row.expires_at,
    }
}
