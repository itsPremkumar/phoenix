# Phoenix repository instructions

## Database: no embedded engine

Phoenix uses a **single external SurrealDB server** as its only durable store.
Do not embed a database engine in this project.

- The durable store is the SurrealDB service reachable over `ws://` (normally
  `127.0.0.1:8000`), configured through `PHOENIX_SURREAL_ENDPOINT` /
  `[database.surreal]`. Production, tests, and local development all talk to
  that service; they never open an in-process database.
- Do **not** enable or add SurrealDB embedded-storage features: `kv-mem`,
  `kv-surrealkv`, `embedded-db`, or any equivalent in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code. Do not add `mem://` or
  local-file datastore endpoints to make tests or runtime paths "work".
- No SurrealDB embedded-storage feature (`kv-mem`, `kv-surrealkv`,
  `embedded-db`) exists in any manifest today — do not add one in `Cargo.toml`,
  `[dev-dependencies]`, feature flags, or code, and do not reintroduce it to
  fix failing tests.
- Tests that need a store must use an isolated namespace/database on a real
  SurrealDB service, or be written as pure-logic tests with no datastore at all.
  Never enable an embedded engine just to make a test pass.
- Compiling the SurrealDB **Rust client SDK** into the binary is expected and
  unavoidable (all storage calls go through it). That is not an embedded
  engine; the rule above is about the storage engine, not the client library.

If a task appears to require an embedded database, stop and report the
conflict instead of adding the dependency.

## Evidence and verification

- Do not claim success from source reading alone: run the relevant gate
  (`cargo check`/`cargo test`, frontend `tsc`/unit tests, runtime probes) and
  report the exact command and result.
- Never weaken or delete tests or gates to make them pass. If a test premise is
  stale, update it to the canonical behavior and say so explicitly.
- Do not commit secrets or live operator configuration. `phoenix.toml`, `.env`,
  and `operator.toml` are read-only to tooling; propose patches instead.

## Strict Rust build integrity

The goal is to make the intended Phoenix code compile cleanly and to fix the
underlying causes of diagnostics. Do not make a build appear successful by
silencing, excluding, or bypassing code that should be compiled and checked.

- Never add broad or targeted `#[allow(...)]`, `#![allow(...)]`, `#[expect(...)]`,
  `RUSTFLAGS=-A...`, or `-Awarnings` to hide compiler or Clippy diagnostics.
  Do not lower lint levels with `warn`/`deny` overrides to get a green result.
- Do not use `cfg` attributes, Cargo features, target selection, module removal,
  or build-script changes just to exclude a failing production path from the
  verification build. Feature-specific code must still be checked in its
  intended feature configuration.
- Do not introduce `unsafe`, raw-pointer/FFI shortcuts, unchecked operations,
  `transmute`, `unwrap_unchecked`, `unreachable_unchecked`, or similar
  constructs to work around type, borrow, lifetime, or API errors. Use unsafe
  only when the feature itself requires a documented, reviewed unsafe boundary;
  it never resolves ordinary compiler errors.
- Do not skip, ignore, delete, weaken, or edit tests/gates solely to make a
  failing check pass. Do not replace real integration behavior with mocks or
  embedded storage when the test is meant to cover the real external service.
- Do not use `cargo fix`, generated-code edits, dependency patches, or version
  overrides as blind workarounds. Review every resulting change and retain it
  only when it corrects the source-level cause and preserves intended behavior.
- Do not claim a full successful build from a partial command. Run and report
  the exact applicable commands, feature set, target, and exit result. If a
  check cannot be run, state what remains unverified and why.
- Existing suppressions or unsafe blocks are not automatically authorized as
  precedent. When touching them, remove unnecessary ones; any necessary narrow
  exception must explain the specific diagnostic/safety invariant and scope.

### Forbidden constructs (checklist)

Never introduce, and remove when touching:

| Category | Forbidden |
|---|---|
| Lint suppression | `#[allow(...)]`, `#![allow(...)]`, standing `#[expect(...)]`, `#[warn]`/`#[deny]` overrides that lower a level, `RUSTFLAGS=-A...`, `-Awarnings` |
| Unsafe / UB shortcuts | `unsafe` without a justified FFI boundary, `transmute`/`transmute_copy`, raw-pointer deref for convenience, `from_raw_parts`/`set_len`/`assume_init` to dodge type errors, `unwrap_unchecked`, `unreachable_unchecked`, `static mut`, `mem::zeroed`, `downcast_unchecked` |
| Panic / swallowed errors | `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!`, `let _ = <fallible>;`, `.ok()` on a must-handle error, `.unwrap_or_default()` on a failed read, `catch_unwind` as a fix |
| Build exclusion | `#[cfg(...)]`, Cargo feature/target selection, module deletion or build-script edits whose purpose is to keep failing code out of the verification build; `debug_assert!` in place of `assert!` for real invariants |
| Build / dependency hacks | blind `cargo fix`, hand-edited generated code, `[patch]`/`[replace]`/version override to dodge an error, `RUSTC_BOOTSTRAP=1`, `-Z` flags on stable |
| Test weakening | edited assertions, deleted/skipped tests, `#[ignore]`, `-- --skip`, filters that match no test, `--no-fail-fast` read as success, mocks/embedded storage replacing the real external service |
| Exit / output hiding | `\| Out-Null` on a checked command, unchecked `$LASTEXITCODE`, `-ErrorAction SilentlyContinue` on failures, `\|\| true`, `skip_children=true` in a format gate |
| Frontend | `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!`, `eslint-disable`, committed `debugger` |
| Process | `git commit --no-verify`, killing a hung service to hide the hang, restart loops masking a wedge, raising timeouts to hide slowness |

### Required evidence per change

1. State the exact command, feature set, target and **exit code** for every gate
   you ran: `cargo check`, `cargo clippy -- -D warnings`, `cargo test` (or
   `cargo nextest run`) with `CARGO_TARGET_DIR=C:\phx-t -j 1`.
2. Test counts must be asserted, not assumed: a filter that matches nothing is a
   failure, not a pass. DB-backed tests run against the isolated test store
   (`powershell/tests/Run-IsolatedDbTests.ps1`), never against the live store and
   never replaced by embedded storage.
3. Every feature configuration touched must still compile in its intended
   configuration (`--no-default-features --features <x>`), not merely the default.
4. If a gate cannot run, say exactly what remains unverified and why. A partial
   command is never reported as a full build.

### Ratchet policy

- Baseline (2026-12-06): **137 `unsafe` sites, 1,177 `allow`/`expect`
  attributes**. Neither count may increase; every touched crate should reduce
  its own count or justify each remaining item in review.
- `cargo geiger` reports unsafe usage per crate; thresholds only lower.
- Crates with no FFI need get `#![forbid(unsafe_code)]`.

### Unsafe review format

Every retained `unsafe` block carries a `// SAFETY:` comment stating the exact
invariant, why the surrounding code establishes it, and the scope it covers. It
lives behind a safe API whose contract is tested. A panic, a wrong cast, or a
borrow error is never resolved with `unsafe`.

