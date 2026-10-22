//! The contract layer: the shapes the operator UI reads, and the rules that
//! produce them.
//!
//! The UI is a client of measured server state. Every field it shows comes
//! from a response, and every rule that turns a server row into that field
//! lives here — in the server, where the data is — rather than in the
//! browser, where the data is not.
//!
//! Two rules travel with every shape in this crate:
//!
//! * **An absent field is `None`, never a guessed default.** A count the
//!   server did not send is "not reported", not zero. A field the contract
//!   defines as optional stays optional here, so a reader can tell "the
//!   server said zero" from "the server said nothing".
//! * **An unknown enum value is carried verbatim, never coerced.** A
//!   priority or a type this build has never heard of is a value the server
//!   actually sent, and narrowing it to a known one would lose information
//!   the operator may need to see.
//!
//! What is *not* here is anything that can only be answered by the browser:
//! the local clock, local storage, media playback, the DOM. Those stay in
//! the UI, and a rule that needs one of them is a rule the UI keeps.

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
