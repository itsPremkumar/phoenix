# Rust developer tooling

This guide describes the Rust quality and diagnostic tools configured for
Phoenix. The workspace pins the stable Rust toolchain through
`rust-toolchain.toml` and `config/versions.json`; run Cargo commands from the
repository root. Use one build job (`-j 1`), which is also set in CI, because
the workspace is large and Phoenix development machines may have limited RAM.

## Fast local loop

Install the pinned toolchain and stable components:

```powershell
# Pinned toolchain comes from config/versions.json (source of truth;
# rust-toolchain.toml channel must agree). Prefer:
./powershell/build/install-rust-tools.ps1
# Manual equivalent:
rustup toolchain install <rust-from-versions.json>-x86_64-pc-windows-msvc --profile minimal
rustup component add rustfmt clippy rust-src
cargo install --locked bacon
cargo install --locked cargo-nextest
cargo install --locked cargo-deny
cargo install --locked cargo-audit
cargo install --locked watchexec-cli
# Optional advanced tools; install only when needed:
cargo install --locked cargo-llvm-cov
cargo install --locked cargo-mutants
```

Run `bacon` to select the configured `fmt`, `check`, `clippy`, `test`, `doc`,
`audit`, or `deny` job. `bacon.toml` keeps these Cargo jobs serial. Use
`bacon fmt_changed` for the blocking changed-file formatting check;
`bacon fmt` reports the current whole-workspace baseline. CI enforces formatting
on changed Rust files and separately reports legacy workspace drift.
Watchexec supports custom multi-command watches such as
`watchexec -e rs,toml -- cargo check -p phoenix-cli`.
`cargo check` is the quickest compile gate; use Clippy and tests before submitting changes.

```powershell
cargo fmt --all -- --check
cargo fmt -p <package-name> -- --check
./powershell/qa/gates/check-rust-format.ps1 -Changed   # shim: ./scripts/check-rust-format.ps1
cargo check --workspace --locked -j 1
cargo strict-clippy   # alias: cargo clippy --workspace --all-targets --locked -j 1 -- -D warnings (.cargo/config.toml:21); the CI gate. The bacon clippy job is a faster non-denying loop.
cargo nextest run --profile ci --workspace --locked -j 1
cargo test --workspace --doc --locked -j 1
cargo doc --workspace --no-deps --locked -j 1
cargo audit
cargo deny check
```

For the deny-warnings gate use `cargo strict-clippy` (`.cargo/config.toml:21`).
For lower-level compiler diagnostics, `RUSTFLAGS="-D warnings" cargo check
-p <crate-name> --locked -j 1` promotes rustc warnings to errors for that
package; that is a stricter local probe, not a CI gate. Clippy is linted
separately by the workspace-wide command above.
`clippy-driver` is Clippy's compiler wrapper; prefer `cargo clippy` so Cargo
passes the correct target, feature, and dependency context.

The repository currently has substantial pre-existing rustfmt drift. CI reports
workspace-wide drift separately while that baseline is cleaned up. Format changed
Rust files with `cargo fmt -p <package>` or `rustfmt --edition 2021 <file>`, then
review the diff. Do not reformat the entire repository without reviewing the
resulting large change separately.

## Dependency and build diagnostics

These tools answer different questions; they do not replace compilation or
tests:

```powershell
cargo tree --workspace --locked
cargo tree --workspace --locked --duplicates
cargo metadata --locked --format-version 1 --no-deps
cargo build --workspace --locked -j 1
cargo fix -p <crate-name> --allow-dirty --allow-staged
```

`cargo fix` edits source. Scope it to a package, inspect its diff, then run
formatting, check, Clippy, and relevant tests. Avoid an unattended workspace
fix because it can produce broad edits and cannot decide whether a semantic
change is correct. `cargo rustdoc -p <crate-name> -- <rustdoc options>` passes
options to rustdoc; use `cargo doc` for workspace documentation.

## CI security and policy gates

The production verification workflow runs locked workspace `cargo check`,
all-target Clippy, nextest, doctests, and a separate locked dependency audit.
It also runs `cargo deny check` against `deny.toml` for advisory, license,
duplicate-version, and source policy. The config declares the allowed license
expressions. Existing advisories and new source/license findings remain visible
and fail the gate. Run locally:

```powershell
cargo audit
cargo deny check
```

Review dependency changes with `cargo tree --duplicates`. Do not add known
advisories to an ignore list merely to make the gate pass; remediate affected
dependencies or record a risk decision. Keep lockfile changes intentional.

## Runtime diagnostics

Use the existing `powershell/entrypoints/dev-backend.ps1` local backend watcher/launcher when
present in your checkout. Watchexec and Bacon are optional developer tools;
they do not start Phoenix's database or change service configuration. For
structured runtime logs, use Phoenix's existing tracing configuration and
environment-controlled log filter. Tokio Console is an opt-in CLI feature. It
adds a console layer alongside Phoenix's normal logs and requires Tokio's
`tracing` instrumentation plus the `tokio_unstable` compiler cfg across the
build graph. Run it only in a diagnostics build, never in a production build:

```powershell
$env:RUSTFLAGS = '--cfg tokio_unstable'
cargo run -p phoenix-cli --locked -j 1 --features tokio-console -- service run
```

Install and connect the Tokio Console client with:

```powershell
cargo install --locked tokio-console
tokio-console http://127.0.0.1:6669   # port is console-subscriber's default (not pinned in-tree; overridable via its env, which Phoenix reads with with_default_env())
```

Rebuild without the feature and unset `RUSTFLAGS` before producing normal
artifacts. Tokio's unstable instrumentation is not part of Phoenix's stable
production profile.

## Nightly and specialized tools

These tools require extra components or have platform/runtime limitations.
They are opt-in diagnostics, not guarantees made by the stable CI workflow.
Use a focused crate/target first and keep build jobs serial.

### Miri and sanitizers

Miri runs selected tests under an interpreter and finds classes of undefined
behavior in unsafe code. It requires nightly and is best scoped to pure logic
crates that support Miri; skip tests requiring external services or unsupported
FFI/platform operations.

```powershell
rustup toolchain install nightly --profile minimal --component miri
cargo +nightly miri setup
cargo +nightly miri test -p <pure-logic-crate> <test-filter>
```

Rust sanitizers use nightly `-Zsanitizer` and require a supported target/toolchain
combination. Start with an address-sanitized test binary on a supported Linux
target; do not assume Windows MSVC has the same sanitizer support.

```sh
rustup toolchain install nightly --profile minimal
rustup component add rust-src --toolchain nightly
RUSTFLAGS="-Zsanitizer=address" cargo +nightly test -Zbuild-std --target x86_64-unknown-linux-gnu -p <crate>
```

### Fuzzing, coverage, mutation, and benchmarks

Phoenix already uses a dependency's `fuzz` feature for runtime functionality;
that is distinct from cargo-fuzz. No Phoenix cargo-fuzz target or benchmark
suite is currently registered, so add focused targets before treating these
commands as project gates. cargo-fuzz needs nightly and libFuzzer; run short
campaigns locally and longer ones in a dedicated environment.

```sh
cargo install --locked cargo-fuzz
cargo +nightly fuzz run <target> -- -max_total_time=60
```

`cargo-llvm-cov` gathers coverage for selected tests. `cargo-mutants` changes
code to check whether tests detect regressions. Both can be costly on this
workspace; scope them to a crate/module and use them on Linux CI or a suitably
resourced machine. Add Criterion benchmarks only for a measured performance
question; `cargo bench -p <crate>` has no meaningful workload until a bench
target exists.

```sh
cargo install --locked cargo-llvm-cov
cargo llvm-cov --workspace --lcov --output-path lcov.info
cargo install --locked cargo-mutants
cargo mutants -p <crate-name> -- --locked
cargo bench -p <crate-name> --locked
```

The installer script installs stable tools with `./powershell/build/install-rust-tools.ps1`.
Pass `-IncludeAdvanced` to install Miri/nightly, cargo-fuzz, cargo-llvm-cov,
cargo-mutants, and tokio-console. LLVM coverage and mutation testing use stable toolchains;
Miri, cargo-fuzz, and sanitizer builds require nightly. Rust sanitizer support
is target-specific and should be run on Linux CI, not assumed to work on the
Windows MSVC developer target.

## Storage and configuration guardrails

Phoenix uses an external SurrealDB service over WebSocket as its durable store.
Tests needing persistence must use an isolated namespace/database on a real
service; pure policy and transformation tests should remain datastore-free.
Do not add embedded SurrealDB storage features, `mem://` endpoints, or local
file databases to support tests. Treat `phoenix.toml`, `.env`, and
`operator.toml` as live operator configuration and do not edit them during
automated tooling work.

### Isolated database test store

DB-backed Rust suites must run through the wrapper so the production store is
never a test host:

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 `
  -Command "cargo test -p phoenix-storage-surrealdb runtime_config -j 1"
```

`Run-IsolatedDbTests.ps1` starts (or reuses) a second SurrealDB instance on
`127.0.0.1:18000` with its data under `%TEMP%\phoenix-test-store\<port>`, then
exports the endpoint variables the tests read: `PHOENIX_SURREAL_ENDPOINT` and
`PHOENIX_TEST_SURREAL_ENDPOINT` (`ws://127.0.0.1:18000`). It stops only the
process it started, in a `finally` block, and propagates the command's exit
code. It never stops or writes to the production store.

- Override the port with `PHOENIX_TEST_SURREAL_PORT` (or `-Port`).
- The store is unauthenticated on loopback by default. To exercise credential
  handling, set both `PHOENIX_TEST_SURREAL_USER` and
  `PHOENIX_TEST_SURREAL_PASS`; the wrapper exports them to the command as
  `PHOENIX_SURREAL_USERNAME` / `PHOENIX_SURREAL_PASSWORD`.
- `-KeepStore` leaves a store started by this run alive; the next run on the
  same port reuses it.
