use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::Store;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::repository::CompanyPluginRepository;
use crate::domain::{ApexDirective, CompanySpec, Employment, ReleaseTracker};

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

    pub async fn hydrate(&self) -> Result<()> {
        use std::sync::atomic::Ordering;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        let _guard = self.hydrate_lock.lock().await;
        if self.hydrated.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(raw) = self.store.kv_get(Self::COMPANIES_KEY).await? {
            *self.companies.write().await = Self::decode(Self::COMPANIES_KEY, &raw)?;
        }
        if let Some(raw) = self.store.kv_get(Self::DIRECTIVES_KEY).await? {
            *self.directives.write().await = Self::decode(Self::DIRECTIVES_KEY, &raw)?;
        }
        if let Some(raw) = self.store.kv_get(Self::RELEASES_KEY).await? {
            *self.releases.write().await = Self::decode(Self::RELEASES_KEY, &raw)?;
        }
        // Only a complete read marks the store hydrated: a failure above leaves
        // the flag clear so the next call retries instead of serving empty state.
        self.hydrated.store(true, Ordering::Release);
        Ok(())
    }

    fn decode<T: serde::de::DeserializeOwned>(key: &str, raw: &str) -> Result<T> {
        serde_json::from_str(raw)
            .map_err(|error| PhoenixError::Storage(format!("{key} could not be decoded: {error}")))
    }

    async fn flush_companies(&self, companies: &[CompanySpec]) -> Result<()> {
        let serialized = serde_json::to_string(companies)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        self.store.kv_set(Self::COMPANIES_KEY, &serialized).await
    }

    async fn flush_directives(&self, directives: &[ApexDirective]) -> Result<()> {
        let serialized = serde_json::to_string(directives)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        self.store.kv_set(Self::DIRECTIVES_KEY, &serialized).await
    }

    async fn flush_releases(&self, releases: &[ReleaseTracker]) -> Result<()> {
        let serialized = serde_json::to_string(releases)
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        self.store.kv_set(Self::RELEASES_KEY, &serialized).await
    }
}

#[async_trait]
impl CompanyPluginRepository for SurrealCompanyStore {
    async fn list_companies(&self) -> Result<Vec<CompanySpec>> {
        self.hydrate().await?;
        let list = self.companies.read().await;
        Ok(list.clone())
    }

    async fn get_company(&self, id_or_slug: &str) -> Result<Option<CompanySpec>> {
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
        self.flush_companies(&snapshot).await?;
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
        self.flush_companies(&snapshot).await?;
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
        self.flush_companies(&snapshot).await?;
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
        self.flush_directives(&snapshot).await?;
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
        self.flush_releases(&snapshot).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `Store` whose connection is already shut down: every datastore call
    /// fails, which is how these tests prove that errors are not swallowed.
    async fn store_with_a_closed_connection() -> Store {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        store.repositories().engine.shutdown().await.unwrap();
        store
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn hydrate_failure_does_not_mark_the_store_hydrated() {
        let repo = SurrealCompanyStore::new(store_with_a_closed_connection().await);

        assert!(
            repo.hydrate().await.is_err(),
            "a failed hydrate must report the datastore error"
        );
        // A failed hydrate must not latch: the next call retries the
        // datastore instead of reporting an empty, "hydrated" store.
        assert!(repo.hydrate().await.is_err());
        assert!(repo.list_companies().await.is_err());

        let company = CompanySpec::new("co-1", "Acme", "software");
        assert!(repo.save_company(&company).await.is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn flush_failure_is_reported() {
        let store = Store::new(std::path::Path::new(":memory:")).unwrap();
        let repo = SurrealCompanyStore::new(store.clone());
        repo.hydrate().await.unwrap();
        store.repositories().engine.shutdown().await.unwrap();

        let company = CompanySpec::new("co-1", "Acme", "software");
        assert!(
            repo.save_company(&company).await.is_err(),
            "a failed write-back must not be reported as a successful save"
        );
    }
}
