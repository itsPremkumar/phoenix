use crate::companies::CompanyFigureRow;
use crate::{CompanyDoc, CompanyOsRepository, CompanyTickRecord};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use surrealdb::types::{RecordId, SurrealValue};

use super::common::storage_error;
use crate::SurrealEngine;

/// How often one compare-and-swap mutation is re-applied after a concurrent
/// writer changed the document between its read and its write. Each attempt
/// reads the current document again, so the bound only limits how long a
/// continuously written company can keep a mutation waiting.
const COMPANY_DOC_CAS_ATTEMPTS: usize = 8;

#[derive(Debug, Clone, SurrealValue, Deserialize)]
struct CompanyDocumentRecord {
    id: RecordId,
    owner_id: String,
    company_id: String,
    revision: i64,
    updated_at: String,
    payload: String,
}

#[derive(Debug, Clone, SurrealValue, Deserialize)]
struct CompanyTickRecordRow {
    id: RecordId,
    owner_id: String,
    company_id: String,
    tick_id: String,
    started_at: f64,
    payload: String,
}

#[derive(Debug, Clone, SurrealValue, Deserialize)]
struct CompanyFigureRecord {
    id: RecordId,
    owner_id: String,
    company_id: String,
    figure_id: String,
    basis: String,
    recorded_at: String,
    payload: String,
}

#[derive(Clone)]
pub struct SurrealCompanyOsRepository {
    engine: SurrealEngine,
}

impl SurrealCompanyOsRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }

    fn stable_id(parts: &[&str]) -> String {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    async fn company_record(
        &self,
        owner_id: &str,
        company_id: &str,
    ) -> Result<Option<CompanyDocumentRecord>> {
        let rows: Vec<CompanyDocumentRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_company_document WHERE owner_id = $owner_id AND company_id = $company_id LIMIT 1;",
                vec![
                    ("owner_id", crate::engine::value(owner_id.to_owned())),
                    ("company_id", crate::engine::value(company_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next())
    }

    /// Parse one stored row into its document.
    ///
    /// Returns the document and whether its payload had to adopt the indexed
    /// scope (a legacy payload that predates the `owner_id`/`company_id`
    /// fields). A payload that declares a different scope than its index is an
    /// error, and a document from a newer schema is refused.
    fn decode_company_payload(
        record: &CompanyDocumentRecord,
        owner_id: &str,
        company_id: &str,
    ) -> Result<(CompanyDoc, bool)> {
        if record.owner_id != owner_id || record.company_id != company_id || record.revision <= 0 {
            return Err(PhoenixError::Storage(
                "Company OS record index does not match its requested owner and id".into(),
            ));
        }
        let mut document: CompanyDoc =
            serde_json::from_str(&record.payload)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let declared: serde_json::Value =
            serde_json::from_str(&record.payload)
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let owner_repaired = adopt_indexed_scope(
            &declared,
            "owner_id",
            &mut document.owner_id,
            &record.owner_id,
        )?;
        let company_repaired = adopt_indexed_scope(
            &declared,
            "company_id",
            &mut document.company_id,
            &record.company_id,
        )?;
        if document.revision > crate::company_os::COMPANY_STORE_SCHEMA_VERSION {
            return Err(PhoenixError::Storage(format!(
                "company document '{}' was written by a newer schema ({} > {})",
                company_id,
                document.revision,
                crate::company_os::COMPANY_STORE_SCHEMA_VERSION
            )));
        }
        Ok((document, owner_repaired || company_repaired))
    }

    /// Persist a scope repair for a legacy payload.
    ///
    /// The read result is already correct, so a failed write is logged and
    /// does not fail the read; the next read retries the repair. The write is
    /// a compare-and-swap against the exact payload the read saw, so a repair
    /// prepared from a stale read never overwrites a newer document.
    async fn persist_scope_repair(&self, record: &CompanyDocumentRecord, document: &CompanyDoc) {
        let Ok(payload) = serde_json::to_string(document) else {
            tracing::warn!(
                company = %record.company_id,
                "the repaired company document could not be serialized"
            );
            return;
        };
        match self
            .engine
            .query_with::<CompanyDocumentRecord>(
                "UPDATE $id SET payload = $payload WHERE payload = $expected RETURN AFTER;",
                vec![
                    ("id", crate::engine::value(record.id.clone())),
                    ("payload", crate::engine::value(payload)),
                    (
                        "expected",
                        crate::engine::value(record.payload.clone()),
                    ),
                ],
            )
            .await
        {
            Ok(updated) if updated.is_empty() => tracing::warn!(
                company = %record.company_id,
                owner = %record.owner_id,
                "the company document changed while its scope repair was prepared; the repair was skipped and the next read retries it"
            ),
            Ok(_) => tracing::warn!(
                company = %record.company_id,
                owner = %record.owner_id,
                "repaired a company document whose payload predates its indexed scope"
            ),
            Err(error) => tracing::warn!(
                company = %record.company_id,
                %error,
                "the company document scope repair could not be persisted"
            ),
        }
    }

    /// Compare-and-swap one document payload against the row that was read.
    ///
    /// Returns `false` when another writer changed the row after `record` was
    /// read, in which case nothing was written.
    async fn swap_company_document(
        &self,
        record: &CompanyDocumentRecord,
        document: &CompanyDoc,
    ) -> Result<bool> {
        let payload = serde_json::to_string(document)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let now = chrono::Utc::now().to_rfc3339();
        let updated: Vec<CompanyDocumentRecord> = self
            .engine
            .query_with(
                "UPDATE $id SET payload = $payload, revision = $revision, updated_at = $now \
                 WHERE owner_id = $owner_id AND company_id = $company_id AND payload = $expected \
                 RETURN AFTER;",
                vec![
                    ("id", crate::engine::value(record.id.clone())),
                    ("payload", crate::engine::value(payload)),
                    ("revision", crate::engine::value(document.revision as i64)),
                    ("now", crate::engine::value(now)),
                    ("owner_id", crate::engine::value(record.owner_id.clone())),
                    (
                        "company_id",
                        crate::engine::value(record.company_id.clone()),
                    ),
                    (
                        "expected",
                        crate::engine::value(record.payload.clone()),
                    ),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!updated.is_empty())
    }

    /// Atomically read, mutate, and persist one company document.
    ///
    /// The write only applies while the row still holds the payload this
    /// attempt read, so a concurrent writer makes it miss instead of being
    /// overwritten. On a miss `apply` runs again against the fresh document:
    /// it must be a pure function of the document it is given (no external
    /// side effects), because it may run more than once.
    ///
    /// Returns the persisted document and the last value `apply` produced.
    pub async fn mutate_company_doc<T, F>(
        &self,
        owner_id: &str,
        company_id: &str,
        mut apply: F,
    ) -> Result<(CompanyDoc, T)>
    where
        F: FnMut(&mut CompanyDoc) -> Result<T>,
    {
        for _ in 0..COMPANY_DOC_CAS_ATTEMPTS {
            let Some(record) = self.company_record(owner_id, company_id).await? else {
                return Err(PhoenixError::NotFound {
                    entity: "company",
                    id: company_id.to_owned(),
                });
            };
            let (mut document, _) = Self::decode_company_payload(&record, owner_id, company_id)?;
            let outcome = apply(&mut document)?;
            if self.swap_company_document(&record, &document).await? {
                return Ok((document, outcome));
            }
        }
        Err(PhoenixError::Storage(format!(
            "company document '{company_id}' was changed concurrently by another writer \
             {COMPANY_DOC_CAS_ATTEMPTS} times; the mutation was not saved"
        )))
    }
}

/// Adopt the indexed scope for a document field the payload never declared.
///
/// Rows written before `owner_id`/`company_id` existed in the stored JSON
/// payload deserialize those fields from sentinel defaults, and the boot-time
/// owner-scope repair rewrites only the indexed columns. The row index is the
/// authoritative scope: the query filtered on it and table permissions
/// enforce it. A field the payload did declare differently is a real
/// disagreement between the document and its index and remains an error.
fn adopt_indexed_scope(
    declared: &serde_json::Value,
    field: &str,
    stored: &mut String,
    indexed: &str,
) -> Result<bool> {
    if stored == indexed {
        return Ok(false);
    }
    if declared.get(field).is_some() {
        return Err(PhoenixError::Storage(format!(
            "Company OS document scope does not match its indexed owner and id: \
             the payload declares {field} '{}' but the row is indexed as '{indexed}'",
            stored.as_str()
        )));
    }
    *stored = indexed.to_owned();
    Ok(true)
}

#[async_trait]
impl CompanyOsRepository for SurrealCompanyOsRepository {
    async fn get_company_doc(
        &self,
        owner_id: &str,
        company_id: &str,
    ) -> Result<Option<CompanyDoc>> {
        let Some(record) = self.company_record(owner_id, company_id).await? else {
            return Ok(None);
        };
        let (document, repaired) = Self::decode_company_payload(&record, owner_id, company_id)?;
        if repaired {
            self.persist_scope_repair(&record, &document).await;
        }
        Ok(Some(document))
    }

    async fn delete_company_doc(&self, owner_id: &str, company_id: &str) -> Result<bool> {
        #[derive(Deserialize, SurrealValue)]
        struct DeletedRow {
            id: RecordId,
        }
        let rows: Vec<DeletedRow> = self
            .engine
            .query_with(
                "DELETE FROM phoenix_company_document WHERE owner_id = $owner_id AND company_id = $company_id RETURN BEFORE;",
                vec![
                    ("owner_id", crate::engine::value(owner_id.to_owned())),
                    ("company_id", crate::engine::value(company_id.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }

    async fn list_company_ids(&self, owner_id: &str) -> Result<Vec<String>> {
        #[derive(Deserialize, SurrealValue)]
        struct IdRow {
            company_id: String,
        }
        // `created_at` is not a field of the SCHEMAFULL
        // `phoenix_company_document` table, so it is NONE for every row and
        // ordering by it was arbitrary and unstable. `company_id` is a
        // defined, owner-unique (see `phoenix_company_document_owner_company`)
        // and immutable column, so this order is deterministic and keeps
        // callers that take the first id (for example the default company of
        // an overview) pointed at the same company until it is deleted.
        let rows: Vec<IdRow> = self
            .engine
            .query_with(
                "SELECT company_id FROM phoenix_company_document WHERE owner_id = $owner_id ORDER BY company_id ASC;",
                vec![("owner_id", crate::engine::value(owner_id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(|row| row.company_id).collect())
    }

    async fn save_company_doc(&self, document: &CompanyDoc) -> Result<()> {
        let payload = serde_json::to_string(document)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let now = chrono::Utc::now().to_rfc3339();
        let id = RecordId::new(
            "phoenix_company_document",
            Self::stable_id(&[&document.owner_id, &document.company_id]),
        );
        let record = CompanyDocumentRecord {
            id: id.clone(),
            owner_id: document.owner_id.clone(),
            company_id: document.company_id.clone(),
            revision: document.revision as i64,
            updated_at: now,
            payload,
        };
        let _: Option<CompanyDocumentRecord> = self
            .engine
            .db()
            .upsert(id)
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn append_company_tick(&self, owner_id: &str, tick: &CompanyTickRecord) -> Result<()> {
        let payload = serde_json::to_string(tick)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let id = RecordId::new(
            "phoenix_company_tick",
            Self::stable_id(&[owner_id, &tick.company_id, &tick.tick_id]),
        );
        let row = CompanyTickRecordRow {
            id: id.clone(),
            owner_id: owner_id.to_owned(),
            company_id: tick.company_id.clone(),
            tick_id: tick.tick_id.clone(),
            started_at: tick.started_at,
            payload,
        };
        let existing: Vec<CompanyTickRecordRow> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_company_tick WHERE owner_id = $owner_id AND company_id = $company_id AND tick_id = $tick_id LIMIT 1;",
                vec![
                    ("owner_id", crate::engine::value(owner_id.to_owned())),
                    ("company_id", crate::engine::value(tick.company_id.clone())),
                    ("tick_id", crate::engine::value(tick.tick_id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        if let Some(existing) = existing.first() {
            return if existing.payload == row.payload {
                Ok(())
            } else {
                Err(PhoenixError::Invalid(
                    "company tick id already exists with different content".into(),
                ))
            };
        }
        let _: Option<CompanyTickRecordRow> = self
            .engine
            .db()
            .create(id)
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_company_ticks(
        &self,
        owner_id: &str,
        company_id: &str,
        limit: usize,
    ) -> Result<Vec<CompanyTickRecord>> {
        let rows: Vec<CompanyTickRecordRow> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_company_tick WHERE owner_id = $owner_id AND company_id = $company_id ORDER BY started_at DESC LIMIT $limit;",
                vec![
                    ("owner_id", crate::engine::value(owner_id.to_owned())),
                    ("company_id", crate::engine::value(company_id.to_owned())),
                    ("limit", crate::engine::value(limit.clamp(1, 1000) as i64)),
                ],
            )
            .await
            .map_err(storage_error)?;
        rows.into_iter()
            .map(|row| {
                let tick: CompanyTickRecord = serde_json::from_str(&row.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if row.owner_id != owner_id
                    || row.company_id != company_id
                    || row.tick_id != tick.tick_id
                    || row.started_at != tick.started_at
                {
                    return Err(PhoenixError::Storage(
                        "Company OS tick index does not match its immutable payload".into(),
                    ));
                }
                Ok(tick)
            })
            .collect()
    }

    async fn append_company_figure(&self, owner_id: &str, figure: &CompanyFigureRow) -> Result<()> {
        if owner_id.trim().is_empty()
            || figure.company_id.trim().is_empty()
            || figure.id.trim().is_empty()
        {
            return Err(PhoenixError::Invalid(
                "company figure owner, company, and id are required".into(),
            ));
        }
        if self
            .get_company_doc(owner_id, &figure.company_id)
            .await?
            .is_none()
        {
            return Err(PhoenixError::Invalid(
                "company figure must reference an existing company owned by the caller".into(),
            ));
        }
        let payload = serde_json::to_string(figure)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        let id = RecordId::new(
            "phoenix_company_figure",
            Self::stable_id(&[owner_id, &figure.company_id, &figure.id]),
        );
        let row = CompanyFigureRecord {
            id: id.clone(),
            owner_id: owner_id.to_owned(),
            company_id: figure.company_id.clone(),
            figure_id: figure.id.clone(),
            basis: figure.basis.clone(),
            recorded_at: figure.recorded_at.clone(),
            payload,
        };
        let existing: Vec<CompanyFigureRecord> = self
            .engine
            .query_with(
                "SELECT * FROM phoenix_company_figure WHERE owner_id = $owner_id AND company_id = $company_id AND figure_id = $figure_id LIMIT 1;",
                vec![
                    ("owner_id", crate::engine::value(owner_id.to_owned())),
                    ("company_id", crate::engine::value(figure.company_id.clone())),
                    ("figure_id", crate::engine::value(figure.id.clone())),
                ],
            )
            .await
            .map_err(storage_error)?;
        if let Some(existing) = existing.first() {
            return if existing.payload == row.payload {
                Ok(())
            } else {
                Err(PhoenixError::Invalid(
                    "company figure id already exists with different content".into(),
                ))
            };
        }
        let _: Option<CompanyFigureRecord> = self
            .engine
            .db()
            .create(id)
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }

    async fn list_company_figures(
        &self,
        owner_id: &str,
        company_id: &str,
        basis: Option<&str>,
        limit: usize,
    ) -> Result<Vec<CompanyFigureRow>> {
        let query = if basis.is_some() {
            "SELECT * FROM phoenix_company_figure WHERE owner_id = $owner_id AND company_id = $company_id AND basis = $basis ORDER BY recorded_at DESC LIMIT $limit;"
        } else {
            "SELECT * FROM phoenix_company_figure WHERE owner_id = $owner_id AND company_id = $company_id ORDER BY recorded_at DESC LIMIT $limit;"
        };
        let mut params = vec![
            ("owner_id", crate::engine::value(owner_id.to_owned())),
            ("company_id", crate::engine::value(company_id.to_owned())),
            ("limit", crate::engine::value(limit.clamp(1, 1000) as i64)),
        ];
        if let Some(basis) = basis {
            params.push(("basis", crate::engine::value(basis.to_owned())));
        }
        let rows: Vec<CompanyFigureRecord> = self
            .engine
            .query_with(query, params)
            .await
            .map_err(storage_error)?;
        rows.into_iter()
            .map(|row| {
                let figure: CompanyFigureRow = serde_json::from_str(&row.payload)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if row.owner_id != owner_id
                    || row.company_id != company_id
                    || row.figure_id != figure.id
                    || row.basis != figure.basis
                    || row.recorded_at != figure.recorded_at
                    || figure.company_id != company_id
                {
                    return Err(PhoenixError::Storage(
                        "Company OS figure index does not match its immutable payload".into(),
                    ));
                }
                Ok(figure)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // These tests need a real SurrealDB service. The embedded engine is
    // deliberately unavailable (see root AGENTS.md), so they open one
    // isolated database on the external test store that
    // powershell/tests/Run-IsolatedDbTests.ps1 starts. Missing config is a
    // hard failure, never a skip or a weakened assertion.
    async fn repository_on_isolated_store() -> (SurrealEngine, SurrealCompanyOsRepository) {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("the isolated SurrealDB test store is configured");
        let repository = SurrealCompanyOsRepository::new(engine.clone());
        (engine, repository)
    }

    #[tokio::test]
    async fn a_legacy_payload_without_scope_fields_is_read_and_repaired() {
        let (engine, repository) = repository_on_isolated_store().await;
        // The seeded starter company: the row is indexed under the local owner
        // while the payload predates `owner_id` in the stored JSON.
        let legacy = r#"{"company_id":"co-phoenix-labs","name":"Phoenix Autonomous Systems","employments":[{"employment_id":"emp-coder","bot_name":"coder","hired_at":"2026-01-01T00:00:00Z"}]}"#;
        engine
            .execute_with(
                "UPSERT phoenix_company_document:legacy CONTENT { owner_id: 'local-user', company_id: 'co-phoenix-labs', revision: 1, updated_at: 'r1', payload: $payload };",
                vec![("payload", crate::engine::value(legacy.to_owned()))],
            )
            .await
            .expect("the legacy row is written");

        let document = repository
            .get_company_doc("local-user", "co-phoenix-labs")
            .await
            .expect("a payload that predates the scope fields is readable")
            .expect("the row exists");
        assert_eq!(document.owner_id, "local-user");
        assert_eq!(document.company_id, "co-phoenix-labs");

        let rows: Vec<serde_json::Value> = engine
            .query("SELECT payload FROM phoenix_company_document:legacy;")
            .await
            .expect("the stored row is readable");
        let repaired: CompanyDoc = serde_json::from_str(
            rows[0]["payload"]
                .as_str()
                .expect("the payload column is a string"),
        )
        .expect("the repaired payload parses");
        assert_eq!(
            repaired.owner_id, "local-user",
            "the repair is persisted, not only returned"
        );
    }

    #[tokio::test]
    async fn an_explicitly_mismatched_payload_scope_is_still_refused() {
        let (engine, repository) = repository_on_isolated_store().await;
        let conflicting =
            r#"{"company_id":"co-phoenix-labs","owner_id":"another-owner","name":"Foreign"}"#;
        engine
            .execute_with(
                "UPSERT phoenix_company_document:conflict CONTENT { owner_id: 'local-user', company_id: 'co-phoenix-labs', revision: 1, updated_at: 'r1', payload: $payload };",
                vec![("payload", crate::engine::value(conflicting.to_owned()))],
            )
            .await
            .expect("the conflicting row is written");

        let error = repository
            .get_company_doc("local-user", "co-phoenix-labs")
            .await
            .expect_err("an explicitly foreign payload is not tolerated");
        assert!(
            error
                .to_string()
                .contains("does not match its indexed owner and id"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn a_scope_repair_never_overwrites_a_newer_payload() {
        let (engine, repository) = repository_on_isolated_store().await;
        let legacy = r#"{"name":"Legacy","revision":1}"#;
        engine
            .execute_with(
                "UPSERT phoenix_company_document:repair CONTENT { owner_id: 'repair-owner', company_id: 'co-repair', revision: 1, updated_at: 'r1', payload: $payload };",
                vec![("payload", crate::engine::value(legacy.to_owned()))],
            )
            .await
            .expect("the legacy row is written");
        // The stale read a GET performed before the repair write.
        let record = repository
            .company_record("repair-owner", "co-repair")
            .await
            .expect("the row is readable")
            .expect("the row exists");
        let mut repaired: CompanyDoc =
            serde_json::from_str(&record.payload).expect("the legacy payload parses");
        repaired.owner_id = "repair-owner".into();
        repaired.company_id = "co-repair".into();

        // A concurrent writer saves a newer payload after that read.
        let newer = r#"{"company_id":"co-repair","owner_id":"repair-owner","name":"Newer","revision":1}"#;
        engine
            .execute_with(
                "UPDATE phoenix_company_document:repair SET payload = $payload;",
                vec![("payload", crate::engine::value(newer.to_owned()))],
            )
            .await
            .expect("the newer payload is written");

        repository.persist_scope_repair(&record, &repaired).await;

        let rows: Vec<CompanyDocumentRecord> = engine
            .query_with("SELECT * FROM phoenix_company_document:repair;", vec![])
            .await
            .expect("the stored row is readable");
        assert_eq!(
            rows[0].payload, newer,
            "the repair must not overwrite a payload written after its read"
        );
    }

    fn employment(handle: &str) -> crate::company_os::Employment {
        crate::company_os::Employment {
            employment_id: format!("co-cas:{handle}"),
            agent_handle: handle.to_string(),
            employment_type: "full_time".to_string(),
            status: "active".to_string(),
            role_id: Some("engineer".to_string()),
            unit_id: None,
            reports_to_handle: None,
            hired_at: crate::company_os::now_ts(),
            backup_agent_handle: None,
            review_cadence_days: 30,
            last_review_at: None,
            performance_score: None,
            performance_basis: "unmeasured".to_string(),
            notes: String::new(),
        }
    }

    #[tokio::test]
    async fn a_stale_swap_is_rejected_instead_of_overwriting() {
        let (engine, repository) = repository_on_isolated_store().await;
        engine
            .execute_with(
                "UPSERT phoenix_company_document:swap CONTENT { owner_id: 'swap-owner', company_id: 'co-swap', revision: 1, updated_at: 'r1', payload: $payload };",
                vec![(
                    "payload",
                    crate::engine::value(
                        r#"{"company_id":"co-swap","owner_id":"swap-owner","name":"Base","revision":1}"#
                            .to_owned(),
                    ),
                )],
            )
            .await
            .expect("the base row is written");
        let record = repository
            .company_record("swap-owner", "co-swap")
            .await
            .expect("the row is readable")
            .expect("the row exists");
        let (mut stale, _) =
            SurrealCompanyOsRepository::decode_company_payload(&record, "swap-owner", "co-swap")
                .expect("the base payload parses");
        let newer_payload =
            r#"{"company_id":"co-swap","owner_id":"swap-owner","name":"Newer","revision":1}"#;
        engine
            .execute_with(
                "UPDATE phoenix_company_document:swap SET payload = $payload;",
                vec![("payload", crate::engine::value(newer_payload.to_owned()))],
            )
            .await
            .expect("the newer payload is written");

        stale.name = "Stale writer".to_string();
        let swapped = repository
            .swap_company_document(&record, &stale)
            .await
            .expect("the swap is attempted");
        assert!(!swapped, "a swap prepared from a stale read must not apply");
        let rows: Vec<CompanyDocumentRecord> = engine
            .query_with("SELECT * FROM phoenix_company_document:swap;", vec![])
            .await
            .expect("the stored row is readable");
        assert_eq!(rows[0].payload, newer_payload);
    }

    #[tokio::test]
    async fn concurrent_mutations_are_retried_and_both_survive() {
        let (_engine, repository) = repository_on_isolated_store().await;
        let mut document = CompanyDoc::default_company();
        document.owner_id = "cas-owner".to_string();
        document.company_id = "co-cas".to_string();
        document.name = "CAS".to_string();
        repository
            .save_company_doc(&document)
            .await
            .expect("the company is written");

        let left = repository.clone();
        let right = repository.clone();
        let (first, second) = tokio::join!(
            left.mutate_company_doc("cas-owner", "co-cas", |doc| {
                doc.employments.push(employment("alpha"));
                Ok(())
            }),
            right.mutate_company_doc("cas-owner", "co-cas", |doc| {
                doc.employments.push(employment("beta"));
                Ok(())
            }),
        );
        first.expect("the first mutation is saved");
        second.expect("the second mutation is saved");

        let stored = repository
            .get_company_doc("cas-owner", "co-cas")
            .await
            .expect("the document is readable")
            .expect("the document exists");
        let handles: Vec<&str> = stored
            .employments
            .iter()
            .map(|row| row.agent_handle.as_str())
            .collect();
        assert!(handles.contains(&"alpha"), "{handles:?}");
        assert!(handles.contains(&"beta"), "{handles:?}");
    }

    #[tokio::test]
    async fn mutating_a_missing_company_is_not_found() {
        let (_engine, repository) = repository_on_isolated_store().await;
        let error = repository
            .mutate_company_doc("nobody", "co-absent", |_doc| Ok(()))
            .await
            .expect_err("a missing company cannot be mutated");
        assert!(matches!(error, PhoenixError::NotFound { .. }), "{error}");
    }

    #[tokio::test]
    async fn company_listing_is_ordered_by_company_id() {
        let (engine, repository) = repository_on_isolated_store().await;
        // Rows are written in reverse alphabetical order and their
        // `updated_at` values descend, so neither insertion order nor a
        // timestamp order can produce the expected listing: only the
        // defined, stable `company_id` column does.
        for (record, company_id, updated_at) in
            [("order_a", "zeta", "r1"), ("order_b", "alpha", "r3"), ("order_c", "mu", "r2")]
        {
            engine
                .execute_with(
                    &format!(
                        "UPSERT phoenix_company_document:{record} CONTENT {{ owner_id: 'listing-order-owner', company_id: $company_id, revision: 1, updated_at: $updated_at, payload: '{{}}' }};"
                    ),
                    vec![
                        ("company_id", crate::engine::value(company_id.to_owned())),
                        ("updated_at", crate::engine::value(updated_at.to_owned())),
                    ],
                )
                .await
                .expect("the company row is written");
        }

        let ids = repository
            .list_company_ids("listing-order-owner")
            .await
            .expect("the company listing is readable");
        assert_eq!(ids, vec!["alpha", "mu", "zeta"]);
    }
}
