//! Isolated verification runtime entry point.

#[path = "main.rs"]
mod main_impl;

// The production source uses crate-root compatibility paths after CLI module
// consolidation. Preserve those paths here instead of compiling a second CLI.
pub use main_impl::*;
pub(crate) use main_impl::cli;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    main_impl::main()
}
