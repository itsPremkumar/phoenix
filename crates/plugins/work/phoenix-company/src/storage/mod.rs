//! Storage module for Company OS plugin.

pub mod repository;
pub mod surrealdb;

pub use repository::CompanyPluginRepository;
pub use surrealdb::SurrealCompanyStore;
