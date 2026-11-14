//! SurrealDB persistence for the owner-scoped Company OS aggregate and tick ledger.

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

/// The Company OS adapter bound to Phoenix's shared SurrealDB engine.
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
        let document: CompanyDoc = serde_json::from_str(&record.payload).map_err(Self::storage)?;
        if document.owner_id != owner_id || document.company_id != company_id {
            return Err(PhoenixError::Storage(
                "Company OS document scope does not match its indexed owner and id".into(),
            ));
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
        let rows: Vec<IdRow> = self
            .engine
            .query_with(
                "SELECT company_id FROM phoenix_company_document WHERE owner_id = $owner_id ORDER BY created_at ASC;",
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
        // CREATE keeps the tick ledger append-only; retrying an already written id is
        // handled idempotently only when its immutable payload is identical.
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
