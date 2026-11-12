//! Domain models, state machines, and contracts for Bot Mode.

pub mod bot;
pub mod capabilities;
pub mod comms;
pub mod health;
pub mod kill_switch;
pub mod lifecycle;
pub mod performance;
pub mod routines;
pub mod soul;

pub use bot::*;
pub use capabilities::*;
pub use comms::*;
pub use health::*;
pub use kill_switch::*;
pub use lifecycle::*;
pub use performance::*;
pub use routines::*;
pub use soul::*;
