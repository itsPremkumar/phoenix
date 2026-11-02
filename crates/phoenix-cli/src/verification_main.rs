//! Isolated verification runtime entry point.

#[path = "main.rs"]
mod main_impl;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    main_impl::main()
}
