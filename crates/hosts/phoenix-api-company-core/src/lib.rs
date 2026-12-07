#![forbid(unsafe_code)]
//! Company core route family extracted from `phoenix-api`.
//! The parent re-exports these under historical `routes::company` paths.

pub use phoenix_api_kernel::{
    AppState, Principal, api_error, memory_owner_for_principal, phoenix_error,
};

// Files live in src/company/; declare them at crate root via #[path] so their
// `super::companies` sibling references resolve exactly as before.
#[path = "company/companies.rs"]
pub mod companies;
#[path = "company/company.rs"]
pub mod company;
#[path = "company/company_blueprints.rs"]
pub mod company_blueprints;
