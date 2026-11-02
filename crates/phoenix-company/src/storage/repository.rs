//! Company plugin storage repository interface.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::domain::{ApexDirective, CompanySpec, Employment, ReleaseTracker};

#[async_trait]
pub trait CompanyPluginRepository: Send + Sync {
    async fn list_companies(&self) -> Result<Vec<CompanySpec>>;
    async fn get_company(&self, id_or_slug: &str) -> Result<Option<CompanySpec>>;
    async fn save_company(&self, company: &CompanySpec) -> Result<()>;
    async fn delete_company(&self, id_or_slug: &str) -> Result<bool>;

    // Employees
    async fn list_employees(&self, company_id: &str) -> Result<Vec<Employment>>;
    async fn hire_employee(&self, employment: &Employment) -> Result<()>;

    // Apex & Releases
    async fn list_directives(&self, company_id: &str) -> Result<Vec<ApexDirective>>;
    async fn save_directive(&self, directive: &ApexDirective) -> Result<()>;
    async fn list_releases(&self, company_id: &str) -> Result<Vec<ReleaseTracker>>;
    async fn save_release(&self, release: &ReleaseTracker) -> Result<()>;
}
