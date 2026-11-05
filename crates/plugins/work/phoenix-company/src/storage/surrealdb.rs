//! SurrealDB storage adapter for Company OS.

use async_trait::async_trait;
use phoenix_core::Result;
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::CompanyPluginRepository;
use crate::domain::{
    ApexDirective, CompanyRole, CompanySpec, Department, Employment, ReleaseTracker,
};

pub struct SurrealCompanyStore {
    #[allow(dead_code)]
    store: Store,
    companies: Arc<RwLock<Vec<CompanySpec>>>,
    directives: Arc<RwLock<Vec<ApexDirective>>>,
    releases: Arc<RwLock<Vec<ReleaseTracker>>>,
}

impl SurrealCompanyStore {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            companies: Arc::new(RwLock::new(Vec::new())),
            directives: Arc::new(RwLock::new(Vec::new())),
            releases: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Seed a starter company so the frontend Companies view renders immediately.
    pub async fn ensure_seed_companies(&self) -> Result<()> {
        let mut list = self.companies.write().await;
        if list.is_empty() {
            let mut co = CompanySpec::new(
                "co-phoenix-labs",
                "Phoenix Autonomous Systems",
                "software_agency",
            );
            co.description =
                "Autonomous multi-agent enterprise software engineering organization.".into();

            let d1 = Department {
                id: "dept-eng".into(),
                name: "Engineering & R&D".into(),
                description: "Full-stack runtime, plugins, and backend services.".into(),
                lead_agent: Some("coder".into()),
            };
            let d2 = Department {
                id: "dept-qa".into(),
                name: "Verification & Safety".into(),
                description: "Security reviews, code contracts, and runtime tests.".into(),
                lead_agent: Some("reviewer".into()),
            };
            co.departments = vec![d1, d2];

            let r1 = CompanyRole {
                role_id: "role-lead-dev".into(),
                title: "Principal Engineer".into(),
                department: "Engineering & R&D".into(),
                responsibilities: vec!["Plugin architecture".into(), "API routers".into()],
                required_capabilities: vec!["code.write".into(), "git.commit".into()],
            };
            let r2 = CompanyRole {
                role_id: "role-qa-lead".into(),
                title: "Lead Verification Specialist".into(),
                department: "Verification & Safety".into(),
                responsibilities: vec![
                    "Zero-deletion checks".into(),
                    "Compiler diagnostics".into(),
                ],
                required_capabilities: vec!["code.review".into(), "test.execute".into()],
            };
            co.roles = vec![r1, r2];

            let emp1 = Employment {
                employment_id: "emp-coder".into(),
                bot_name: "coder".into(),
                role_id: "role-lead-dev".into(),
                department_id: "dept-eng".into(),
                employment_type: "agent".into(),
                status: "active".into(),
                performance_score: Some(98.5),
                hired_at: chrono::Utc::now(),
            };
            let emp2 = Employment {
                employment_id: "emp-reviewer".into(),
                bot_name: "reviewer".into(),
                role_id: "role-qa-lead".into(),
                department_id: "dept-qa".into(),
                employment_type: "agent".into(),
                status: "active".into(),
                performance_score: Some(99.0),
                hired_at: chrono::Utc::now(),
            };
            co.employments = vec![emp1, emp2];

            list.push(co);
        }
        Ok(())
    }
}

#[async_trait]
impl CompanyPluginRepository for SurrealCompanyStore {
    async fn list_companies(&self) -> Result<Vec<CompanySpec>> {
        self.ensure_seed_companies().await?;
        let list = self.companies.read().await;
        Ok(list.clone())
    }

    async fn get_company(&self, id_or_slug: &str) -> Result<Option<CompanySpec>> {
        self.ensure_seed_companies().await?;
        let list = self.companies.read().await;
        Ok(list
            .iter()
            .find(|c| c.company_id == id_or_slug || c.slug == id_or_slug)
            .cloned())
    }

    async fn save_company(&self, company: &CompanySpec) -> Result<()> {
        let mut list = self.companies.write().await;
        if let Some(idx) = list.iter().position(|c| c.company_id == company.company_id) {
            list[idx] = company.clone();
        } else {
            list.insert(0, company.clone());
        }
        Ok(())
    }

    async fn delete_company(&self, id_or_slug: &str) -> Result<bool> {
        let mut list = self.companies.write().await;
        let prev_len = list.len();
        list.retain(|c| c.company_id != id_or_slug && c.slug != id_or_slug);
        Ok(list.len() < prev_len)
    }

    async fn list_employees(&self, company_id: &str) -> Result<Vec<Employment>> {
        let co_opt = self.get_company(company_id).await?;
        Ok(co_opt.map(|c| c.employments).unwrap_or_default())
    }

    async fn hire_employee(&self, employment: &Employment) -> Result<()> {
        let mut list = self.companies.write().await;
        for co in list.iter_mut() {
            if co
                .departments
                .iter()
                .any(|d| d.id == employment.department_id)
                || co.roles.iter().any(|r| r.role_id == employment.role_id)
            {
                co.employments.push(employment.clone());
                co.updated_at = chrono::Utc::now();
                break;
            }
        }
        Ok(())
    }

    async fn list_directives(&self, company_id: &str) -> Result<Vec<ApexDirective>> {
        let list = self.directives.read().await;
        Ok(list
            .iter()
            .filter(|d| d.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_directive(&self, directive: &ApexDirective) -> Result<()> {
        let mut list = self.directives.write().await;
        list.push(directive.clone());
        Ok(())
    }

    async fn list_releases(&self, company_id: &str) -> Result<Vec<ReleaseTracker>> {
        let list = self.releases.read().await;
        Ok(list
            .iter()
            .filter(|r| r.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_release(&self, release: &ReleaseTracker) -> Result<()> {
        let mut list = self.releases.write().await;
        list.push(release.clone());
        Ok(())
    }
}
