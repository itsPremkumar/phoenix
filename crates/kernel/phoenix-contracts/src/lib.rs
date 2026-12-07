#![forbid(unsafe_code)]
pub mod capabilities;
pub mod console;
pub mod feedback;
pub mod notifications;
pub mod skills;

pub use capabilities::{Capability, CapabilityReport, SubagentBatches};
pub use console::{ConsoleRun, ConsoleStats};
pub use feedback::{CategoryTally, FeedbackStats};
pub use notifications::{
    allows, filter_notifications, priority_rank, sort_newest_first, unread_badge,
    NotificationFilter, NotificationList, NotificationPreferences, NotificationRecord,
};
pub use skills::{Skill, SkillCatalogue};
