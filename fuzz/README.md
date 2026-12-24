# Fuzz Targets

This directory contains `cargo-fuzz` targets for real Phoenix input boundaries.

## Targets

- `config_parse` - parses arbitrary UTF-8 as the three TOML config schemas used by
  `phoenix-config` (`ModelsConfig`, `ProvidersConfig`, `OperatorConfig` from
  `phoenix-model-config`). This matches the loader parse boundary.

## Local smoke

```powershell
cd fuzz
cargo +nightly fuzz run config_parse -- -max_total_time=30
```

Notes:
- Requires nightly Rust and `cargo-fuzz` (`cargo install cargo-fuzz`).
- Keep seeds/corpora minimal and non-sensitive.
- The CI fuzz workflow runs a bounded smoke on schedule/manual dispatch and is not PR-blocking.
