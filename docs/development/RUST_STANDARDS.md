# Rust standards

These rules summarize the repository requirements in `AGENTS.md` and the
project Rust skill. `AGENTS.md` remains authoritative.

## Correctness

- Fix the source-level cause of every compiler and Clippy diagnostic.
- Never hide diagnostics with `#[allow]`, `#[expect]`, warning flags,
  `RUSTFLAGS=-A...`, `-Awarnings`, feature exclusion or module removal.
- Never use `unsafe`, raw-pointer shortcuts or unchecked operations to work
  around ordinary type, borrow or lifetime errors.
- Do not add `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!` or
  `unreachable!` in production paths. Clippy denies them from day one in crates
  that opt into the workspace lint table.
- Propagate fallible results with the existing typed error conventions; never
  discard them with `let _ =` or `.ok()` on must-handle errors.

## Lint matrix

The workspace table (`Cargo.toml` `[workspace.lints]`) is the single source of
lint levels: rustc lints (deny `unsafe_op_in_unsafe_fn`, `unused`,
`noop_method_call`, `non_ascii_idents`, `ffi_unwind_calls`, `future_incompatible`,
`let_underscore_drop`; warn `unreachable_pub`,
`missing_debug_implementations`, `rust_2018_idioms`, …), Clippy `all` +
`pedantic`, deny `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`,
`dbg_macro`, `mem_forget`, `undocumented_unsafe_blocks`,
`suspicious_operation_groupings`, `lossy_float_literal`,
`multiple_unsafe_ops_per_block`, and ratchet lints (`as_conversions`, cast
lints, `wildcard_imports`, `cognitive_complexity`, `too_many_arguments`,
`too_many_lines`, `indexing_slicing`, `integer_division`, `exit`,
`print_stdout`, `print_stderr`).

Thresholds live in `clippy.toml`. A crate opts in with
`[lints] workspace = true`.

**Known gap:** only one crate currently opts in, so most crates do not inherit
this matrix. Do not assume it is enforced workspace-wide.

## Unsafe

- `unsafe` only for a documented, reviewed FFI/OS boundary.
- Every block carries a `// SAFETY:` comment stating the invariant and why the
  surrounding code establishes it.
- One unsafe operation per block (`multiple_unsafe_ops_per_block` is denied).
- Unsafe code lives behind a safe API that is tested.
- Crates with no FFI should declare `#![forbid(unsafe_code)]`.

## Architecture

- Keep each behavior, schema and setting authoritative in one place.
- Extend the established owner instead of adding a parallel implementation.
- Follow layer boundaries; do not reach into another crate's private modules.
- Backend feature logic belongs in plugin crates, not hosts.
- No speculative abstractions or dead code.

## Tests

- Add or update tests for every changed contract, including error paths.
- Never weaken, delete, skip or ignore a test to make a gate pass.
- TestDB work uses the isolated external store, never embedded storage.

## Verification

Before claiming success, run the applicable gates and report the exact
command, feature set, target and exit code. A partial command is not a full
build. See [`DEVELOPER_GUIDE.md`](DEVELOPER_GUIDE.md).
