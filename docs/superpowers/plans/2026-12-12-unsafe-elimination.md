# Unsafe Elimination and Boundary Containment Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace every first-party `unsafe` operation that has a safe equivalent with a safe API, contain the irreducible OS/FFI operations behind documented safe wrappers, and add `#![forbid(unsafe_code)]` to every crate whose count reaches zero - without a single lint suppression or compiler bypass.

**Architecture:** Work crate by crate, smallest first. Each reduction task writes a failing safe-contract test, swaps the `unsafe` call for a safe API from a crate already in `Cargo.lock` (`rustix 1.1.6`, `nix`, `signal-hook 0.3.18`, `chrono 0.4.45`, `sysinfo 0.33.1`, `crossterm 0.29.0`) or removes the operation after a measurement, then proves the crate's tests still pass and the integrity recount dropped. Crates whose Windows/macOS boundary has no verified safe wrapper keep their sites, but every retained site gets a contract test and stays behind a safe wrapper. No `#[allow]` is ever added; a crate gains `#![forbid(unsafe_code)]` only when its own unsafe count is zero.

**Tech Stack:** Rust 1.99.1 (pinned by `rust-toolchain.toml`), Cargo, `libc`/`windows-sys` at the boundary, `rustix`/`nix`/`signal-hook`/`chrono`/`sysinfo`/`crossterm` as safe wrappers, the repo integrity ratchet (`scripts/integrity/check-integrity.mjs`).

**Spec:** `docs/consolidation/audits/unsafe-boundary-register.md` (final recount 2026-12-10: 85 operations / 109 literal occurrences) plus the root `AGENTS.md` strict-build and Phoenix Guard rules.

## Global Constraints

- Never add `#[allow(...)]`, `#[expect(...)]`, a lint-level override, `RUSTFLAGS=-A...`, or any other suppression; Phoenix Guard blocks it.
- Never add `unsafe`, `transmute`, unchecked operations, or a panic path to make a wrapper compile.
- Every retained `unsafe` block keeps its `// SAFETY:` invariant and lives behind a safe (non-`unsafe`) public API.
- No new dependency unless it is already in `Cargo.lock` or passes `deny.toml` (licenses, advisories, sources, no build-script surprises); never add an embedded database feature.
- Do not modify `phoenix.toml`, `.env`, or `operator.toml`; propose patches instead.
- All Cargo commands run with `$env:CARGO_TARGET_DIR = "C:\phx-t"` and `-j 1`.
- Tests are never weakened or skipped; each replacement keeps the existing tests green and adds one test that pins the safe contract.
- `crates/contracts/phoenix-agent-types-platform` is a standalone workspace root (not a member of the root workspace): run its Cargo commands from that directory.
- This host is Windows. Code under `#[cfg(unix)]` is not type-checked or run by a Windows build. Each Unix-only task therefore also runs a cross-target check when the target is installed, and otherwise records the item as unverified with the reason.

## Review Focus

1. **Signal delivery to pid 0 or a recycled pid** - `kill(0, SIGTERM)` signals the caller's own process group; a safe wrapper must reject 0 and out-of-range ids before the syscall, not after.
2. **Process-wide environment mutation in tests** - two tests setting `HOME` concurrently corrupt each other; the safe replacement must remove the mutation, not just serialize it again.
3. **Terminal attributes on a non-tty or closed descriptor** - `tcgetattr`/`tcsetattr` must return `None`/`false`, never panic or assume a live terminal.
4. **Win32 handle ownership on error paths** - a handle returned by `CreateProcessAsUserW`/`OpenProcess` must be adopted before any fallible step or it leaks on early return.
5. **Allocator tuning removal** - deleting `malloc_trim`/`mallopt` changes RSS under long sessions; the plan keeps a measurement gate and a rollback criterion instead of assuming it is free.

---

## Task 1: Baseline evidence and register snapshot

**Files:**
- Modify: `docs/consolidation/audits/unsafe-boundary-register.md` (section 5 scoreboard only)

**Interfaces:**
- Consumes: nothing.
- Produces: the recorded baseline (96 literal occurrences: 93 block/fn/impl + 3 `unsafe extern`) that every later task compares against.

- [ ] **Step 1: Recount unsafe literals**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
rg --count-matches 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates -g '*.rs'
rg --count-matches 'unsafe\s+extern' crates -g '*.rs'
```

Expected: the first command sums to 93, the second to 3, total 96 (9 crates). Anything else means the tree moved; record the new numbers before proceeding.

- [ ] **Step 2: Run the integrity ratchet**

Run: `node scripts/integrity/check-integrity.mjs`
Expected: exit 0 (inventory is at or below the 137-site baseline).

- [ ] **Step 3: Run the workspace check gate**

Run: `cargo check --workspace --all-targets -j 1`
Expected: exit 0.

- [ ] **Step 4: Update the register scoreboard**

In section 5, replace the `unsafe` row's "Current" cell with `96 literal occurrences (93 block/fn/impl + 3 unsafe extern), 9 crates, recounted 2026-12-12` and note that this snapshot is source-counted; the operation grouping is re-read in Task 16.

- [ ] **Step 5: Commit**

```powershell
git add docs/consolidation/audits/unsafe-boundary-register.md
git commit -m "docs: record the 96-literal unsafe baseline"
```

---

## Phase 1 - Pure refactors (no dependency changes)

## Task 2: Inject the environment into `dirs.rs` tests

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/dirs.rs:137-172` (test module) and the `home_dir`/`agent_dir` functions (lines 3-35)
- Test: same file, `mod tests`

**Interfaces:**
- Consumes: nothing.
- Produces: `fn home_dir_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf>` and `fn agent_dir_from(lookup: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf>`; the existing public `home_dir()`/`agent_dir()` become one-line wrappers over `|name| std::env::var_os(name)`.

- [ ] **Step 1: Write the failing pure tests**

In `mod tests`, delete `ENV_LOCK`, `set_env` and `with_env`, and rewrite the existing cases as, for example:

```rust
#[test]
#[cfg(unix)]
fn agent_dir_env_override_expands_tilde() {
    let env = |name: &str| match name {
        "HOME" => Some(std::ffi::OsString::from("/home/tester")),
        "PHOENIX_CODING_AGENT_DIR" => Some(std::ffi::OsString::from("~/state")),
        _ => None,
    };
    assert_eq!(agent_dir_from(env), Some(PathBuf::from("/home/tester/state")));
}
```

Keep every existing assertion value. Convert each `with_env` case the same way (one closure per case).

- [ ] **Step 2: Run the tests to verify they fail**

Run from `crates/contracts/phoenix-agent-types-platform`: `cargo test -j 1`
Expected: compile error - `home_dir_from`/`agent_dir_from` not found.

- [ ] **Step 3: Implement the injected lookup**

```rust
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from(|name| std::env::var_os(name))
}

fn home_dir_from(lookup: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> { /* moved body */ }

#[must_use]
pub fn agent_dir() -> Option<PathBuf> {
    agent_dir_from(|name| std::env::var_os(name))
}

fn agent_dir_from(lookup: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> { /* moved body */ }
```

`resolved_home`/`expand_tilde` keep using the real environment; only the two tested functions take the lookup. Do not add a mutex or any `unsafe`.

- [ ] **Step 4: Run the tests to verify they pass**

Run from `crates/contracts/phoenix-agent-types-platform`: `cargo test -j 1`
Expected: PASS, same number of tests as before.

- [ ] **Step 5: Confirm the file has no unsafe**

Run: `rg -n 'unsafe' crates/contracts/phoenix-agent-types-platform/src/platform/dirs.rs`
Expected: no matches.

- [ ] **Step 6: Commit**

```powershell
git add crates/contracts/phoenix-agent-types-platform/src/platform/dirs.rs
git commit -m "refactor(agent-types-platform): inject the environment into dir tests"
```

## Task 3: Replace runtime allocator tuning in `memory_release.rs`

**Files:**
- Modify: `crates/contracts/phoenix-agent-types/src/memory_release.rs`
- Modify: `crates/plugins/desktop/phoenix-agent-terminal-ui/src/interactive/run.rs:1493`, `src/view/lazy.rs:597`, `src/session_ui/lifecycle.rs:439`
- Modify: `crates/contracts/phoenix-agent-types/src/lib.rs` (remove the deleted re-exports, if any)

**Interfaces:**
- Consumes: nothing.
- Produces: `memory_release` keeps at most `trim_freed_heap_if_large(bytes: usize)`, or the module is deleted entirely; no public function may reference allocator FFI.

- [ ] **Step 1: Find every consumer**

Run: `rg -n 'cap_thread_arenas|trim_freed_heap' crates -g '*.rs'`
Expected: `cap_thread_arenas` has no caller outside `memory_release.rs`; `trim_freed_heap` is called from the three terminal-ui sites above.

- [ ] **Step 2: Delete the arena tuning and document the environment knob**

Remove `cap_thread_arenas` and its test call. Add a module doc line: "glibc arena count is configured at process start with `MALLOC_ARENA_MAX`; Phoenix does not tune it at runtime." The default remains glibc's own behavior.

- [ ] **Step 3: Measure the trim before deleting it**

On a Linux/gnu host (CI or the isolated DB host is not needed), run this ad-hoc measurement twice (once with the trim calls, once without) in release mode:

```bash
cargo test -p phoenix-agent-types --release trimming_the_heap_is_safe_at_and_above_the_threshold -- --nocapture
/usr/bin/time -v cargo test -p phoenix-agent-types --release trimming_the_heap_is_safe_at_and_above_the_threshold 2>&1 | grep Maximum
```

Expected decision rule: if peak RSS is within 5% between the two runs, delete `trim_freed_heap*` and the three call sites; if it is more than 5% lower with the trim, keep `trim_freed_heap` as the single documented FFI operation and delete only the arena tuning.

- [ ] **Step 4: Apply the decision**

Default (measurement unavailable or within 5%): delete the three terminal-ui calls and the whole `memory_release` module, then update any `pub use`. If the trim is retained: keep one `// SAFETY:` block around `malloc_trim` and no other unsafe in the crate.

- [ ] **Step 5: Run the crate tests**

Run: `cargo test -p phoenix-agent-types -j 1` and `cargo test -p phoenix-agent-terminal-ui -j 1`
Expected: PASS (if the module was deleted, the memory-release tests are deleted with it because the API is gone - record that deletion explicitly in the commit message).

- [ ] **Step 6: Add `#![forbid(unsafe_code)]` only if the count is zero**

Run: `rg -c 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates/contracts/phoenix-agent-types/src`
Expected: no matches in the default path. If so, add `#![forbid(unsafe_code)]` to `crates/contracts/phoenix-agent-types/src/lib.rs`.

- [ ] **Step 7: Commit**

```powershell
git add crates/contracts/phoenix-agent-types crates/plugins/desktop/phoenix-agent-terminal-ui
git commit -m "refactor(agent-types): drop runtime allocator tuning"
```

## Task 4: Remove environment mutation from the `tests/cfg` fixture

**Files:**
- Modify: `tests/cfg/crates/phoenix-terminal-workspace/src/color_support_tests_1.rs:15-20`

**Interfaces:**
- Consumes: nothing.
- Produces: the fixture calls a pure lookup instead of `std::env::set_var`.

- [ ] **Step 1: Read the fixture and its production target**

Read the file and locate the function under test (the `NO_COLOR`/`CLICOLOR`-style lookup it exercises). If the production function reads the process environment directly, add an injected-lookup overload in the owning crate exactly as in Task 2, then use it here.

- [ ] **Step 2: Replace the `unsafe` blocks**

Delete the `set_var`/`remove_var` arms and pass a closure that returns the desired values; keep every asserted outcome.

- [ ] **Step 3: Verify the fixture still compiles and has no unsafe**

Run: `rg -n 'unsafe' tests/cfg/crates/phoenix-terminal-workspace/src/color_support_tests_1.rs` (expected: no matches), then compile the owning crate: `cargo check -p phoenix-agent-terminal-ui --all-targets -j 1` (or the crate that owns the fixture; confirm with its `Cargo.toml`).

Expected: exit 0.

- [ ] **Step 4: Commit**

```powershell
git add tests/cfg/crates/phoenix-terminal-workspace/src/color_support_tests_1.rs
git commit -m "test: stop mutating the process environment in the color fixture"
```

---

## Phase 2 - Safe wrappers from crates already in `Cargo.lock`

## Task 5: `phoenix-tui-palette` - `libc::poll` to `rustix::event::poll` (1 -> 0, add forbid)

**Files:**
- Modify: `crates/plugins/desktop/phoenix-tui-palette/Cargo.toml` (`[target.'cfg(unix)'.dependencies]`: replace `libc` with `rustix = { version = "1.1", features = ["event"] }` if `libc` has no other use)
- Modify: `crates/plugins/desktop/phoenix-tui-palette/src/palette/osc11.rs:321-335`
- Modify: `crates/plugins/desktop/phoenix-tui-palette/src/lib.rs` (add the forbid attribute)
- Test: `crates/plugins/desktop/phoenix-tui-palette/src/palette/osc11_tests.rs`

**Interfaces:**
- Consumes: `rustix 1.1.6` (already in `Cargo.lock`).
- Produces: `fn poll_timeout_millis(timeout: Duration) -> i32` (pure, portable) and `fn wait_readable(fd: BorrowedFd<'_>, timeout: Duration) -> bool` (Unix).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn poll_timeout_millis_rounds_up_and_clamps() {
    assert_eq!(poll_timeout_millis(std::time::Duration::ZERO), 1);
    assert_eq!(poll_timeout_millis(std::time::Duration::from_millis(5)), 5);
    assert_eq!(poll_timeout_millis(std::time::Duration::from_nanos(1)), 1);
    assert_eq!(poll_timeout_millis(std::time::Duration::from_secs(u64::MAX)), i32::MAX);
}

#[cfg(unix)]
#[test]
fn wait_readable_reports_timeout_then_readiness() {
    use std::os::fd::AsFd;
    let (reader, mut writer) = std::io::pipe().expect("create an isolated pipe");
    assert!(!wait_readable(reader.as_fd(), std::time::Duration::from_millis(1)));
    std::io::Write::write_all(&mut writer, b"x").expect("write one byte");
    assert!(wait_readable(reader.as_fd(), std::time::Duration::from_millis(100)));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p phoenix-tui-palette -j 1`
Expected: compile error - `poll_timeout_millis` not found.

- [ ] **Step 3: Implement**

```rust
fn poll_timeout_millis(timeout: std::time::Duration) -> i32 {
    i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX).max(1)
}

#[cfg(unix)]
fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, timeout: std::time::Duration) -> bool {
    let mut pollfds = [rustix::event::PollFd::new(fd, rustix::event::PollFlags::IN)];
    let millis = poll_timeout_millis(timeout);
    // rustix 1.1.6: `Timespec { tv_sec: Secs, tv_nsec: Nsecs }` (docs.rs), and
    // `PollFd::new`/`poll`/`revents` are safe functions.
    let timespec = rustix::time::Timespec {
        tv_sec: i64::from(millis / 1000),
        tv_nsec: u32::try_from(millis % 1000).unwrap_or(0) * 1_000_000,
    };
    rustix::event::poll(&mut pollfds, Some(&timespec))
        .is_ok_and(|ready| ready > 0 && pollfds[0].revents().contains(rustix::event::PollFlags::IN))
}
```

At the call site pass `reader.as_fd()` (the reader owns a `File`/fd). Add `time` to the rustix feature list if the compiler asks for it.

- [ ] **Step 4: Run to verify pass**

Run: `cargo test -p phoenix-tui-palette -j 1`
Expected: PASS on Unix. On this Windows host the Unix test is not compiled; run `cargo check --target x86_64-unknown-linux-gnu -p phoenix-tui-palette -j 1` if `rustup target list --installed` contains that target, otherwise record it as unverified.

- [ ] **Step 5: Add forbid and confirm zero unsafe**

Run: `rg -c 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates/plugins/desktop/phoenix-tui-palette/src`
Expected: no matches. Then add `#![forbid(unsafe_code)]` at the top of `lib.rs`.

- [ ] **Step 6: Commit**

```powershell
git add crates/plugins/desktop/phoenix-tui-palette
git commit -m "refactor(tui-palette): poll through rustix"
```

## Task 6: `phoenix-supervisor` - `libc::kill` to `rustix::process::kill_process` (2 -> 1)

**Files:**
- Modify: `crates/hosts/phoenix-supervisor/Cargo.toml` (`[target.'cfg(unix)'.dependencies]`: `rustix = { version = "1.1", features = ["process"] }`)
- Modify: `crates/hosts/phoenix-supervisor/src/process.rs:154-171`
- Test: `crates/hosts/phoenix-supervisor/src/process.rs` `mod tests` (`#[cfg(all(test, unix))]`)

**Interfaces:**
- Consumes: `rustix 1.1.6`.
- Produces: `fn checked_pid(pid: u32) -> std::io::Result<rustix::process::Pid>` and `fn signal_pid(pid: u32, signal: rustix::process::Signal) -> std::io::Result<()>`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
#[cfg(unix)]
fn pid_zero_and_out_of_range_are_rejected_before_signalling() {
    assert!(checked_pid(0).is_err());
    assert!(checked_pid(u32::MAX).is_err());
    assert!(checked_pid(1).is_ok());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p phoenix-supervisor checked_pid -j 1`
Expected: compile error - `checked_pid` not found.

- [ ] **Step 3: Implement**

```rust
#[cfg(unix)]
fn checked_pid(pid: u32) -> std::io::Result<rustix::process::Pid> {
    if pid == 0 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "0 is not a process id"));
    }
    let raw = i32::try_from(pid).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{pid} is not a valid process id")))?;
    rustix::process::Pid::from_raw(raw)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{pid} is not a valid process id")))
}
```

`signal_pid` calls `rustix::process::kill_process(checked_pid(pid)?, signal)` and maps the error with `std::io::Error::from(err)`. Replace `libc::SIGTERM`/`SIGKILL` with `rustix::process::Signal::TERM`/`KILL`.

- [ ] **Step 4: Run the tests**

Run: `cargo test -p phoenix-supervisor -j 1`
Expected: PASS on Windows for the portable tests; the Unix tests are not compiled here - cross-check as in Task 5 and record the result.

- [ ] **Step 5: Confirm the remaining count**

Run: `rg -n 'unsafe' crates/hosts/phoenix-supervisor/src/process.rs`
Expected: exactly the `GenerateConsoleCtrlEvent` block (one literal) with its SAFETY comment.

- [ ] **Step 6: Commit**

```powershell
git add crates/hosts/phoenix-supervisor
git commit -m "refactor(supervisor): signal processes through rustix"
```

## Task 7: `phoenix-agent-types-platform` - termios to `nix` (19 -> 17)

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/Cargo.toml` (`[target.'cfg(unix)'.dependencies]`: `nix = { version = "0.31", features = ["term"] }`)
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/terminal.rs:70-87`
- Test: same file, `mod tests`

**Interfaces:**
- Consumes: `nix 0.31.3` - `nix::sys::termios::Termios` implements `From<libc::termios>` and `From<Termios> for libc::termios` safely (verified on docs.rs), and `tcgetattr`/`tcsetattr` are safe functions.
- Produces: `fn read_attrs(fd: RawFd) -> Option<nix::sys::termios::Termios>` and `fn write_attrs(fd: RawFd, attrs: &nix::sys::termios::Termios) -> bool` (signatures unchanged except the attrs type).

- [ ] **Step 1: Update the existing tests to the nix type**

The tests keep every current assertion; `attrs_with` now returns the nix type:

```rust
fn attrs_with(lflag: libc::tcflag_t) -> nix::sys::termios::Termios {
    nix::sys::termios::Termios::from(libc::termios { /* the existing literal, unchanged */ })
}
```

`cooked` and `make_sane` keep operating on `libc::termios` for the pure logic; convert at the boundary with `.into()`.

- [ ] **Step 2: Run to verify failure**

Run from `crates/contracts/phoenix-agent-types-platform`: `cargo test -j 1`
Expected: compile error - `nix` is not a dependency yet.

- [ ] **Step 3: Implement the boundary**

```rust
#[cfg(unix)]
fn read_attrs(fd: RawFd) -> Option<nix::sys::termios::Termios> {
    nix::sys::termios::tcgetattr(fd).ok()
}

#[cfg(unix)]
fn write_attrs(fd: RawFd, attrs: &nix::sys::termios::Termios) -> bool {
    nix::sys::termios::tcsetattr(fd, nix::sys::termios::SetArg::TCSANOW, attrs).is_ok()
}
```

`restart_output`/`ensure_cooked_tty` convert the obtained `Termios` into `libc::termios`, run the existing pure logic, and convert back before writing. Behavior must be byte-identical; no `unsafe` remains in the file.

- [ ] **Step 4: Run the tests**

Run from `crates/contracts/phoenix-agent-types-platform`: `cargo test -j 1`
Expected: PASS on Unix; on Windows the Unix tests do not compile. Cross-check with the Linux target if installed, otherwise record the item as unverified.

- [ ] **Step 5: Confirm the file has no unsafe**

Run: `rg -n 'unsafe' crates/contracts/phoenix-agent-types-platform/src/platform/terminal.rs`
Expected: no matches.

- [ ] **Step 6: Commit**

```powershell
git add crates/contracts/phoenix-agent-types-platform
git commit -m "refactor(agent-types-platform): termios through nix"
```

## Task 8: `phoenix-agent-types-platform` - local time formatting to `chrono` (17 -> 15)

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/Cargo.toml` (`chrono = { version = "0.4", default-features = false, features = ["clock"] }`; this crate is its own workspace root, so the dependency audit applies here)
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/process.rs:34-71`
- Test: same file, `mod tests`

**Interfaces:**
- Consumes: `chrono 0.4.45`.
- Produces: `fn format_start_time(epoch_seconds: i64) -> String` (pure; the exact `%c`-equivalent text is pinned by the test).

- [ ] **Step 1: Pin the current output with a failing test**

Before changing the code, capture the current `ps`-style string for a fixed timestamp on this host, for example `epoch_seconds = 1_700_000_000`, and write:

```rust
#[test]
fn start_time_keeps_the_locale_independent_format() {
    assert_eq!(format_start_time(1_700_000_000), "<captured %c string>");
}
```

Use the value the current C call returns (run the existing code once and copy it). `%c` is locale-dependent, so pass `LC_ALL=C` when capturing; document that the new implementation is locale-independent.

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p phoenix-agent-types-platform format_start_time -j 1` (from the crate directory)
Expected: compile error - `format_start_time` not found.

- [ ] **Step 3: Implement with chrono**

```rust
fn format_start_time(epoch_seconds: i64) -> String {
    chrono::DateTime::from_timestamp(epoch_seconds, 0)
        .map(|utc| utc.naive_utc().format("%a %b %e %H:%M:%S %Y").to_string())
        .unwrap_or_default()
}
```

Match the captured string's exact field order; adjust the format string until the test passes, not the assertion. Use UTC (`TZ=UTC` was forced by the surrounding `ps` path on non-Apple Unix), keeping behavior consistent.

- [ ] **Step 4: Run the tests**

Run from the crate directory: `cargo test -j 1`
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/contracts/phoenix-agent-types-platform
git commit -m "refactor(agent-types-platform): format process start time with chrono"
```

## Task 9: `phoenix-agent-types-platform` - signals to rustix/signal-hook (15 -> 13)

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/process.rs:170-200` and the SIGINT test at ~657
- Modify: `Cargo.toml` (add `signal-hook = "0.3"` and `rustix` with `process`/`signal` features under `cfg(unix)`)

**Interfaces:**
- Consumes: `rustix 1.1.6`, `signal-hook 0.3.18`.
- Produces: `fn send_signal(pid: u32, signal: rustix::process::Signal) -> io::Result<()>` (same zero/range checks as Task 6) and `fn set_sigint_ignored(ignored: bool) -> io::Result<()>`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
#[cfg(unix)]
fn signal_helpers_reject_pid_zero() {
    assert!(send_signal(0, rustix::process::Signal::TERM).is_err());
}
```

- [ ] **Step 2: Run to verify failure** - `cargo test -p phoenix-agent-types-platform send_signal -j 1`; expected compile error.

- [ ] **Step 3: Implement**

`send_signal` calls `rustix::process::kill_process(Pid::from_raw(...)?, signal)`. For the SIGINT shield, use `signal_hook::flag::register(SIGINT, Arc<AtomicBool>)` (safe) and unregister by `signal_hook::low_level::unregister(id)`; if the current code restores the previous disposition instead of ignoring, keep the test-only restore as one documented FFI block rather than inventing behavior.

- [ ] **Step 4: Run the tests** - from the crate directory: `cargo test -j 1`; expected PASS on Unix.

- [ ] **Step 5: Commit**

```powershell
git add crates/contracts/phoenix-agent-types-platform
git commit -m "refactor(agent-types-platform): signal helpers through rustix"
```

## Task 10: `phoenix-agent-types-platform` - Apple executable path through `sysinfo` (13 -> 12)

**Files:**
- Modify: `crates/contracts/phoenix-agent-types-platform/src/platform/process.rs:98-126` (the `target_vendor = "apple"` arm only)
- Modify: `Cargo.toml` (`sysinfo = "0.33"` under `cfg(unix)`; already in the root lock, audited again for this standalone workspace)

**Interfaces:**
- Consumes: `sysinfo 0.33.1` (`System::new_all()`, `Process::exe() -> Option<&Path>`).
- Produces: `pub fn process_executable_path(pid: u32) -> Option<PathBuf>` keeps its exact signature and returns `None` for pid 0.

- [ ] **Step 1: Characterize the current behavior with a test**

```rust
#[test]
fn executable_path_of_this_process_matches_current_exe() {
    let pid = std::process::id();
    let expected = std::env::current_exe().expect("current exe");
    let found = process_executable_path(pid).expect("this process is visible");
    assert_eq!(
        std::fs::canonicalize(found).expect("canonical"),
        std::fs::canonicalize(expected).expect("canonical")
    );
}
```

This test passes today on Windows, Linux and macOS; it is the parity gate, not a red test.

- [ ] **Step 2: Run it on the current tree**

Run from the crate directory: `cargo test executable_path_of_this_process -j 1`
Expected: PASS (Windows here; macOS via CI).

- [ ] **Step 3: Replace only the Apple `proc_pidpath` arm**

Keep the pid-0 guard first, build `System::new_all()` (or reuse `System::new_with_specifics` for one process), find `sys.process(sysinfo::Pid::from_u32(pid))`, and return `process.exe().map(Path::to_path_buf)`. Keep the Linux `/proc` arm and the Win32 arm unchanged. Do **not** touch the Darwin `sysctl`/`kinfo_proc` path in this task: it backs `process_start_id` and the zombie check, whose string format is persisted process identity - replacing it needs a migration decision, not a refactor.

- [ ] **Step 4: Run the tests**

Run from the crate directory: `cargo test -j 1`
Expected: PASS on the platforms above; `rg -c 'unsafe' src/platform/process.rs` drops by exactly one.

- [ ] **Step 5: Commit**

```powershell
git add crates/contracts/phoenix-agent-types-platform
git commit -m "refactor(agent-types-platform): Apple executable path through sysinfo"
```

## Task 11: `phoenix-security` - `prctl`/`setrlimit` through `nix` (5 -> 3)

**Files:**
- Modify: `crates/platform/security/phoenix-security/Cargo.toml` (`[target.'cfg(unix)'.dependencies]`: `nix = { version = "0.31", features = ["process", "resource"] }`)
- Modify: `crates/platform/security/phoenix-security/src/process_hardening/mod.rs:41, 100`
- Test: same file, `mod tests`

**Interfaces:**
- Consumes: `nix 0.31.3` (already in `Cargo.lock`).
- Produces: `fn disable_dumping() -> std::io::Result<()>` and `fn limit_core_size() -> std::io::Result<()>` keep their signatures.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
#[cfg(all(target_os = "linux"))]
fn hardening_helpers_report_success() {
    assert!(disable_dumping().is_ok());
    assert!(limit_core_size().is_ok());
}
```

- [ ] **Step 2: Run to verify failure** - `cargo test -p phoenix-security hardening_helpers -j 1`; expected compile error.

- [ ] **Step 3: Implement**

`nix::sys::prctl::set_dumpable(false)` replaces `prctl(PR_SET_DUMPABLE, 0)`; `nix::sys::resource::setrlimit(nix::sys::resource::Resource::RLIMIT_CORE, soft, hard)` replaces `setrlimit`. Read the current soft/hard values with the matching safe getter first; keep behavior identical.

- [ ] **Step 4: Run the tests** - `cargo test -p phoenix-security -j 1`; expected PASS on the applicable platforms.

- [ ] **Step 5: Confirm the remaining sites** - `rg -n 'unsafe' crates/platform/security/phoenix-security/src`; expected: `ptrace`, the pre-main `env::remove_var`, and the bubblewrap entry point.

- [ ] **Step 6: Commit**

```powershell
git add crates/platform/security/phoenix-security
git commit -m "refactor(security): process hardening through nix"
```

## Task 12: `phoenix-unified-exec` - POSIX process-group signal through rustix (8 -> 7)

**Files:**
- Modify: `crates/plugins/tools/phoenix-unified-exec/Cargo.toml` (`rustix` with `process` under `cfg(unix)`)
- Modify: `crates/plugins/tools/phoenix-unified-exec/src/process.rs:48-62`
- Test: existing process-tree tests

**Interfaces:**
- Consumes: `rustix 1.1.6`.
- Produces: `fn kill_process_group(pgid: i32, signal: rustix::process::Signal) -> std::io::Result<()>`.

- [ ] **Step 1: Add the failing guard test**

```rust
#[cfg(unix)]
#[test]
fn process_group_zero_is_rejected() {
    assert!(kill_process_group(0, rustix::process::Signal::KILL).is_err());
}
```

- [ ] **Step 2: Run to verify failure** - `cargo test -p phoenix-unified-exec process_group_zero -j 1`; expected compile error.

- [ ] **Step 3: Implement** with `rustix::process::Pid::from_raw(-pgid)` (rejecting 0 and non-positive groups first) and `rustix::process::kill_process`. Keep the Windows job-object blocks unchanged.

- [ ] **Step 4: Run the tests** - `cargo test -p phoenix-unified-exec -j 1`; expected PASS on Windows for the job-object tests, Unix tests only via cross-check.

- [ ] **Step 5: Commit**

```powershell
git add crates/plugins/tools/phoenix-unified-exec
git commit -m "refactor(unified-exec): process-group signal through rustix"
```

---

## Phase 3 - Dependency-gated reduction

## Task 13: `phoenix-computer` - evaluate `xcap`/`enigo` (21 -> 5 only if the audit passes)

**Files:**
- Modify (conditionally): `crates/plugins/tools/phoenix-computer/Cargo.toml`, `src/computer_windows.rs`
- Test: `crates/plugins/tools/phoenix-computer/src/computer_windows.rs` `mod tests`

**Interfaces:**
- Consumes: `xcap` (screen capture) and `enigo` (synthetic input) **only if** they pass the dependency audit.
- Produces: unchanged public `Computer` behavior; the Windows FFI module keeps only window enumeration if the crates are adopted.

- [ ] **Step 1: Audit the two crates before touching code**

Run: `cargo deny check licenses advisories sources bans` after adding them to a scratch manifest, and inspect `cargo tree -p xcap`, `cargo tree -p enigo` for duplicate `windows` versions, build scripts and GPL-style licenses. Expected: pass. If either fails, stop this task, record the exact failure in the register and keep the current FFI (no code change).

- [ ] **Step 2: Record the parity gate before changing code**

Run: `cargo test -p phoenix-computer -j 1`
Expected: PASS. Save the test count - the safe implementation must keep every one of those tests green; no new test is needed for an internal implementation swap, and no existing assertion may change.

- [ ] **Step 3: Adopt one concern at a time**

First capture: replace the GDI capture blocks (`BitBlt`/`GetDIBits` and the DC/bitmap release) with `xcap::Monitor`, keep the same public return type and error mapping, then run `cargo test -p phoenix-computer -j 1` and commit. Then input: replace `SendInput`/`SetCursorPos`/`SetForegroundWindow` with `enigo::Enigo`, run the helper tests, commit. Never delete the FFI arm until the safe arm passes the same tests.

- [ ] **Step 4: Recount and commit**

```powershell
rg -c 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates/plugins/tools/phoenix-computer/src
git add crates/plugins/tools/phoenix-computer
git commit -m "refactor(computer): use safe capture/input crates where audited"
```

If the audit failed, commit only the register note:
```powershell
git add docs/consolidation/audits/unsafe-boundary-register.md
git commit -m "docs: record why xcap/enigo cannot be adopted"
```

---

## Phase 4 - Containment of irreducible boundaries

## Task 14: `phoenix-sandbox` - prove the token/DACL boundary (22, no reduction)

**Files:**
- Modify: `crates/platform/security/phoenix-sandbox/src/windows.rs` (tests only, plus SAFETY gaps)
- Modify: `docs/consolidation/audits/unsafe-boundary-register.md` (section 2 entry)

**Interfaces:**
- Consumes: existing `adopt_owned_handle`, `LocalAllocation`, `OwnedSid` helpers.
- Produces: one test per operation group that exercises the safe wrapper, not the raw call.

- [ ] **Step 1: Write the failing error-path tests**

Add tests for (a) an invalid SID string returning `SandboxError::Backend` without leaking the SID, (b) a missing root path returning an error before any process is created, and (c) a DACL grant/revoke round trip on a temporary directory. Each test calls only the safe public API.

- [ ] **Step 2: Run to verify which fail** - `cargo test -p phoenix-sandbox -j 1`; expected: the new tests compile and exercise the wrappers; fix any test that reveals a real gap in the wrapper.

- [ ] **Step 3: Read every retained block**

For each `unsafe` block, confirm a `// SAFETY:` line names the invariant, the wrapper, and the scope. Add a missing one; do not reword an existing correct one.

- [ ] **Step 4: Re-run and commit**

```powershell
cargo test -p phoenix-sandbox -j 1
git add crates/platform/security/phoenix-sandbox docs/consolidation/audits/unsafe-boundary-register.md
git commit -m "test(sandbox): cover the Win32 security boundary wrappers"
```

## Task 15: `phoenix-outbound-proxy` - prove the WinHTTP/CFNetwork boundary (16, no reduction)

**Files:**
- Modify: `crates/platform/network/phoenix-outbound-proxy/src/outbound_proxy/windows.rs`, `macos.rs` (tests and SAFETY gaps)
- Modify: `docs/consolidation/audits/unsafe-boundary-register.md` (section 2 entry)

**Interfaces:**
- Consumes: existing `GlobalWideString`, `ProxyInfo` wrappers.
- Produces: tests for the null and error paths of each wrapper.

- [ ] **Step 1: Write the failing tests**

On Windows: `GlobalWideString` with a null pointer returns an empty string; `ProxyInfo` with a null `lpszProxy` returns an empty list; `WinHttpGetProxyForUrl` with an invalid URL returns an error (already covered - keep). On macOS: mark the CFNetwork tests `#[cfg(target_os = "macos")]` and compile-only here.

- [ ] **Step 2: Run** - `cargo test -p phoenix-outbound-proxy -j 1`; expected PASS on Windows after the fixes.

- [ ] **Step 3: Confirm no unsafe is unreachable from a safe API** - for each block, note the wrapper in the register; fix any block that leaks.

- [ ] **Step 4: Commit**

```powershell
git add crates/platform/network/phoenix-outbound-proxy docs/consolidation/audits/unsafe-boundary-register.md
git commit -m "test(outbound-proxy): cover the WinHTTP/CFNetwork boundary wrappers"
```

---

## Phase 5 - Close-out

## Task 16: Final recount, register, and ratchet update

**Files:**
- Modify: `docs/consolidation/audits/unsafe-boundary-register.md` (full recount)
- Modify: `scripts/integrity/integrity-baseline.json` (only through `--write`)

- [ ] **Step 1: Recount literals and crates**

```powershell
rg --count-matches 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates -g '*.rs'
rg --count-matches 'unsafe\s+extern' crates -g '*.rs'
rg -l '#!\[forbid\(unsafe_code\)\]' crates -g '*.rs' | Measure-Object
```

Expected after all tasks: total literals below 96, forbid roots at or above 157.

- [ ] **Step 2: Run the full gates, one at a time**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo rustc --workspace --all-targets -j 1 -- -D warnings
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS = "-D warnings"; cargo doc --workspace --no-deps -j 1
cargo check -p phoenix-cli --no-default-features -j 1
```

Expected: exit 0 for each. Also run `cargo test` in `crates/contracts/phoenix-agent-types-platform` because it is not part of the root workspace.

- [ ] **Step 3: Update the register**

Rewrite section 2's per-crate operation lists from the new source, and section 5's scoreboard. Every remaining site stays class A; list any task that could not be verified locally (Windows host, Unix-only code, targets not installed).

- [ ] **Step 4: Move the ratchet down**

Run: `node scripts/integrity/check-integrity.mjs --write`
Expected: exit 0 and a smaller baseline. Never run `--write` if the inventory grew.

- [ ] **Step 5: Commit**

```powershell
git add docs/consolidation/audits/unsafe-boundary-register.md scripts/integrity/integrity-baseline.json
git commit -m "chore: ratchet unsafe inventory after elimination round"
```
