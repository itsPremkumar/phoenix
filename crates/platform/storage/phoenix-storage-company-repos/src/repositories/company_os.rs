use crate::companies::CompanyFigureRow;
use crate::{CompanyDoc, CompanyOsRepository, CompanyTickRecord};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::Deserialize;
use surrealdb::types::{RecordId, SurrealValue};

use crate::SurrealEngine;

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

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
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
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next())
    }

    /// Persist a scope repair for a legacy payload.
    ///
    /// The read result is already correct, so a failed write is logged and
    /// does not fail the read; the next read retries the repair.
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
            .execute_with(
                "UPDATE $id SET payload = $payload;",
                vec![
                    ("id", crate::engine::value(record.id.clone())),
                    ("payload", crate::engine::value(payload)),
                ],
            )
            .await
        {
            Ok(()) => tracing::warn!(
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
        if record.owner_id != owner_id || record.company_id != company_id || record.revision <= 0 {
            return Err(PhoenixError::Storage(
                "Company OS record index does not match its requested owner and id".into(),
            ));
        }
        let mut document: CompanyDoc =
            serde_json::from_str(&record.payload).map_err(Self::storage)?;
        let declared: serde_json::Value =
            serde_json::from_str(&record.payload).map_err(Self::storage)?;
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
        if owner_repaired || company_repaired {
            self.persist_scope_repair(&record, &document).await;
        }
        if document.revision > crate::company_os::COMPANY_STORE_SCHEMA_VERSION {
            return Err(PhoenixError::Storage(format!(
                "company document '{}' was written by a newer schema ({} > {})",
                company_id,
                document.revision,
                crate::company_os::COMPANY_STORE_SCHEMA_VERSION
            )));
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(|row| row.company_id).collect())
    }

    async fn save_company_doc(&self, document: &CompanyDoc) -> Result<()> {
        let payload = serde_json::to_string(document).map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        Ok(())
    }

    async fn append_company_tick(&self, owner_id: &str, tick: &CompanyTickRecord) -> Result<()> {
        let payload = serde_json::to_string(tick).map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        rows.into_iter()
            .map(|row| {
                let tick: CompanyTickRecord =
                    serde_json::from_str(&row.payload).map_err(Self::storage)?;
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
        let payload = serde_json::to_string(figure).map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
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
            .map_err(Self::storage)?;
        rows.into_iter()
            .map(|row| {
                let figure: CompanyFigureRow =
                    serde_json::from_str(&row.payload).map_err(Self::storage)?;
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
