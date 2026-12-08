//! Emit `qa/config-schema.json` from the Rust-owned schema.
//!
//! Usage: `cargo run -p phoenix-config --bin emit-config-schema -- [target]`
//! CI consumes the checked-in artifact; `phoenix-config`'s unit test proves it
//! still matches this source of truth.

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let target = env::args_os().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        // crates/kernel/phoenix-config -> workspace root.
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .join("qa/config-schema.json")
    });
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("create schema output directory");
    }
    let contents = phoenix_config::config_schema::schema_json();
    fs::write(&target, contents).expect("write config schema");
    println!("wrote {}", target.display());
}
