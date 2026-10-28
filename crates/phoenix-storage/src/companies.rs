//! The company OS.
//!
//! A company is a durable, multi-tenant organization, and it is indexed over the
//! subsystems that already exist: its employees *are* bot profiles, its projects *are*
//! project rows, and its work items *are* Kanban cards. The company tables record the
//! relationship, never a copy — a copy would drift, and a drifting roster is a list
//! that lies.
//!
//! Two rules govern what the company may say:
//!
//! * **Every figure carries a `MeasurementBasis`.** A number recorded as `budgeted` or
//!   `projected` may never be read back as `actual`. Most downfalls of organizations
//!   that report on themselves are basis confusion, presented as precision.
//! * **A proposal is never an action.** The company tables record what was *decided*;
//!   things only happen when the thing they index actually happens. An employee is not
//!   `hired` into doing anything by the row alone.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{OptionalExtension, Row, params};

/// The measurement bases a figure may carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasurementBasis {
    /// It happened, and this is what it measured.
    Actual,
    /// It was planned, and this is what it should cost.
    Budgeted,
    /// It is forecast, not promised.
    Projected,
    /// Someone said it, and that is all that is known.
    Quote,
}

impl MeasurementBasis {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            MeasurementBasis::Actual => "actual",
            MeasurementBasis::Budgeted => "budgeted",
            MeasurementBasis::Projected => "projected",
            MeasurementBasis::Quote => "quote",
        }
    }

    /// The basis with a name.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_lowercase().as_str() {
            "actual" => MeasurementBasis::Actual,
            "budgeted" => MeasurementBasis::Budgeted,
            "projected" => MeasurementBasis::Projected,
            "quote" => MeasurementBasis::Quote,
            _ => return None,
        })
    }
}

/// Whether a recorded number may be presented as an actual figure.
pub fn is_actual(basis: MeasurementBasis) -> bool {
    basis == MeasurementBasis::Actual
}

const COMPANY_COLUMNS: &str =
    "id, name, slug, charter, state, owner_id, created_at, updated_at, archived_at";

const EMPLOYEE_COLUMNS: &str = "id, company_id, bot_id, department_id, role, state, hired_at";

const FIGURE_COLUMNS: &str = "id, company_id, metric, basis, value, unit, recorded_by, recorded_at";

/// One company.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CompanyRow {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub charter: String,
    pub state: String,
    pub owner_id: Option<String>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
}

/// One employee: a bot profile hired by a company.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CompanyEmployeeRow {
    pub id: String,
    pub company_id: String,
    pub bot_id: String,
    pub department_id: Option<String>,
    pub role: String,
    pub state: String,
    pub hired_at: String,
}

/// One figure the company recorded.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CompanyFigureRow {
    pub id: String,
    pub company_id: String,
    pub metric: String,
    pub basis: String,
    pub value: i64,
    pub unit: String,
    pub recorded_by: String,
    pub recorded_at: String,
}

fn company_row(row: &Row<'_>) -> rusqlite::Result<CompanyRow> {
    Ok(CompanyRow {
        id: row.get(0)?,
        name: row.get(1)?,
        slug: row.get(2)?,
        charter: row.get(3)?,
        state: row.get(4)?,
        owner_id: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        archived_at: row.get(8)?,
    })
}

fn employee_row(row: &Row<'_>) -> rusqlite::Result<CompanyEmployeeRow> {
    Ok(CompanyEmployeeRow {
        id: row.get(0)?,
        company_id: row.get(1)?,
        bot_id: row.get(2)?,
        department_id: row.get(3)?,
        role: row.get(4)?,
        state: row.get(5)?,
        hired_at: row.get(6)?,
    })
}

fn figure_row(row: &Row<'_>) -> rusqlite::Result<CompanyFigureRow> {
    Ok(CompanyFigureRow {
        id: row.get(0)?,
        company_id: row.get(1)?,
        metric: row.get(2)?,
        basis: row.get(3)?,
        value: row.get(4)?,
        unit: row.get(5)?,
        recorded_by: row.get(6)?,
        recorded_at: row.get(7)?,
    })
}

/// Normalize a company name into its slug.
pub fn slugify(name: &str) -> String {
    let slug: String = name
        .trim()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "company".to_string()
    } else {
        slug
    }
}

impl crate::Store {
    /// Create a company.
    pub async fn create_company(
        &self,
        name: &str,
        charter: &str,
        owner_id: Option<&str>,
    ) -> Result<CompanyRow> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PhoenixError::Invalid("a company needs a name".into()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let slug = slugify(name);
        let now = chrono::Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        let row = CompanyRow {
            id: id.clone(),
            name: name.to_string(),
            slug: slug.clone(),
            charter: charter.trim().to_string(),
            state: "active".into(),
            owner_id: owner_id.map(str::to_string),
            created_at: now.clone(),
            updated_at: None,
            archived_at: None,
        };
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO companies (id, name, slug, charter, state, owner_id, created_at, updated_at, archived_at) VALUES (?1, ?2, ?3, ?4, 'active', ?5, ?6, NULL, NULL)",
                    params![stored.id, stored.name, stored.slug, stored.charter, stored.owner_id, stored.created_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The company with a slug.
    pub async fn company_by_slug(&self, slug: &str) -> Result<Option<CompanyRow>> {
        let pool = self.pool.clone();
        let slug = slug.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {COMPANY_COLUMNS} FROM companies WHERE slug = ?1 AND state = 'active'"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                statement
                    .query_row(params![slug], company_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The companies, newest first.
    pub async fn list_companies(&self, limit: usize) -> Result<Vec<CompanyRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {COMPANY_COLUMNS} FROM companies WHERE state = 'active' ORDER BY created_at DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.max(1) as i64], company_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Hire a bot profile onto the roster.
    ///
    /// The bot has to exist: an employee who does not index a real bot is not an
    /// employee, it is a number on a list. Hiring the same bot twice re-hires it, which
    /// records the role change rather than duplicating the relationship.
    pub async fn hire_employee(
        &self,
        company_id: &str,
        bot_id: &str,
        department_id: Option<&str>,
        role: &str,
    ) -> Result<CompanyEmployeeRow> {
        let exists = self.bot_exists(bot_id).await?;
        if !exists {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot_id.to_string(),
            });
        }
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let row = CompanyEmployeeRow {
            id: id.clone(),
            company_id: company_id.trim().to_string(),
            bot_id: bot_id.trim().to_string(),
            department_id: department_id.map(|value| value.trim().to_string()),
            role: role.trim().to_string(),
            state: "hired".into(),
            hired_at: now.clone(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO company_employees (id, company_id, bot_id, department_id, role, state, hired_at) VALUES (?1, ?2, ?3, ?4, ?5, 'hired', ?6)
                     ON CONFLICT (company_id, bot_id) DO UPDATE SET role = excluded.role, state = 'hired'",
                    params![stored.id, stored.company_id, stored.bot_id, stored.department_id, stored.role, stored.hired_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// Whether a bot profile exists.
    async fn bot_exists(&self, bot_id: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let bot_id = bot_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let count: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM bots WHERE id = ?1",
                        params![bot_id],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(count > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The roster of a company.
    pub async fn list_employees(&self, company_id: &str) -> Result<Vec<CompanyEmployeeRow>> {
        let pool = self.pool.clone();
        let company_id = company_id.trim().to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut statement = conn
                    .prepare(&format!(
                        "SELECT {EMPLOYEE_COLUMNS} FROM company_employees WHERE company_id = ?1 AND state = 'hired' ORDER BY hired_at ASC"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![company_id], employee_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a figure.
    ///
    /// The basis travels with the figure, always. A caller that does not know the basis
    /// has nothing to record.
    pub async fn record_figure(
        &self,
        company_id: &str,
        metric: &str,
        basis: MeasurementBasis,
        value: i64,
        unit: &str,
        recorded_by: &str,
    ) -> Result<CompanyFigureRow> {
        if metric.trim().is_empty() {
            return Err(PhoenixError::Invalid("a figure needs a metric".into()));
        }
        if recorded_by.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a figure carries who recorded it".into(),
            ));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let row = CompanyFigureRow {
            id: id.clone(),
            company_id: company_id.trim().to_string(),
            metric: metric.trim().to_string(),
            basis: basis.as_str().to_string(),
            value,
            unit: unit.trim().to_string(),
            recorded_by: recorded_by.trim().to_string(),
            recorded_at: now.clone(),
        };
        let pool = self.pool.clone();
        let stored = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO company_figures (id, company_id, metric, basis, value, unit, recorded_by, recorded_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![stored.id, stored.company_id, stored.metric, stored.basis, stored.value, stored.unit, stored.recorded_by, stored.recorded_at],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(row)
    }

    /// The figures of a company, optionally narrowed to a basis.
    ///
    /// A basis that is not asked for is not mixed in: reading `budgeted` figures and
    /// reading `actual` figures are different questions.
    pub async fn list_figures(
        &self,
        company_id: &str,
        basis: Option<MeasurementBasis>,
        limit: usize,
    ) -> Result<Vec<CompanyFigureRow>> {
        let pool = self.pool.clone();
        let company_id = company_id.trim().to_string();
        let basis = basis.map(|value| value.as_str().to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let sql = if basis.is_some() {
                    format!("SELECT {FIGURE_COLUMNS} FROM company_figures WHERE company_id = ?1 AND basis = ?2 ORDER BY recorded_at DESC LIMIT ?3")
                } else {
                    format!("SELECT {FIGURE_COLUMNS} FROM company_figures WHERE company_id = ?1 ORDER BY recorded_at DESC LIMIT ?2")
                };
                let mut statement = conn
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = if let Some(basis) = &basis {
                    statement
                        .query_map(
                            params![company_id, basis, limit.max(1) as i64],
                            figure_row,
                        )
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                } else {
                    statement
                        .query_map(params![company_id, limit.max(1) as i64], figure_row)
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?
                };
                Ok(rows)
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

    async fn store() -> crate::Store {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("companies.db")).unwrap();
        store
    }

    #[test]
    fn a_slug_out_of_a_name() {
        assert_eq!(slugify(" Acme Corp! "), "acme-corp");
        assert_eq!(slugify("___"), "company");
    }

    #[tokio::test]
    async fn a_company_is_created_and_found_by_its_slug() {
        let store = store().await;
        let company = store
            .create_company("Acme Corp", "ship things", None)
            .await
            .unwrap();
        assert_eq!(company.slug, "acme-corp");
        let found = store.company_by_slug("acme-corp").await.unwrap().unwrap();
        assert_eq!(found.id, company.id);
    }

    #[tokio::test]
    async fn a_company_without_a_name_is_refused() {
        let store = store().await;
        assert!(store.create_company("   ", "", None).await.is_err());
    }

    #[tokio::test]
    async fn figures_carry_their_basis_into_and_out_of_the_store() {
        let store = store().await;
        let company = store.create_company("Beta", "", None).await.unwrap();
        let budgeted = store
            .record_figure(
                &company.id,
                "sprint_velocity",
                MeasurementBasis::Budgeted,
                40,
                "count",
                "planner",
            )
            .await
            .unwrap();
        assert_eq!(budgeted.basis, "budgeted");
        assert!(!is_actual(MeasurementBasis::Budgeted));

        store
            .record_figure(
                &company.id,
                "sprint_velocity",
                MeasurementBasis::Actual,
                37,
                "count",
                "system",
            )
            .await
            .unwrap();

        // Reading actuals does not read the budget.
        let actuals = store
            .list_figures(&company.id, Some(MeasurementBasis::Actual), 10)
            .await
            .unwrap();
        assert_eq!(actuals.len(), 1);
        assert_eq!(actuals[0].value, 37);
        let every = store.list_figures(&company.id, None, 10).await.unwrap();
        assert_eq!(every.len(), 2);
    }

    #[tokio::test]
    async fn a_employee_must_index_a_real_bot() {
        let store = store().await;
        let company = store.create_company("Gamma", "", None).await.unwrap();
        let missing = store
            .hire_employee(&company.id, "no-such-bot", None, "worker")
            .await;
        assert!(matches!(
            missing,
            Err(PhoenixError::NotFound { entity: "bot", .. })
        ));
    }
}
