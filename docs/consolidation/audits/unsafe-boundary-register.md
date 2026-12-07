# Unsafe-boundary register

Date: 2026-12-07. Read-only source audit: no `cargo` command was run and no
test was executed. Every "tested" verdict below means a test that exercises the
safe contract exists in the source; it is not a passing-test claim.

Baseline and triage trail:

- `AGENTS.md` ratchet baseline (2026-12-06): 137 `unsafe` sites and 1,177
  `allow`/`expect` attributes.
- Triage checkpoints: `cb918b01` (17 safe rewrites, documented FFI boundaries,
  TUI crates forbid), `abf3a30b` (group 2: `IsTerminal`, signal helper,
  duplicate kill), `b7a717a0` (CLI process-group wrapper), `ba9c9996`
  (`#![forbid(unsafe_code)]` batch).
- `docs/consolidation/DUPLICATION-REGISTER.md:175-180` records the checkpoint
  count 137 -> ~111. The exact count in this register is **122** (see
  "Counting rule").

## Counting rule and classes

A **site** is one `unsafe` keyword occurrence in code: an `unsafe { ... }`
block/expression, an `unsafe fn`, an `unsafe extern` block, or an
`unsafe extern "..." fn` type. `unsafe` in comments, doc text, string literals,
test names and `#![forbid(unsafe_code)]` is not a site.

The exact count differs from the checkpoint's ~111 because the checkpoint was
an approximate rolling measurement; its per-crate note (41 + 35 + 10 + 8 + 7 +
7 + 5 + 2 + 2 + 2 + 1 = 120) differs from this register on
`phoenix-agent-types-platform` (37 here, 35 in the note). This register counts
the two `unsafe extern` block declarations (`process.rs:344`,
`windows_console.rs:23`) as sites; the note appears not to. Site counts are
method-dependent, and the per-file line numbers below are authoritative.

**Class A** = an unavoidable platform/vendor boundary: an FFI/OS call, a C ABI
declaration or callback, a raw-pointer operation required by that ABI, or a
process-global/allocator operation that Rust exposes as `unsafe`. Every
remaining site is class A; no class B (safely rewritable) site remains after
the triage.

Column values:

- **SAFETY**: `yes` = a `// SAFETY:` comment at the site or a `# Safety`
  contract on the enclosing `unsafe fn`; `yes*` = function-level `# Safety`
  contract only, the internal FFI calls are not individually annotated.
- **Wrapper**: `yes` = the unsafe operation is reachable only through a safe
  (non-`unsafe`) API; `no` = no safe API exists; `n/a` = test-only code.
- **Test**: `yes` = a test in the source exercises the safe contract on the
  platform where the site compiles; `no` = none found; `n/a` = test-only code.

## 1. Site register

### phoenix-outbound-proxy - 41 sites

`crates/platform/network/phoenix-outbound-proxy/src/outbound_proxy/macos.rs`
(CFNetwork/CoreFoundation, macOS only) and `windows.rs` (WinHTTP, Windows only).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| macos.rs:48 | A | `CFStreamClientContext.retain` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:49 | A | `CFStreamClientContext.release` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:50 | A | `CFStreamClientContext.copy_description` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:56 | A | `CFProxyAutoConfigurationResultCallback` unsafe extern fn type | yes | yes | no |
| macos.rs:61 | A | `unsafe extern "C"` block: CFNetwork proxy globals and the three CFNetwork proxy functions | yes | yes | no |
| macos.rs:93 | A | read immutable CFNetwork global `kCFProxyTypeKey` | yes | yes | no |
| macos.rs:98 | A | read `kCFProxyHostNameKey` | yes | yes | no |
| macos.rs:103 | A | read `kCFProxyPortNumberKey` | yes | yes | no |
| macos.rs:108 | A | read `kCFProxyAutoConfigurationURLKey` | yes | yes | no |
| macos.rs:113 | A | read `kCFProxyAutoConfigurationJavaScriptKey` | yes | yes | no |
| macos.rs:118 | A | read `kCFProxyTypeNone` | yes | yes | no |
| macos.rs:123 | A | read `kCFProxyTypeHTTP` | yes | yes | no |
| macos.rs:128 | A | read `kCFProxyTypeHTTPS` | yes | yes | no |
| macos.rs:133 | A | read `kCFProxyTypeSOCKS` | yes | yes | no |
| macos.rs:138 | A | read `kCFProxyTypeAutoConfigurationURL` | yes | yes | no |
| macos.rs:143 | A | read `kCFProxyTypeAutoConfigurationJavaScript` | yes | yes | no |
| macos.rs:148 | A | read `kCFRunLoopDefaultMode` | yes | yes | no |
| macos.rs:215 | A | `CFNetworkCopyProxiesForURL` | yes | yes | no |
| macos.rs:226 | A | `CFArray::wrap_under_create_rule` adopts the returned array | yes | yes | no |
| macos.rs:300 | A | `CFNetworkExecuteProxyAutoConfigurationScript` | yes | yes | no |
| macos.rs:344 | A | `CFNetworkExecuteProxyAutoConfigurationURL` | yes | yes | no |
| macos.rs:377 | A | `CFRunLoopSource::wrap_under_create_rule` | yes | yes | no |
| macos.rs:390 | A | `CFRunLoopSourceInvalidate` | yes | yes | no |
| macos.rs:402 | A | `pac_result_callback` C callback (`unsafe extern "C" fn`) | yes | yes | no |
| macos.rs:409 | A | dereference `client` as `PacRunLoopState` in the callback | yes | yes | no |
| macos.rs:415 | A | `CFArray::wrap_under_get_rule` retains the callback array | yes | yes | no |
| macos.rs:465 | A | `CFGetTypeID`/`CFURLGetTypeID` on a dictionary value | yes | yes | no |
| macos.rs:468 | A | `CFURL::wrap_under_get_rule` | yes | yes | no |
| macos.rs:480 | A | `CFEqual` between a CFString and a CFNetwork constant | yes | yes | no |
| macos.rs:487 | A | `CFURLCreateWithString` | yes | yes | no |
| macos.rs:499 | A | `CFURL::wrap_under_create_rule` | yes | yes | no |
| windows.rs:142 | A | `WinHttpGetProxyForUrl` | yes | yes | no |
| windows.rs:195 | A | `WinHttpGetIEProxyConfigForCurrentUser` | yes | yes | no |
| windows.rs:256 | A | `wide_ptr_to_string` reads a WinHTTP-owned wide string | yes | yes | no |
| windows.rs:270 | A | `GlobalFree` frees the WinHTTP-allocated string | yes | yes | no |
| windows.rs:284 | A | `WinHttpOpen` | yes | yes | no |
| windows.rs:306 | A | `WinHttpCloseHandle` in `Drop` | yes | yes | no |
| windows.rs:338 | A | `unsafe fn wide_ptr_to_string` declaration | yes | yes | no |
| windows.rs:342 | A | `*ptr.add(len)` UTF-16 terminator scan | yes | yes | no |
| windows.rs:347 | A | `slice::from_raw_parts` over the scanned length | yes | yes | no |
| windows.rs:353 | A | `GetLastError` | yes | yes | no |

`windows_tests.rs` covers only `proxy_bypass_matches_origin`; no test exercises
the WinHTTP or CFNetwork wrappers.

### phoenix-agent-types-platform - 37 sites

`crates/contracts/phoenix-agent-types-platform/src/platform/`.

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:39 | A | zero-initialize `libc::tm` | yes | yes | yes |
| process.rs:42 | A | `gmtime_r` | yes | yes | yes |
| process.rs:48 | A | `strftime_l` | yes | yes | yes |
| process.rs:99 | A | `proc_pidpath` | yes | yes | yes |
| process.rs:156 | A | `kill(0, SIGTSTP)` | yes | yes | no |
| process.rs:173 | A | `signal(SIGINT, handler)` | yes | yes | yes |
| process.rs:186 | A | `signal(SIGINT, SIG_DFL)` | yes | yes | yes |
| process.rs:217 | A | `kill(pid, 0)` liveness probe | yes | yes | yes |
| process.rs:296 | A | zero-initialize `KinfoProc` | yes | yes | yes |
| process.rs:300 | A | `sysctl(KERN_PROC_PID)` | yes | yes | yes |
| process.rs:344 | A | `unsafe extern "system"` block: Win32 process APIs | yes | yes | yes |
| process.rs:367 | A | `OpenProcess` | yes | yes | yes |
| process.rs:374 | A | `CloseHandle` | yes | yes | yes |
| process.rs:384 | A | `QueryFullProcessImageNameW` | yes | yes | yes |
| process.rs:394 | A | `GetProcessTimes` | yes | yes | yes |
| process.rs:410 | A | `GetLastError` | yes | yes | yes |
| process.rs:414 | A | `GetExitCodeProcess` | yes | yes | yes |
| process.rs:553 | A | zero-initialize `libc::siginfo_t` (test) | yes | n/a | n/a |
| process.rs:557 | A | `waitid` (test) | yes | n/a | n/a |
| process.rs:584 | A | zero-initialize `libc::sigaction` (test) | yes | n/a | n/a |
| process.rs:587 | A | `sigaction` query (test) | yes | n/a | n/a |
| process.rs:615 | A | `signal` restore (test) | yes | n/a | n/a |
| terminal.rs:77 | A | zero-initialize `libc::termios` | yes | yes | no |
| terminal.rs:80 | A | `tcgetattr` | yes | yes | no |
| terminal.rs:87 | A | `tcsetattr` block | yes | yes | no |
| terminal.rs:106 | A | zero-initialize `libc::termios` | yes | yes | no |
| terminal.rs:109 | A | `tcgetattr` | yes | yes | no |
| terminal.rs:117 | A | `tcsetattr` | yes | yes | no |
| windows_console.rs:23 | A | `unsafe extern "system"` block: console APIs | yes | yes | yes |
| windows_console.rs:36 | A | `GetStdHandle` | yes | yes | yes |
| windows_console.rs:43 | A | `GetConsoleMode` | yes | yes | yes |
| windows_console.rs:49 | A | `SetConsoleMode` | yes | yes | yes |
| windows_console.rs:55 | A | `GetConsoleOutputCP` (test) | yes | n/a | n/a |
| windows_console.rs:61 | A | `GetConsoleCP` (test) | yes | n/a | n/a |
| dirs.rs:156 | A | `env::set_var`/`remove_var` under the test env lock | yes | n/a | n/a |
| dirs.rs:167 | A | restore environment values under the test env lock | yes | n/a | n/a |
| transport.rs:48 | A | zero-initialize `libc::sockaddr_un` to derive `MAX_SUN_PATH` | yes | yes | yes |

`process.rs` has platform-gated tests for identity, liveness, executable path
and the SIGINT shield; `windows_console.rs` has a Windows console test;
`transport.rs` tests the over-limit socket path. `terminal.rs` tests cover the
pure `cooked`/`make_sane` helpers, not the tty calls; `stop_own_process_group`
has no test.

### phoenix-sandbox - 10 sites

`crates/platform/security/phoenix-sandbox/src/windows.rs` (Windows only).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| windows.rs:159 | A | `OpenProcessToken`/`GetTokenInformation`/`CloseHandle` elevation probe | yes | yes | no |
| windows.rs:444 | A | call `spawn_restricted` from the safe run path | yes | yes | no |
| windows.rs:459 | A | `unsafe fn spawn_restricted` (SID conversion, cleanup) | yes | yes | no |
| windows.rs:492 | A | `unsafe fn spawn_restricted_inner` (restricted token, pipes, process, job) | yes* | yes | no |
| windows.rs:642 | A | `File::from_raw_handle` adopts the pipe read end | yes | yes | no |
| windows.rs:674 | A | `ensure_root_writable` block: SID allocation, ACE add, `LocalFree` | yes | yes | no |
| windows.rs:688 | A | `revoke_root_writable` block: SID allocation, ACE removal, `LocalFree` | yes | yes | no |
| windows.rs:699 | A | `unsafe fn sid_to_pointer` (`ConvertStringSidToSidW`) | yes | yes | no |
| windows.rs:714 | A | `unsafe fn ensure_ace` (DACL read/modify/write) | yes | yes | no |
| windows.rs:837 | A | `unsafe fn remove_aces` (DACL rewrite) | yes | yes | no |

No test in the crate exercises the Windows ACL, token or process-spawn paths.

### phoenix-computer - 8 sites

`crates/plugins/tools/phoenix-computer/src/computer_windows.rs` (Windows only).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| computer_windows.rs:15 | A | `capture` block: `EnumWindows`, title/rect queries, `GetForegroundWindow` | yes | yes | no |
| computer_windows.rs:27 | A | `on_window` unsafe extern "system" callback | yes | yes | no |
| computer_windows.rs:30 | A | `&mut *(state.0 as *mut State)` in the callback | yes | yes | no |
| computer_windows.rs:105 | A | desktop capture block: GDI DC/bitmap/`BitBlt`/`GetDIBits` | yes | yes | no |
| computer_windows.rs:210 | A | `perform` block: window rect, cursor, focus, input | yes | yes | no |
| computer_windows.rs:276 | A | `send_mouse` block: `SetCursorPos`/`SendInput` | yes | yes | no |
| computer_windows.rs:319 | A | `send_key` block: `SendInput` | yes | yes | no |
| computer_windows.rs:446 | A | unsafe extern fn type in the `EnumWindows` declaration | yes | yes | no |

The crate's tests cover the platform-independent `computer.rs` decision layer,
not the Windows FFI.

### phoenix-security - 7 sites

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process_hardening/mod.rs:41 | A | `prctl(PR_SET_DUMPABLE, 0)` | yes | yes | no |
| process_hardening/mod.rs:59 | A | `prctl(PR_SET_DUMPABLE, 0)` | yes | yes | no |
| process_hardening/mod.rs:78 | A | `ptrace(PT_DENY_ATTACH)` | yes | yes | no |
| process_hardening/mod.rs:101 | A | `setrlimit(RLIMIT_CORE)` | yes | yes | no |
| process_hardening/mod.rs:121 | A | `env::remove_var` during pre-main hardening | yes | yes | no |
| bin/bwrap.rs:11 | A | `unsafe extern "C"` block: `bwrap_main` | yes | no | no |
| bin/bwrap.rs:30 | A | call `bwrap_main` | yes | no | no |

`process_hardening` tests cover only `env_keys_with_prefix`. The bubblewrap
binary entry point has no safe library API and no test.

### phoenix-vitals - 7 sites

`crates/plugins/diagnostics/phoenix-vitals/src/lib.rs` (Windows module).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| lib.rs:879 | A | `OpenProcess` | yes | yes | yes |
| lib.rs:882 | A | `GetLastError` | yes | yes | yes |
| lib.rs:891 | A | `GetExitCodeProcess` | yes | yes | yes |
| lib.rs:894 | A | `CloseHandle` | yes | yes | yes |
| lib.rs:915 | A | `OpenProcess` | yes | yes | yes |
| lib.rs:924 | A | `QueryFullProcessImageNameW` | yes | yes | yes |
| lib.rs:926 | A | `CloseHandle` | yes | yes | yes |

`the_own_process_has_a_name` and `pid_zero_never_has_a_name` exercise
`process_name`/`process_exists` (and therefore every site) on Windows.

### phoenix-unified-exec - 5 sites

`crates/plugins/tools/phoenix-unified-exec/src/process.rs`.

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:34 | A | `TerminateJobObject` | yes | yes | yes |
| process.rs:46 | A | `kill(-pgid, SIGKILL)` | yes | yes | yes |
| process.rs:78 | A | `JobHandle::create_for` block: `CreateJobObjectW`, `SetInformationJobObject`, `OpenProcess`, `AssignProcessToJobObject`, `CloseHandle` | yes | yes | yes |
| process.rs:123 | A | `CloseHandle` in `Drop` | yes | yes | yes |
| process.rs:196 | A | `kill(-pid, 0)` probe (test) | yes | n/a | n/a |

`terminate_kills_the_assigned_tree_and_drop_is_idempotent` (Windows) and
`terminate_kills_every_process_in_the_group` (Unix) exercise attach,
terminate and drop.

### phoenix-agent-types - 2 sites

`crates/contracts/phoenix-agent-types/src/memory_release.rs` (Linux/glibc only;
the functions are no-ops elsewhere).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| memory_release.rs:6 | A | `mallopt(M_ARENA_MAX, 8)` | yes | yes | yes |
| memory_release.rs:16 | A | `malloc_trim(0)` | yes | yes | yes |

The tests run the calls on `linux/gnu`; on other targets the safe contract is
the documented no-op.

### phoenix-supervisor - 2 sites

`crates/hosts/phoenix-supervisor/src/process.rs`.

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:165 | A | `kill(pid, signal)` | yes | yes | yes |
| process.rs:234 | A | `GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid)` | yes | yes | no |

The supervisor tests are `#[cfg(all(test, unix))]`; the Windows console-signal
path is untested.

### phoenix-tui-palette - 2 sites

`crates/plugins/desktop/phoenix-tui-palette/src/palette/osc11.rs` (Unix only).

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| osc11.rs:302 | A | `libc::read` one terminal byte | yes | yes | yes |
| osc11.rs:329 | A | `libc::poll` | yes | yes | yes |

`osc11_tests.rs` drives `read_terminal_reply` through an isolated pipe, which
exercises both calls.

### phoenix-superagent - 1 site

`crates/plugins/proactive/phoenix-superagent/src/engine/watchdog.rs`.

| Site | Class | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| watchdog.rs:75 | A | `libc::kill(pid, SIGKILL)` when reaping an expired background job | yes | yes | no |

The crate's tests cover delegation, not the watchdog reap path.

## 2. Per-crate summary

| Crate | Sites | All documented | All wrapped | All tested |
|---|---:|---|---|---|
| phoenix-outbound-proxy | 41 | yes | yes | **no** |
| phoenix-agent-types-platform | 37 | yes | yes | **no** |
| phoenix-sandbox | 10 | yes | yes | **no** |
| phoenix-computer | 8 | yes | yes | **no** |
| phoenix-security | 7 | yes | **no** (bubblewrap binary) | **no** |
| phoenix-vitals | 7 | yes | yes | yes |
| phoenix-unified-exec | 5 | yes | yes | yes |
| phoenix-agent-types | 2 | yes | yes | yes |
| phoenix-supervisor | 2 | yes | yes | **no** |
| phoenix-tui-palette | 2 | yes | yes | yes |
| phoenix-superagent | 1 | yes | yes | **no** |
| **Total** | **122** | **122/122 (100%)** | **112/114 non-test (98.2%)** | **39/114 non-test (34.2%)** |

Eight further sites are test-only (5 in `process.rs`, 2 in `dirs.rs`, 1 in
`unified-exec/process.rs`); they are exercised by construction and excluded
from the wrapper/test percentages. "All tested" treats `n/a` test-only sites
as passing.

## 3. Ranked gap list (next work items)

1. **phoenix-outbound-proxy - 41 sites, zero tests.** The largest untested FFI
   surface: WinHTTP proxy discovery/PAC on Windows and CFNetwork proxy/PAC on
   macOS. Add platform-gated contract tests around the safe
   `resolve`/`configuration` entry points (fake WinHTTP/PAC inputs where
   possible), starting with `GlobalWideString` ownership and
   `ProxyInfo::from_raw`.
2. **phoenix-sandbox - 10 sites, zero tests.** Restricted-token creation,
   pipe inheritance, job assignment and DACL add/remove are security-critical.
   Add an isolated Windows test for `ensure_root_writable`/`revoke_root_writable`
   on a temporary directory and an invalid-SID error-path test.
3. **phoenix-computer - 8 sites, zero tests.** Desktop capture and synthetic
   input are hard to assert deterministically; at minimum test the pure
   `bmp_bytes`/`truncate_chars` helpers and the "window gone" error paths, and
   cover `capture` handle bookkeeping on a headless session.
4. **phoenix-security - 7 sites, 2 not behind a safe API, zero tests.** The
   bubblewrap binary is the only remaining unwrapped site; document it as a
   binary-entry boundary or move the argv marshalling into a testable safe
   helper. Hardening calls (`prctl`, `ptrace`, `setrlimit`) can be smoke-tested
   for "returns without error" on their target OS.
5. **phoenix-agent-types-platform tty path - 6 sites, zero tests.** `terminal.rs`
   tests only the pure helpers. Add a pty-based test for
   `ensure_cooked_tty`/`restart_output`, and cover `stop_own_process_group`
   (process.rs:156) with a child process group instead of signalling the test
   runner's group.
6. **phoenix-supervisor Windows stop path - 1 site.** `GenerateConsoleCtrlEvent`
   is only exercised on Unix tests. Add a Windows process-group test mirroring
   the Unix one.
7. **phoenix-superagent watchdog - 1 site.** Cover the expired-job reap with a
   short-lived child process and assert the job is removed and the child exits.
8. **Missing SAFETY comments: none.** All 122 sites carry a `// SAFETY:`
   comment or a `# Safety` contract.
9. **Documentation depth (not a missing contract).** Five `unsafe fn` bodies in
   `phoenix-sandbox/src/windows.rs` (459, 492, 699, 714, 837) rely on the
   function-level `# Safety` contract; their internal FFI calls are not
   individually annotated. Adding per-call comments there is the remaining
   documentation gap.

## 4. `#![forbid(unsafe_code)]` coverage by area

Measured on 2026-12-07: **157 crate roots in 155 crates** (157 files; two
crates, `phoenix-cli` and `phoenix-file-search`, expose both a lib and a bin
root). The triage checkpoint context said 154; the count has drifted upward as
slices landed, so the measured 157 is authoritative here.

| Area | Crate roots | Representative crates |
|---|---:|---|
| `crates/plugins` | 83 | tools (16), memory (13), desktop (9), work (8), agents (8), delegation (6), scheduling (5), governance/learning (4 each), proactive/protocols (3 each), models (2), integrations/goals (1 each) |
| `crates/platform` | 36 | storage (21), durable (7), runtime (4), security (2), speech (1), observability (1) |
| `crates/hosts` | 23 | CLI (2 roots), API family (17), web, host-composition, shared helpers |
| `crates/contracts` | 8 | provider formats/types/contracts, TUI session, usage types, SDK types, model config, agent-types-incident |
| `crates/kernel` | 7 | core, config, contracts, plugins, events, plugin-sdk, arch-tests |
| **Total** | **157** | |

The 11 crates in this register are the deliberate exceptions: they contain the
remaining class-A FFI boundaries and therefore cannot carry
`#![forbid(unsafe_code)]`.

## 5. Follow-up coverage addendum (2026-12-07)

Safe-contract tests were added after this audit; no site or wrapper changed.

Covered by new tests:

- `phoenix-sandbox/src/windows.rs` - `the_elevation_probe_agrees_with_the_reported_status`
  (159), `the_self_test_runs_a_real_command_in_a_restricted_token`
  (444, 459, 492, 642; a real restricted-token `cmd.exe` run), and
  `root_grants_round_trip_and_are_idempotent` /
  `an_invalid_sid_is_rejected_before_the_dacl_is_read` /
  `revoking_a_root_that_no_longer_exists_is_a_noop` (674, 688, 699, 714, 837).
- `phoenix-security/src/process_hardening/mod.rs` -
  `windows_tests::pre_main_hardening_is_a_noop_on_windows`,
  `linux_tests::disabling_process_dumping_succeeds` (59),
  `linux_tests::pre_main_hardening_linux_completes_in_a_child_process`
  (41, 101, 121), and
  `env_hardening_tests::remove_env_vars_with_prefix_removes_only_matching_keys`
  (121). The Unix tests are gated; they were compile-checked for
  `x86_64-unknown-linux-gnu` but not executed on the Windows audit host.
- `phoenix-agent-types-platform/src/platform/process.rs` -
  `winapi::tests::file_time_ticks_combine_the_high_and_low_words`,
  `posix_only_api_tests::suspend_helpers_report_the_missing_posix_process_group`,
  and `windows_child_tests::a_live_child_has_a_stable_identity_and_none_after_reaping`.
- `phoenix-agent-types-platform/src/platform/terminal.rs` -
  `fallback_tests::a_platform_without_a_tty_is_unavailable_and_restart_is_a_noop`.

Untestable in CI:

- `phoenix-security` `bin/bwrap.rs` (11, 30): untestable in CI: the bubblewrap entry point needs a Linux host with vendored bubblewrap/libcap and a user namespace, and exposes no safe library API.
- `phoenix-security` macOS `ptrace(PT_DENY_ATTACH)` (78): untestable in CI: it needs a macOS host and permanently disables debugging of the calling process.
- `phoenix-agent-types-platform` `terminal.rs` tty calls (77, 80, 87, 106, 109, 117): untestable in CI: they need a live controlling terminal; a pty test would require unsafe `libc` calls.
- `phoenix-agent-types-platform` `process.rs` `stop_own_process_group` (156): untestable in CI: it signals the test runner's own process group; a child-group test would require unsafe `libc` calls.
