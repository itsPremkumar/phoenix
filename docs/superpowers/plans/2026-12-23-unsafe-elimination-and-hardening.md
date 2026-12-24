# Unsafe elimination and hardening plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce Phoenix's unsafe surface to the irreducible OS/FFI minimum: replace every site that has a truly equivalent safe API, consolidate duplicated boundaries into one reviewed safe wrapper, fix the unsafe-code bugs, and prove the remaining invariants with tests and runtime checkers - never by deleting a block and leaving its invariant unchecked.

**Architecture:** Measured, per-site classification (replace / consolidate / prove / keep), one boundary at a time. Each retained unsafe block lives behind a safe API with a `// SAFETY:` invariant, one operation per block, a test, and a register entry. Each removed block has a test proving the replacement is behavior-equivalent.

**Tech Stack:** Rust 1.100.1 (pinned), `windows-sys`, `libc`, `rustix`, `nix`, `OwnedHandle`, Miri / `cargo-careful` / ASan (Linux CI only) for the provable subset.

**Spec:** the unsafe audit in this session plus `docs/consolidation/audits/unsafe-boundary-register.md` (register is stale and is refreshed by Task 1).

## Global Constraints

- **Inventory:** ~74 literal unsafe sites in 8 crates (reviewed baseline counts 79 with archived/test files). Target: the irreducible FFI set only, with every remaining site registered.
- **Never:** add `unsafe` to fix a compiler error; use `transmute`; remove a `SAFETY:` comment; suppress a lint (`#[allow]`, `-A`, `--cap-lints`); weaken a test; or trade an explicit unsafe block for an unchecked "safe" shortcut.
- **One operation per unsafe block.** Every block has a `// SAFETY:` comment stating the invariant, why the surrounding code establishes it, and its scope.
- **Behavior parity first.** A replacement that changes observable behavior is rejected unless the operator approves the change (see the rejected `phoenix-computer` xcap attempt).
- **Toolchain/target:** Rust 1.100.1. Linux legs are checked with `--target x86_64-unknown-linux-gnu`; a C-toolchain block is recorded, never counted as a pass.
- **Serialization:** one Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.
- **Shared checkout:** preserve other lanes' uncommitted work; if a target file is foreign-edited, STOP and report.
- **No commits** unless the operator authorizes them.
- **Register is the authority:** a changed unsafe operation count without a register entry is a defect.

## Review Focus

- A replaced unsafe block that silently changes error handling, ownership, or an exit code (the kill/terminate paths are the classic case).
- A "safe wrapper" whose API lets a caller violate the invariant it was supposed to enforce.
- A consolidation that makes one crate depend on another in the wrong direction (check `cargo tree` before adding a dependency).
- A test that only covers the happy path of a FFI wrapper (denied/absent/failed cases are where the bugs are).
- A register entry that says "yes/yes/yes" without the actual invariant text.

---

## Task 1: Refresh the unsafe-boundary register (measurement first)

**Files:**
- Modify: `docs/consolidation/audits/unsafe-boundary-register.md`
- Read: `scripts/qa/rust-bypass-baseline.json` (current inventory)

**Interfaces:**
- Consumes: the current tree.
- Produces: the authoritative per-crate operation/literal table every later task updates.

- [ ] **Step 1: Count per crate** - `rg -c '\bunsafe\s+(?:\{|fn\b|impl\b|trait\b|extern\b)' crates -g '*.rs'` and group by crate. Record the literal count.
- [ ] **Step 2: Enumerate operations** - for each crate, read every block and list the OS operation(s) it performs (one line each). A block with two operations is itself a finding (the `multiple_unsafe_ops_per_block` lint is deny).
- [ ] **Step 3: Rewrite the register** - per crate: operations, literal occurrences, the invariant for each group, and whether a safe wrapper, a test, and a SAFETY comment exist.
- [ ] **Step 4: Verify** - the register totals match Step 1's literal count.
- [ ] **Step 5: Record** - evidence log entry.

## Task 2: Remove the clean replacement in phoenix-unified-exec

**Files:**
- Modify: `crates/plugins/tools/phoenix-unified-exec/src/process.rs`
- Test: the crate's existing process tests

**Interfaces:**
- Consumes: Task 1's register entry for `phoenix-unified-exec`.
- Produces: one fewer unsafe block; identical termination behavior.

- [ ] **Step 1: Capture the contract** - read the `TerminateJobObject` call: what it terminates, what it returns, and how the exit code is observed afterwards.
- [ ] **Step 2: Write the failing test** - a test that spawns a long-running child in a job, terminates, and asserts the observed exit status and that the child is gone. Watch it fail against the current code if it exposes the dropped exit code.
- [ ] **Step 3: Replace** - drop the `OwnedHandle` (kill-on-close is already set) instead of calling `TerminateJobObject`; if the exit code cannot be preserved, STOP and report the difference rather than accepting it.
- [ ] **Step 4: Verify** - `cargo nextest run -p phoenix-unified-exec --locked -j 1` passes; `cargo clippy -p phoenix-unified-exec --all-targets --locked -j 1 -- -D warnings` exits 0; the `rg` unsafe count for the crate decreased by one.
- [ ] **Step 5: Update the register and record** - evidence log entry.

## Task 3: Consolidate the duplicated Win32 job-object boundary

**Files:**
- Create: a `job_object` module in the existing owner crate (choose by dependency direction; verify with `cargo tree`)
- Modify: `phoenix-sandbox/src/windows.rs`, `phoenix-unified-exec/src/process.rs`, `phoenix-agent-types-platform/src/platform/process.rs`
- Test: the new module's tests

**Interfaces:**
- Consumes: Task 1's register entries for the three crates.
- Produces: `JobObject` (a safe owning handle type) with `create`, `configure_kill_on_close`, `assign(process_handle)` and `terminate()`; no caller keeps raw job handles.

- [ ] **Step 1: Choose the owner** - `cargo tree -p <candidate> --invert` for the three consumers; the owner must be below all three and create no cycle. Record the choice and why.
- [ ] **Step 2: Write the failing test** - create a job, set kill-on-close, assign a spawned child, drop the job, assert the child exits. Watch it fail (module missing).
- [ ] **Step 3: Implement** - move the create/configure/assign/adopt code into the module; each unsafe call is one documented block inside the safe methods. Handle adoption exactly once (no double close).
- [ ] **Step 4: Migrate one consumer** - start with the sandbox; delete its local externs and helpers; re-run its gates.
- [ ] **Step 5: Migrate the other two** - one at a time, each with its gates.
- [ ] **Step 6: Verify** - the three crates' host Clippy legs exit 0 (Linux legs recorded if blocked); the total unsafe literal count decreased; no behavior change in their tests.
- [ ] **Step 7: Update the register and record** - evidence log entry.

## Task 4: Replace the hand-copied Darwin kinfo_proc layout

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/process.rs`
- Test: a layout/field-accessor test

**Interfaces:**
- Consumes: Task 1's register entry.
- Produces: Darwin process info read through a maintained layout instead of `_rest: [0; 611]`.

- [ ] **Step 1: Check the maintained source** - does `libc` (pinned version) expose `kinfo_proc` / `KERN_PROC_PID` layout for macOS? If yes, use it. If not, check for a small maintained crate already in the graph.
- [ ] **Step 2: Write the failing test** - assert the struct size and the offset/field accessor used, with a documented expected value for the pinned libc.
- [ ] **Step 3: Implement** - use the maintained layout, or validate `size_of` + `sysctl` length strictly and return an error on mismatch (never read fields from a short buffer).
- [ ] **Step 4: Verify** - the Apple-only code cannot be compiled on this Windows host; record it as cross-target-verified only when `--target` check succeeds, otherwise BLOCKED with ubuntu/macOS CI as the evidence.
- [ ] **Step 5: Update the register and record** - evidence log entry.

## Task 5: Decide and close the sandbox compound-failure leak

**Files:**
- Modify: `crates/platform/security/phoenix-sandbox/src/windows.rs`
- Test: the existing sandbox Windows tests plus a pure decision test

**Interfaces:**
- Consumes: the U1 review's minor finding (resume fails AND job setup failed -> suspended child leak; reader thread can block).
- Produces: a recorded decision with either an explicit termination or a documented accepted limitation.

- [ ] **Step 1: Present the decision** - options: (a) one documented `TerminateProcess` unsafe block behind the existing wrapper (needs operator approval and a register entry), or (b) keep relying on kill-on-close and document the degenerate case.
- [ ] **Step 2: Implement the approved option** - with the SAFETY invariant for the process handle.
- [ ] **Step 3: Test** - a pure helper test for the decision path; the real Win32 path stays covered by the existing tests.
- [ ] **Step 4: Verify and record** - crate gates + register + evidence log.

## Task 6: Harden every retained boundary

**Files:**
- Modify: each crate with retained unsafe (per Task 1's register)
- Test: per boundary

**Interfaces:**
- Consumes: Tasks 2-5.
- Produces: every remaining block with a safe wrapper, invariant, and test.

- [ ] **Step 1: Per boundary, check the four requirements** - safe wrapper API, `// SAFETY:` invariant, one operation, a test covering success AND failure/denial.
- [ ] **Step 2: Add the missing failure-path tests** - denied access, null handle, short buffer, invalid pid - whichever the operation can see.
- [ ] **Step 3: Fix what the tests expose** - a failing invariant test is a bug; never adjust the test to the buggy behavior.
- [ ] **Step 4: Verify** - each touched crate's host Clippy exit 0; register updated per crate.
- [ ] **Step 5: Record** - evidence log entry.

## Task 7: Runtime proof for the provable subset

**Files:**
- Create: `docs/RUNTIME_VERIFICATION.md` target list

**Interfaces:**
- Consumes: Tasks 2-6.
- Produces: checked evidence that the wrappers are sound on the tested paths.

- [ ] **Step 1: Miri** - `rustup component add miri --toolchain nightly`; `cargo +nightly miri test -p <pure crate> --lib` for crates with unsafe but no FFI (record blocked if the host target is unsupported).
- [ ] **Step 2: cargo-careful** - `cargo +nightly careful test -p <crate> --lib`.
- [ ] **Step 3: loom** - for any lock-free/shared-state wrapper, a `loom::model` test under `RUSTFLAGS='--cfg loom'`.
- [ ] **Step 4: ASan (ubuntu CI)** - `RUSTFLAGS="-Zsanitizer=address" cargo +nightly test -Zbuild-std --target x86_64-unknown-linux-gnu -p <crate>` in the advisory job.
- [ ] **Step 5: Record** - PASS/BLOCKED per case in `docs/RUNTIME_VERIFICATION.md`.

## Task 8: Enforce forbid on the non-FFI crates

**Files:**
- Modify: the 5 crates still missing `#![forbid(unsafe_code)]` where they have zero unsafe
- Modify: `scripts/qa/rust-strictness-ratchet.mjs` (already tracks `missing-forbid`)

**Interfaces:**
- Consumes: the ratchet (`missing-forbid=5`).
- Produces: `missing-forbid=0` for crates that have no unsafe.

- [ ] **Step 1: List them** - `node scripts/qa/rust-strictness-ratchet.mjs` plus a scan for crates with zero unsafe and no forbid.
- [ ] **Step 2: Add the attribute** - `#![forbid(unsafe_code)]` at each crate root.
- [ ] **Step 3: Verify** - each crate's host Clippy exit 0; the ratchet `--update` tightens.
- [ ] **Step 4: Record** - evidence log entry.

## Task 9: Final verification and register sign-off

- [ ] **Step 1: Run the gate set** - host Clippy `-D warnings` for every touched crate; Linux cross-target where the toolchain allows; `node scripts/qa/rust-bypass-check.mjs`; `node scripts/qa/rust-strictness-ratchet.mjs`; `node scripts/integrity/check-integrity.mjs`.
- [ ] **Step 2: Count** - literal unsafe sites before/after, per crate, against Task 1's register.
- [ ] **Step 3: Report** - the register diff, every blocked case with its reason, and every retained boundary with its invariant.
- [ ] **Step 4: Record** - evidence log entry.

---

## Deferred (separate decisions)

- The `phoenix-computer` `xcap` replacement - rejected for behavior parity; it can return only with a redesigned window abstraction and operator approval.
- A workspace-wide `Usage` field rename (784 occurrences) - tracked with a narrow expect meanwhile.
- Editing `rust-bypass-check.mjs` to tolerate tracked-but-deleted files - it is protected policy and needs operator authorization.

## Evidence log

| Date | Task | Command | Exit | Notes |
|---|---|---|---|---|
| 2026-12-23 | 1 | `node scripts/qa/rust-bypass-check.mjs` | - | blocked: another lane's archived-mirror deletions crash the guard with ENOENT; baseline intact |
| 2026-12-23 | - | unsafe audit (read-only) | n/a | 74 literal sites / 8 crates: 7 replaceable, 67 irreducible FFI, 7 bug candidates |
