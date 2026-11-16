#[path = "main.rs"]
mod main_impl;

pub(crate) use main_impl::cli;
pub use main_impl::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    main_impl::main()
}
