---
name: phoenix-rust-development
description: Work on Phoenix Rust code using repository architecture, strict compiler and Clippy rules, and evidence-based verification. Use for Rust implementation, debugging, refactoring, code review, or build failures in this repository.
metadata:
  author: Phoenix project
  version: "1.0.0"
---

# Phoenix Rust Development

## Start with repository context

1. Read the root `AGENTS.md` and any nearer `AGENTS.md` before editing.
2. Trace the affected crate, callers, configuration, and existing tests before
   changing code. Preserve the crate boundaries and established error types.
3. Use the workspace's pinned toolchain and dependency versions. Do not update
   dependencies merely to make a diagnostic disappear.

## Rust correctness rules

- Fix the source-level cause. Never hide a compiler or Clippy diagnostic with
  lint suppression, warning flags, feature exclusion, unchecked operations, or
  an unsafe workaround.
- Do not add `unwrap`, `expect`, panic paths, ignored tests, weakened assertions,
  or mock behavior that replaces a required integration path.
- Keep errors observable and actionable. Propagate failures with the existing
  typed error/context conventions; do not discard fallible results.
- Before changing shared code, search for all call sites and check how the
  change affects public APIs and feature configurations.
- For unsafe code, follow the root `AGENTS.md` review requirements. Never use
  unsafe to work around ordinary type, ownership, or lifetime errors.

## Verification

Follow the exact command, feature, target, and exit-code reporting policy in
root `AGENTS.md`. Use `CARGO_TARGET_DIR=C:\phx-t` and `-j 1` as specified there.
Run the narrowest relevant check first, then applicable workspace gates. A
partial check is not evidence that the full workspace or all feature sets pass.
Database-backed tests must use the isolated external SurrealDB test service
described by the repository instructions.

Before finishing, inspect the final diff and report what changed, the commands
run with their exit codes, and any remaining unverified configurations.
