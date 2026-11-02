//! Domain models for the Projects plugin.

pub mod crew;
pub mod decisions;
pub mod events;
pub mod locks;
pub mod membership;
pub mod project;

pub use crew::{CrewMemberAssignment, ProjectCrew};
pub use decisions::ProjectDecision;
pub use events::ProjectEvent;
pub use locks::ProjectLock;
pub use membership::{MemberRole, PresenceStatus, ProjectMember};
pub use project::{PresentationSettings, Project, ProjectStatus};
