#![allow(non_snake_case, unused_assignments, unused_variables, dead_code)]

pub mod computer;
pub mod computer_windows;
pub use computer::*;

// The OS automation tools are registered by `phoenix-tools`. This crate used
// to define a `ComputerPlugin` whose activate() only logged and was never
// constructed by a host (PA-05); only the tool library remains.
