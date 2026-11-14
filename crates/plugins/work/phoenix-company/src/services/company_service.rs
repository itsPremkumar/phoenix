//! Company OS service layer.

use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::domain::{
    archetype_catalogue, ApexDirective, CompanyArchetype, CompanySpec, Employment, ReleaseTracker,
};
use crate::storage::CompanyPluginRepository;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCompanyParams {
    pub name: String,
    pub prompt: String,
    pub archetype: Option<String>,
    pub autonomy_tier: Option<String>,
    pub budget_daily_usd: Option<f64>,
}

pub struct CompanyService {
    repository: Arc<dyn CompanyPluginRepository>,
}

impl CompanyService {
    pub fn new(repository: Arc<dyn CompanyPluginRepository>) -> Self {
        Self { repository }
    }

    pub fn list_archetypes(&self) -> Vec<CompanyArchetype> {
        archetype_catalogue()
    }

    pub async fn list_companies(&self) -> Result<Vec<CompanySpec>> {
        self.repository.list_companies().await
    }

    pub async fn get_company(&self, id_or_slug: &str) -> Result<CompanySpec> {
        self.repository
            .get_company(id_or_slug)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "Company".into(),
                id: id_or_slug.to_string(),
            })
    }

    pub async fn create_company(&self, params: CreateCompanyParams) -> Result<CompanySpec> {
        let arch = params.archetype.unwrap_or_else(|| "software_agency".into());
        let id = format!("co-{}", uuid::Uuid::new_v4());
        let mut co = CompanySpec::new(&id, &params.name, &arch);
        co.description = format!(
            "Autonomous organization created from prompt: '{}'",
            params.prompt
        );
        if let Some(tier) = params.autonomy_tier {
            co.charter.autonomy_tier = tier;
        }
        if let Some(daily) = params.budget_daily_usd {
            co.charter.budget_daily_usd = Some(daily);
        }

        self.repository.save_company(&co).await?;
        Ok(co)
    }

    pub async fn delete_company(&self, id_or_slug: &str) -> Result<bool> {
        self.repository.delete_company(id_or_slug).await
    }

    /// Edit a company's charter facts in place.
    ///
    /// Only the fields the caller supplied change; the slug, archetype, and
    /// org structure stay as they are, because renaming a company is not the
    /// same as re-founding it.
    pub async fn update_company(
        &self,
        id_or_slug: &str,
        name: Option<String>,
        description: Option<String>,
        autonomy_tier: Option<String>,
        budget_daily_usd: Option<f64>,
    ) -> Result<CompanySpec> {
        let mut co = self.get_company(id_or_slug).await?;
        if let Some(name) = name {
            if !name.trim().is_empty() {
                co.name = name;
            }
        }
        if let Some(description) = description {
            co.description = description;
        }
        if let Some(tier) = autonomy_tier {
            co.charter.autonomy_tier = tier;
        }
        if let Some(daily) = budget_daily_usd {
            co.charter.budget_daily_usd = Some(daily);
        }
        co.updated_at = chrono::Utc::now();
        self.repository.save_company(&co).await?;
        Ok(co)
    }

    pub async fn list_employees(&self, company_id: &str) -> Result<Vec<Employment>> {
        self.repository.list_employees(company_id).await
    }

    pub async fn hire_employee(
        &self,
        _company_id: &str,
        bot_name: &str,
        role_id: &str,
        department_id: &str,
    ) -> Result<Employment> {
        let emp_id = format!("emp-{}", uuid::Uuid::new_v4());
        let employment = Employment {
            employment_id: emp_id,
            bot_name: bot_name.to_string(),
            role_id: role_id.to_string(),
            department_id: department_id.to_string(),
            employment_type: "agent".to_string(),
            status: "active".to_string(),
            performance_score: Some(95.0),
            hired_at: chrono::Utc::now(),
        };

        self.repository.hire_employee(&employment).await?;
        Ok(employment)
    }

    pub async fn list_directives(&self, company_id: &str) -> Result<Vec<ApexDirective>> {
        self.repository.list_directives(company_id).await
    }

    pub async fn list_releases(&self, company_id: &str) -> Result<Vec<ReleaseTracker>> {
        self.repository.list_releases(company_id).await
    }
}
