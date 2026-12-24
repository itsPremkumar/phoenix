# Fuzz Targets

This directory is reserved for cargo-fuzz targets.

## Priority input boundaries

- `crates/kernel/phoenix-config/src/model_config/loader.rs` (`toml::from_str` for models/providers config)
- `crates/kernel/phoenix-config/src/owner.rs` (`serde_json::from_str` for owner file)
- `crates/kernel/phoenix-config/src/ports.rs` / endpoint config parsing

## Local smoke (when targets are added)

```powershell
cargo +nightly fuzz run <target> -- -max_total_time=30
```

Add targets with `cargo fuzz add <target>` and keep seeds/corpora minimal and non-sensitive.
