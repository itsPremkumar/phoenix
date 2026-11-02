//! Domain models for the Company OS plugin.

pub mod apex;
pub mod archetype;
pub mod company;
pub mod releases;

pub use apex::ApexDirective;
pub use archetype::{archetype_catalogue, CompanyArchetype};
pub use company::{Charter, CompanyRole, CompanySpec, Department, Employment};
pub use releases::{ReleaseGate, ReleaseTracker};
