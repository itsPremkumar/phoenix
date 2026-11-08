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
    store: Store,
    companies: Arc<RwLock<Vec<CompanySpec>>>,
    directives: Arc<RwLock<Vec<ApexDirective>>>,
    releases: Arc<RwLock<Vec<ReleaseTracker>>>,
    hydrated: std::sync::atomic::AtomicBool,
    hydrate_lock: tokio::sync::Mutex<()>,
}

impl SurrealCompanyStore {
    const COMPANIES_KEY: &'static str = "plugin.company.companies.v1";
    const DIRECTIVES_KEY: &'static str = "plugin.company.directives.v1";
    const RELEASES_KEY: &'static str = "plugin.company.releases.v1";

    pub fn new(store: Store) -> Self {
        Self {
            store,
            companies: Arc::new(RwLock::new(Vec::new())),
            directives: Arc::new(RwLock::new(Vec::new())),
            releases: Arc::new(RwLock::new(Vec::new())),
            hydrated: std::sync::atomic::AtomicBool::new(false),
            hydrate_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Load the persisted collections once.
    ///
    /// The in-process vectors are a cache; the primary store is the source of
    /// truth. Hydration is idempotent and runs before every repository call.
    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.hydrate_lock.lock().await;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::COMPANIES_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<CompanySpec>>(&raw) {
                *self.companies.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::DIRECTIVES_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ApexDirective>>(&raw) {
                *self.directives.write().await = parsed;
            }
        }
        if let Ok(Some(raw)) = self.store.kv_get(Self::RELEASES_KEY).await {
            if let Ok(parsed) = serde_json::from_str::<Vec<ReleaseTracker>>(&raw) {
                *self.releases.write().await = parsed;
            }
        }
        self.hydrated.store(true, Ordering::Release);
        Ok(())
    }

    async fn flush_companies(&self, companies: &[CompanySpec]) {
        if let Ok(serialized) = serde_json::to_string(companies) {
            let _ = self.store.kv_set(Self::COMPANIES_KEY, &serialized).await;
        }
    }

    async fn flush_directives(&self, directives: &[ApexDirective]) {
        if let Ok(serialized) = serde_json::to_string(directives) {
            let _ = self.store.kv_set(Self::DIRECTIVES_KEY, &serialized).await;
        }
    }

    async fn flush_releases(&self, releases: &[ReleaseTracker]) {
        if let Ok(serialized) = serde_json::to_string(releases) {
            let _ = self.store.kv_set(Self::RELEASES_KEY, &serialized).await;
        }
    }

    /// Seed a starter company so the frontend Companies view renders immediately.
    pub async fn ensure_seed_companies(&self) -> Result<()> {
        self.hydrate().await?;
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
        self.hydrate().await?;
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
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.companies.write().await;
            if let Some(idx) = list.iter().position(|c| c.company_id == company.company_id) {
                list[idx] = company.clone();
            } else {
                list.insert(0, company.clone());
            }
            list.clone()
        };
        self.flush_companies(&snapshot).await;
        Ok(())
    }

    async fn delete_company(&self, id_or_slug: &str) -> Result<bool> {
        self.hydrate().await?;
        let (removed, snapshot) = {
            let mut list = self.companies.write().await;
            let prev_len = list.len();
            list.retain(|c| c.company_id != id_or_slug && c.slug != id_or_slug);
            (list.len() < prev_len, list.clone())
        };
        self.flush_companies(&snapshot).await;
        Ok(removed)
    }

    async fn list_employees(&self, company_id: &str) -> Result<Vec<Employment>> {
        let co_opt = self.get_company(company_id).await?;
        Ok(co_opt.map(|c| c.employments).unwrap_or_default())
    }

    async fn hire_employee(&self, employment: &Employment) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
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
            list.clone()
        };
        self.flush_companies(&snapshot).await;
        Ok(())
    }

    async fn list_directives(&self, company_id: &str) -> Result<Vec<ApexDirective>> {
        self.hydrate().await?;
        let list = self.directives.read().await;
        Ok(list
            .iter()
            .filter(|d| d.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_directive(&self, directive: &ApexDirective) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.directives.write().await;
            list.push(directive.clone());
            list.clone()
        };
        self.flush_directives(&snapshot).await;
        Ok(())
    }

    async fn list_releases(&self, company_id: &str) -> Result<Vec<ReleaseTracker>> {
        self.hydrate().await?;
        let list = self.releases.read().await;
        Ok(list
            .iter()
            .filter(|r| r.company_id == company_id)
            .cloned()
            .collect())
    }

    async fn save_release(&self, release: &ReleaseTracker) -> Result<()> {
        self.hydrate().await?;
        let snapshot = {
            let mut list = self.releases.write().await;
            list.push(release.clone());
            list.clone()
        };
        self.flush_releases(&snapshot).await;
        Ok(())
    }
}
