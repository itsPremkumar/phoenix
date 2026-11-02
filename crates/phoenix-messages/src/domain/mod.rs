//! Domain models for the Messages plugin.

pub mod activity;
pub mod message;
pub mod presence;
pub mod room;
pub mod thread;

pub use activity::RoomActivity;
pub use message::{ChatMessage, ForwardedFrom, MessageIntent};
pub use presence::{MemberPresence, PresenceState};
pub use room::{GroupRoom, RoomMode, RoomStatus};
pub use thread::DmThread;
