# Unsafe-boundary register

Date: 2026-12-07 (final recount after groups A/B/C). Read-only source audit: no
`cargo` command was run and no test was executed. Every "tested" verdict below
means a test that exercises the safe contract exists in the source; it is not a
passing-test claim.

Baseline and triage trail:

- `AGENTS.md` ratchet baseline (2026-12-06): 137 `unsafe` sites and 1,177
  `allow`/`expect` attributes.
- Triage checkpoints: `cb918b01` (17 safe rewrites, documented FFI boundaries,
  TUI crates forbid), `abf3a30b` (group 2: `IsTerminal`, signal helper,
  duplicate kill), `b7a717a0` (CLI process-group wrapper), `ba9c9996`
  (`#![forbid(unsafe_code)]` batch).
- This register's first version (`beb7c450`): **122** sites.
- Elimination groups since: `5c874ba5` (A, 5 sites), `8b66deef` (B, 11 sites),
  `6d720394` (C, 6 sites) = **22 eliminated**.
- Test coverage: `7a9b0d78` added safe-contract tests (no site or wrapper
  changed). A second round (working tree, uncommitted) adds pure-helper tests in
  `phoenix-outbound-proxy` and argument-validation tests in
  `phoenix-agent-types-platform`; no site or wrapper changed. A third round
  (working tree, uncommitted) adds `phoenix-computer` pure-helper and
  window-gone tests, `phoenix-unified-exec` process-tree error/no-op tests, and
  `phoenix-supervisor` signal-rejection and Windows console error-mapping
  tests; no site or wrapper changed. A fourth round (working tree, uncommitted)
  adds `phoenix-computer` desktop-enumeration and capture-outcome tests,
  `phoenix-outbound-proxy` WinHTTP invalid-configuration and current-user IE
  configuration tests, and a `phoenix-sandbox` DACL-query error-path test; no
  site or wrapper changed. A fifth round (working tree, uncommitted) adds
  `phoenix-superagent` watchdog tests for the expired-job reap (a real child
  process terminated through the safe `reap_expired_jobs` wrapper), the no-pid
  and fresh-job paths, job completion across clones, and the tool-loop window;
  no site or wrapper changed.

**Current total: 100 sites in 11 crates at the `dfe044e4` baseline** (122 - 22 =
100, reconciled below). `311ab777` later split multi-operation blocks into one
operation per block (the workspace forbids multiple unsafe operations per
block), so the literal occurrence count today is **211** (197 three-alternative
+ 8 `unsafe extern`; see section 5); the per-site tables below have not been
re-expanded and a full per-block recount is pending.

## Counting rule and justification classes

A **site** is one `unsafe` keyword occurrence in code: an `unsafe { ... }`
block/expression, an `unsafe fn`, an `unsafe impl`, an `unsafe extern` block,
or an `unsafe extern "..." fn` type. `unsafe` in comments, doc text, string
literals, test names and `#![forbid(unsafe_code)]` is not a site.

Recount command (2026-12-07):

```powershell
rg --count-matches 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates -g '*.rs'
rg --count-matches 'unsafe\s+extern' crates -g '*.rs'
```

The literal three-alternative pattern matches **90** sites; the register's
fourth category, `unsafe extern`, adds **10** occurrences (macos.rs 6,
computer_windows.rs 2, process.rs 1, windows_console.rs 1) for the authoritative
**100**. The `beb7c450` total used the same four-category rule, so
122 - 22 = 100 reconciles exactly.

Every remaining site is **class A**: an unavoidable platform/vendor boundary
(FFI/OS call, C ABI declaration or callback, a raw-pointer operation required
by that ABI, or a process-global/allocator operation that Rust exposes as
`unsafe`). No class B (safely rewritable) site remains. The **Justification**
column names the boundary kind:

| Justification | Meaning |
|---|---|
| C-ABI | `unsafe extern` declaration/callback/type, or a direct C entry-point call |
| CFNetwork/WinHTTP | CoreFoundation/CFNetwork proxy or PAC call, or a WinHTTP call/global |
| Win32 security | Token, SID, DACL or restricted-process creation API |
| Win32 process/console | Process handle, image name, exit code, console mode or environment block |
| Win32 GDI/input | Window enumeration, GDI capture or synthetic input |
| Win32 job object | Job-object creation, assignment or termination |
| glibc allocator | Allocator tuning (`mallopt`, `malloc_trim`) |
| OS signal | `kill`, `signal` or `GenerateConsoleCtrlEvent` |
| POSIX process info | `sysctl`, `proc_pidpath`, `gmtime_r`/`strftime_l`, `waitid` |
| POSIX process control | `prctl`, `ptrace`, `setrlimit` |
| POSIX env | Process-wide environment mutation (tests only) |
| termios | `tcgetattr`/`tcsetattr` |
| poll | `libc::poll` |

Column values in the site tables:

- **SAFETY**: `yes` = a `// SAFETY:` comment at the site or a `# Safety`
  contract on the enclosing `unsafe fn`; `yes*` = function-level `# Safety`
  contract only, the internal FFI calls are not individually annotated.
- **Wrapper**: `yes` = the unsafe operation is reachable only through a safe
  (non-`unsafe`) API; `no` = no safe API exists; `n/a` = test-only code.
- **Test**: `yes` = a test in the source exercises the safe contract on the
  platform where the site compiles; `no` = none found; `n/a` = test-only code.

## 1. Changelog since `beb7c450` - 22 eliminated

| Commit | Crate / file | Sites | Safe replacement |
|---|---|---:|---|
| `5c874ba5` | phoenix-outbound-proxy `macos.rs` | 2 | `CFType::downcast::<CFURL>()` replaces the `CFGetTypeID`/`CFURLGetTypeID` check and the `CFURL::wrap_under_get_rule` cast |
| `5c874ba5` | phoenix-outbound-proxy `windows.rs` | 1 | `std::io::Error::last_os_error()` replaces `GetLastError` |
| `5c874ba5` | phoenix-outbound-proxy `windows.rs` | 1 | the UTF-16 scan and `slice::from_raw_parts` were consolidated into one `unsafe` block under one safety contract (block retained; one site fewer) |
| `5c874ba5` | phoenix-sandbox `windows.rs` | 1 | `std::io::pipe()` with `PipeReader`/`PipeWriter` replaces `CreatePipe` and `File::from_raw_handle` |
| `8b66deef` | phoenix-agent-types-platform `dirs.rs` | 1 | one `set_env` test helper replaces two duplicated `set_var`/`remove_var` blocks |
| `8b66deef` | phoenix-agent-types-platform `process.rs` | 1 | `kill`/`signal` call sites consolidated behind `send_signal` and `set_sigint_disposition` (3 sites to 2 helpers) |
| `8b66deef` | phoenix-agent-types-platform `process.rs` | 1 | `pid_exists` reuses the `send_signal` helper |
| `8b66deef` | phoenix-agent-types-platform `process.rs` | 1 | explicit `KinfoProc::zeroed_layout()` replaces `mem::zeroed` |
| `8b66deef` | phoenix-agent-types-platform `process.rs` | 1 | the `waitid` test out-parameter uses `MaybeUninit::zeroed` |
| `8b66deef` | phoenix-agent-types-platform `process.rs` | 1 | the signal-restore test reuses `set_sigint_disposition` |
| `8b66deef` | phoenix-agent-types-platform `terminal.rs` | 3 | `read_attrs`/`write_attrs` helpers replace six inline blocks (two read, one write per call path) |
| `8b66deef` | phoenix-agent-types-platform `transport.rs` | 1 | `size_of::<sockaddr_un>() - offset_of!(.., sun_path) - 1` replaces a zeroed struct |
| `8b66deef` | phoenix-tui-palette `osc11.rs` | 1 | `std::io::Read` on a duplicated descriptor replaces `libc::read` |
| `6d720394` | phoenix-security `bin/bwrap.rs` | 1 | plain `extern "C"` block (edition 2021) replaces `unsafe extern "C"` |
| `6d720394` | phoenix-vitals `lib.rs` | 4 | `process_exists` uses `sysinfo`; the Win32 probe (`OpenProcess`, `GetLastError`, `GetExitCodeProcess`, `CloseHandle`) was deleted |
| `6d720394` | phoenix-unified-exec `process.rs` | 1 | `OwnedHandle` owns the job handle; the manual `CloseHandle` `Drop` was deleted |

Net-zero refactor in the same commits (unsafe call rewritten but the site
count unchanged): the checked `pid_t` conversion in the `phoenix-superagent`
watchdog.

## 2. Site register (current)

### phoenix-outbound-proxy - 37 sites

`crates/platform/network/phoenix-outbound-proxy/src/outbound_proxy/macos.rs`
(CFNetwork/CoreFoundation, macOS only) and `windows.rs` (WinHTTP, Windows only).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| macos.rs:46 | C-ABI | `CFStreamClientContext.retain` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:47 | C-ABI | `CFStreamClientContext.release` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:48 | C-ABI | `CFStreamClientContext.copy_description` unsafe extern fn pointer field | yes | yes | no |
| macos.rs:54 | C-ABI | `CFProxyAutoConfigurationResultCallback` unsafe extern fn type | yes | yes | no |
| macos.rs:59 | C-ABI | `unsafe extern "C"` block: CFNetwork proxy globals and the three CFNetwork proxy functions | yes | yes | no |
| macos.rs:91 | CFNetwork/WinHTTP | read immutable CFNetwork global `kCFProxyTypeKey` | yes | yes | no |
| macos.rs:96 | CFNetwork/WinHTTP | read `kCFProxyHostNameKey` | yes | yes | no |
| macos.rs:101 | CFNetwork/WinHTTP | read `kCFProxyPortNumberKey` | yes | yes | no |
| macos.rs:106 | CFNetwork/WinHTTP | read `kCFProxyAutoConfigurationURLKey` | yes | yes | no |
| macos.rs:111 | CFNetwork/WinHTTP | read `kCFProxyAutoConfigurationJavaScriptKey` | yes | yes | no |
| macos.rs:116 | CFNetwork/WinHTTP | read `kCFProxyTypeNone` | yes | yes | no |
| macos.rs:121 | CFNetwork/WinHTTP | read `kCFProxyTypeHTTP` | yes | yes | no |
| macos.rs:126 | CFNetwork/WinHTTP | read `kCFProxyTypeHTTPS` | yes | yes | no |
| macos.rs:131 | CFNetwork/WinHTTP | read `kCFProxyTypeSOCKS` | yes | yes | no |
| macos.rs:136 | CFNetwork/WinHTTP | read `kCFProxyTypeAutoConfigurationURL` | yes | yes | no |
| macos.rs:141 | CFNetwork/WinHTTP | read `kCFProxyTypeAutoConfigurationJavaScript` | yes | yes | no |
| macos.rs:146 | CFNetwork/WinHTTP | read `kCFRunLoopDefaultMode` | yes | yes | no |
| macos.rs:213 | CFNetwork/WinHTTP | `CFNetworkCopyProxiesForURL` | yes | yes | no |
| macos.rs:224 | CFNetwork/WinHTTP | `CFArray::wrap_under_create_rule` adopts the returned array | yes | yes | no |
| macos.rs:298 | CFNetwork/WinHTTP | `CFNetworkExecuteProxyAutoConfigurationScript` | yes | yes | no |
| macos.rs:342 | CFNetwork/WinHTTP | `CFNetworkExecuteProxyAutoConfigurationURL` | yes | yes | no |
| macos.rs:375 | CFNetwork/WinHTTP | `CFRunLoopSource::wrap_under_create_rule` | yes | yes | no |
| macos.rs:388 | CFNetwork/WinHTTP | `CFRunLoopSourceInvalidate` | yes | yes | no |
| macos.rs:400 | C-ABI | `pac_result_callback` C callback (`unsafe extern "C" fn`) | yes | yes | no |
| macos.rs:407 | CFNetwork/WinHTTP | dereference `client` as `PacRunLoopState` in the callback | yes | yes | no |
| macos.rs:413 | CFNetwork/WinHTTP | `CFArray::wrap_under_get_rule` retains the callback array | yes | yes | no |
| macos.rs:473 | CFNetwork/WinHTTP | `CFEqual` between a CFString and a CFNetwork constant | yes | yes | no |
| macos.rs:480 | CFNetwork/WinHTTP | `CFURLCreateWithString` | yes | yes | no |
| macos.rs:492 | CFNetwork/WinHTTP | `CFURL::wrap_under_create_rule` | yes | yes | no |
| windows.rs:141 | CFNetwork/WinHTTP | `WinHttpGetProxyForUrl` | yes | yes | yes |
| windows.rs:194 | CFNetwork/WinHTTP | `WinHttpGetIEProxyConfigForCurrentUser` | yes | yes | yes |
| windows.rs:255 | CFNetwork/WinHTTP | `wide_ptr_to_string` reads a WinHTTP-owned wide string | yes | yes | no |
| windows.rs:269 | CFNetwork/WinHTTP | `GlobalFree` frees the WinHTTP-allocated string | yes | yes | no |
| windows.rs:283 | CFNetwork/WinHTTP | `WinHttpOpen` | yes | yes | yes |
| windows.rs:305 | CFNetwork/WinHTTP | `WinHttpCloseHandle` in `Drop` | yes | yes | yes |
| windows.rs:337 | C-ABI | `unsafe fn wide_ptr_to_string` declaration | yes | yes | no |
| windows.rs:341 | C-ABI | UTF-16 terminator scan and `slice::from_raw_parts` in one block | yes | yes | no |

`windows_tests.rs` covers bypass matching (separators, `<local>`, port rules), a
null `GlobalWideString`, a null `ProxyInfo`, the WinHTTP error classification,
the UTF-16 encoding, the proxy-list decision mapping and the current-user IE
configuration read; `an_invalid_autoproxy_configuration_is_reported_unavailable`
exercises `WinHttpGetProxyForUrl`'s argument-rejection path, and the Windows-only
`a_winhttp_session_opens_and_closes` test exercises `WinHttpOpen` and
`WinHttpCloseHandle` through the safe session wrapper. `macos.rs` has macOS-only
tests for `bracket_ipv6_host` and the `pac_decision` error mapping. The
successful WinHTTP proxy query and the CFNetwork proxy/PAC calls are not tested
(see "Untestable in CI").

### phoenix-agent-types-platform - 27 sites

`crates/contracts/phoenix-agent-types-platform/src/platform/`.

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:39 | POSIX process info | zero-initialize `libc::tm` | yes | yes | yes |
| process.rs:42 | POSIX process info | `gmtime_r` | yes | yes | yes |
| process.rs:48 | POSIX process info | `strftime_l` | yes | yes | yes |
| process.rs:99 | POSIX process info | `proc_pidpath` | yes | yes | yes |
| process.rs:156 | OS signal | `kill(pid, signal)` in `send_signal` | yes | yes | yes |
| process.rs:168 | OS signal | `signal(SIGINT, handler)` in `set_sigint_disposition` | yes | yes | yes |
| process.rs:315 | POSIX process info | `sysctl(KERN_PROC_PID)` | yes | yes | yes |
| process.rs:359 | C-ABI | `unsafe extern "system"` block: Win32 process APIs | yes | yes | yes |
| process.rs:382 | Win32 process/console | `OpenProcess` | yes | yes | yes |
| process.rs:389 | Win32 process/console | `CloseHandle` | yes | yes | yes |
| process.rs:399 | Win32 process/console | `QueryFullProcessImageNameW` | yes | yes | yes |
| process.rs:409 | Win32 process/console | `GetProcessTimes` | yes | yes | yes |
| process.rs:425 | Win32 process/console | `GetLastError` | yes | yes | yes |
| process.rs:429 | Win32 process/console | `GetExitCodeProcess` | yes | yes | yes |
| process.rs:596 | POSIX process info | `waitid` (test) | yes | n/a | n/a |
| process.rs:623 | OS signal | zero-initialize `libc::sigaction` (test) | yes | n/a | n/a |
| process.rs:626 | OS signal | `sigaction` query (test) | yes | n/a | n/a |
| terminal.rs:73 | termios | zero-initialize `libc::termios` in `read_attrs` | yes | yes | yes |
| terminal.rs:76 | termios | `tcgetattr` in `read_attrs` | yes | yes | yes |
| terminal.rs:85 | termios | `tcsetattr` in `write_attrs` | yes | yes | yes |
| windows_console.rs:23 | C-ABI | `unsafe extern "system"` block: console APIs | yes | yes | yes |
| windows_console.rs:36 | Win32 process/console | `GetStdHandle` | yes | yes | yes |
| windows_console.rs:43 | Win32 process/console | `GetConsoleMode` | yes | yes | yes |
| windows_console.rs:49 | Win32 process/console | `SetConsoleMode` | yes | yes | yes |
| windows_console.rs:55 | Win32 process/console | `GetConsoleOutputCP` (test) | yes | n/a | n/a |
| windows_console.rs:61 | Win32 process/console | `GetConsoleCP` (test) | yes | n/a | n/a |
| dirs.rs:148 | POSIX env | `env::set_var`/`remove_var` under the test env lock | yes | n/a | n/a |

`process.rs` has platform-gated tests for identity, liveness, the signal
helper, the SIGINT shield, Darwin process records, the Win32 wrappers and the
argument-validation paths (zero and unrepresentable pids, the unopenable
idle-process pid, a no-such-process executable lookup); `windows_console.rs`
has a Windows console test. `terminal.rs` exercises `read_attrs`/`write_attrs`
on a non-tty pipe; the success path still needs a live controlling terminal.
`dirs.rs` is test-only.

### phoenix-sandbox - 9 sites

`crates/platform/security/phoenix-sandbox/src/windows.rs` (Windows only).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| windows.rs:158 | Win32 security | `OpenProcessToken`/`GetTokenInformation`/`CloseHandle` elevation probe | yes | yes | yes |
| windows.rs:443 | Win32 security | call `spawn_restricted` from the safe run path | yes | yes | yes |
| windows.rs:458 | Win32 security | `unsafe fn spawn_restricted` (SID conversion, cleanup) | yes | yes | yes |
| windows.rs:491 | Win32 security | `unsafe fn spawn_restricted_inner` (restricted token, pipes, process, job) | yes* | yes | yes |
| windows.rs:670 | Win32 security | `ensure_root_writable` block: SID allocation, ACE add, `LocalFree` | yes | yes | yes |
| windows.rs:684 | Win32 security | `revoke_root_writable` block: SID allocation, ACE removal, `LocalFree` | yes | yes | yes |
| windows.rs:695 | Win32 security | `unsafe fn sid_to_pointer` (`ConvertStringSidToSidW`) | yes | yes | yes |
| windows.rs:710 | Win32 security | `unsafe fn ensure_ace` (DACL read/modify/write) | yes | yes | yes |
| windows.rs:833 | Win32 security | `unsafe fn remove_aces` (DACL rewrite) | yes | yes | yes |

Tests (Windows-only, added in `7a9b0d78`): the elevation probe, a real
restricted-token `cmd.exe` run, and the DACL grant/revoke round trip plus
invalid-SID, missing-root and DACL-query error paths.

### phoenix-computer - 8 sites

`crates/plugins/tools/phoenix-computer/src/computer_windows.rs` (Windows only).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| computer_windows.rs:15 | Win32 GDI/input | `capture` block: `EnumWindows`, title/rect queries, `GetForegroundWindow` | yes | yes | yes |
| computer_windows.rs:27 | C-ABI | `on_window` unsafe extern "system" callback | yes | yes | yes |
| computer_windows.rs:30 | Win32 GDI/input | `&mut *(state.0 as *mut State)` in the callback | yes | yes | yes |
| computer_windows.rs:105 | Win32 GDI/input | desktop capture block: GDI DC/bitmap/`BitBlt`/`GetDIBits` | yes | yes | yes |
| computer_windows.rs:210 | Win32 GDI/input | `perform` block: window rect, cursor, focus, input | yes | yes | no |
| computer_windows.rs:276 | Win32 GDI/input | `send_mouse` block: `SetCursorPos`/`SendInput` | yes | yes | no |
| computer_windows.rs:319 | Win32 GDI/input | `send_key` block: `SendInput` | yes | yes | no |
| computer_windows.rs:446 | C-ABI | unsafe extern fn type in the `EnumWindows` declaration | yes | yes | yes |

The crate's tests cover the platform-independent `computer.rs` decision layer.
On Windows they also cover the pure `bmp_bytes`/`truncate_chars` helpers, the
`perform` window-gone and paste-refusal error paths, read-only desktop
enumeration through `capture(false)` (which runs the `on_window` callback), and
the `capture_desktop_bmp` contract (a well-formed BMP or a documented error).
Synthetic input and pixel-level screenshot assertions remain untested (see
"Untestable in CI").

### phoenix-security - 6 sites

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process_hardening/mod.rs:41 | POSIX process control | `prctl(PR_SET_DUMPABLE, 0)` | yes | yes | yes |
| process_hardening/mod.rs:59 | POSIX process control | `prctl(PR_SET_DUMPABLE, 0)` | yes | yes | yes |
| process_hardening/mod.rs:78 | POSIX process control | `ptrace(PT_DENY_ATTACH)` | yes | yes | no |
| process_hardening/mod.rs:101 | POSIX process control | `setrlimit(RLIMIT_CORE)` | yes | yes | yes |
| process_hardening/mod.rs:121 | POSIX env | `env::remove_var` during pre-main hardening | yes | yes | yes |
| bin/bwrap.rs:28 | C-ABI | call `bwrap_main` | yes | no | no |

`process_hardening` has Unix/Windows/Linux tests. The bubblewrap binary entry
point has no safe library API and no CI test.

### phoenix-vitals - 3 sites

`crates/plugins/diagnostics/phoenix-vitals/src/lib.rs` (Windows module).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| lib.rs:861 | Win32 process/console | `OpenProcess` | yes | yes | yes |
| lib.rs:870 | Win32 process/console | `QueryFullProcessImageNameW` | yes | yes | yes |
| lib.rs:872 | Win32 process/console | `CloseHandle` | yes | yes | yes |

`the_own_process_has_a_name` and `pid_zero_never_has_a_name` exercise
`process_name` (and therefore every site) on Windows.

### phoenix-unified-exec - 4 sites

`crates/plugins/tools/phoenix-unified-exec/src/process.rs`.

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:36 | Win32 job object | `TerminateJobObject` | yes | yes | yes |
| process.rs:48 | OS signal | `kill(-pgid, SIGKILL)` | yes | yes | yes |
| process.rs:83 | Win32 job object | `create_for` block: `CreateJobObjectW`, `OwnedHandle::from_raw_handle`, `SetInformationJobObject`, `OpenProcess`, `AssignProcessToJobObject`, `CloseHandle` | yes | yes | yes |
| process.rs:183 | OS signal | `kill(-pid, 0)` probe (test) | yes | n/a | n/a |

`terminate_kills_the_assigned_tree_and_drop_is_idempotent` (Windows) and
`terminate_kills_every_process_in_the_group` (Unix) exercise attach,
terminate and drop. On Windows,
`an_unopenable_pid_reports_the_operating_system_error` covers the error mapping
and `terminate_without_an_assigned_job_does_nothing` the no-job path; on Unix,
`attach_of_pid_zero_has_no_process_group` and
`terminate_of_a_missing_group_treats_esrch_as_already_gone` cover the group
bookkeeping and the ESRCH branch without spawning.

### phoenix-agent-types - 2 sites

`crates/contracts/phoenix-agent-types/src/memory_release.rs` (Linux/glibc only;
the functions are no-ops elsewhere).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| memory_release.rs:6 | glibc allocator | `mallopt(M_ARENA_MAX, 8)` | yes | yes | yes |
| memory_release.rs:16 | glibc allocator | `malloc_trim(0)` | yes | yes | yes |

The tests run the calls on `linux/gnu`; on other targets the safe contract is
the documented no-op.

### phoenix-supervisor - 2 sites

`crates/hosts/phoenix-supervisor/src/process.rs`.

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| process.rs:165 | OS signal | `kill(pid, signal)` | yes | yes | yes |
| process.rs:234 | OS signal | `GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid)` | yes | yes | yes |

The supervisor tests are `#[cfg(all(test, unix))]` except for a Windows test of
the `GenerateConsoleCtrlEvent` error mapping (`request_stop(u32::MAX)`); the
successful CTRL_BREAK delivery to a live console process group is untested.

### phoenix-tui-palette - 1 site

`crates/plugins/desktop/phoenix-tui-palette/src/palette/osc11.rs` (Unix only).

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| osc11.rs:333 | poll | `libc::poll` | yes | yes | yes |

`osc11_tests.rs` drives `read_terminal_reply` through an isolated pipe, which
exercises the poll call.

### phoenix-superagent - 1 site

`crates/plugins/proactive/phoenix-superagent/src/engine/watchdog.rs`.

| Site | Justification | Unsafe operation / FFI call | SAFETY | Wrapper | Test |
|---|---|---|---|---|---|
| watchdog.rs:76 | OS signal | `libc::kill(pid, SIGKILL)` when reaping an expired background job | yes | yes | yes |

`engine/watchdog.rs` unit tests drive the safe `reap_expired_jobs` wrapper:
an expired job with no pid is removed, a real child process is terminated
(the portable reap test uses the Windows `taskkill` branch on Windows and
`libc::kill` on Unix), a fresh job is retained, `job_completed` removes it
across clones, and the loop guard's per-ticket two-minute window is exercised.
No test was executed in this audit, so no branch is claimed as passing.

## 3. Per-crate summary

| Crate | Sites | All documented | All wrapped | All tested |
|---|---:|---|---|---|
| phoenix-outbound-proxy | 37 | yes | yes | **no** |
| phoenix-agent-types-platform | 27 | yes | yes | yes |
| phoenix-sandbox | 9 | yes | yes | yes |
| phoenix-computer | 8 | yes | yes | **no** |
| phoenix-security | 6 | yes | **no** (bubblewrap binary) | **no** |
| phoenix-vitals | 3 | yes | yes | yes |
| phoenix-unified-exec | 4 | yes | yes | yes |
| phoenix-agent-types | 2 | yes | yes | yes |
| phoenix-supervisor | 2 | yes | yes | yes |
| phoenix-tui-palette | 1 | yes | yes | yes |
| phoenix-superagent | 1 | yes | yes | yes |
| **Total** | **100** | **100/100 (100%)** | **92/93 non-test (98.9%)** | **55/93 non-test (59.1%)** |

Seven register rows are test-only (3 in `process.rs`, 2 `cfg(test)` console
declarations in `windows_console.rs`, 1 in `dirs.rs`, 1 in
`unified-exec/process.rs`); they are exercised by construction and excluded
from the wrapper/test percentages. "All tested" treats `n/a` test-only rows as
passing. The earlier `49/95` figure did not match the table's own `yes`/`n/a`
counts (47 `yes`, 7 `n/a`); the count here is taken directly from the table:
the corrected baseline was 47/93, round 4 adds 7 tested sites, and round 5
adds the `phoenix-superagent` watchdog wrapper, for 55/93. The superagent row
counts as tested because the portable reap test exercises the wrapper's kill
branch on whichever host runs it (Windows `taskkill`, `libc::kill` on Unix);
no test execution is claimed by this Windows audit.

## 4. End-state statement

### Crates at zero unsafe

- **155 crates carry `#![forbid(unsafe_code)]` (157 roots) and contain no
  `unsafe` in their own source.** `phoenix-cli` and `phoenix-file-search` each
  expose a lib and a bin root, hence 157 roots in 155 crates.
- Three further crates have zero unsafe but no forbid root: `phoenix-tools`
  (a workspace-member facade whose `lib.rs` starts with a crate-level
  `allow(unused_imports, unused_variables, dead_code)` rather than a forbid)
  and the two vendored third-party path dependencies `swiftide-core` and
  `swiftide-indexing` under `phoenix-graph-engine/vendor`.
- The 11 crates in this register are the FFI exceptions and cannot carry
  `forbid(unsafe_code)` while their OS boundary exists.

### Why the remaining 11 cannot reach zero

Reaching zero would mean deleting the OS functionality each crate exists to
provide, or adding a dependency that has not been verified. The exact upstream
gap per crate:

| Crate | Sites | Upstream gap |
|---|---:|---|
| phoenix-outbound-proxy | 37 | No safe CFNetwork proxy/PAC API in the dependency graph (`system-configuration` exposes CoreFoundation wrappers, not the CFNetwork proxy functions), and `windows-sys` exposes WinHTTP as raw `unsafe extern`. Removing the calls removes system-proxy discovery (PAC, IE settings). |
| phoenix-agent-types-platform | 27 | No safe `std` API for termios, `kill`/`signal`, `sysctl`/`proc_pidpath`, or the Win32 process/console calls; `windows-sys` is raw bindings. Removing them removes tty repair, suspend/resume, liveness, process identity and console mode. |
| phoenix-sandbox | 9 | Restricted-token creation, SID/DACL editing and `CreateProcessAsUserW` are Win32 security APIs; `windows-sys` provides only raw bindings and there is no verified safe wrapper in the graph. |
| phoenix-computer | 8 | `EnumWindows`, GDI capture (`BitBlt`/`GetDIBits`) and `SendInput` are Win32 user32/gdi32 APIs exposed raw by `windows-sys`; no safe wrapper. |
| phoenix-security | 6 | `prctl`, `ptrace` and `setrlimit` are OS process-control syscalls with no safe `std` equivalent; the bubblewrap binary exposes only the C `bwrap_main` entry point. |
| phoenix-vitals | 3 | The Windows process image path has no safe `std` API; `windows-sys` exposes `OpenProcess`/`QueryFullProcessImageNameW`/`CloseHandle` raw, and `sysinfo`'s own Windows backend wraps the same calls inside a dependency. |
| phoenix-unified-exec | 4 | No safe `std` API for Win32 job objects or POSIX process-group signalling; `windows-sys` and `libc` are raw bindings. |
| phoenix-agent-types | 2 | `mallopt`/`malloc_trim` are glibc allocator tuning with no safe `std` equivalent. |
| phoenix-supervisor | 2 | No safe `std` API to signal an arbitrary process or send a Windows console control event. |
| phoenix-tui-palette | 1 | No safe `std` poll API (std has no `poll`/`select`); a timeout read of a terminal needs `libc::poll`. |
| phoenix-superagent | 1 | No safe `std` API to signal another process (`kill` is the only portable primitive). |

### Dependency-level unsafe remains regardless

`forbid(unsafe_code)` and this register cover only Phoenix's own crate roots.
The dependency graph still contains unsafe code that no amount of local
rewriting removes: `aws-lc-rs`/`aws-lc-sys` (C and assembly crypto) is pulled in
through rustls feature unification even though the workspace pins `ring` -
`surrealdb` 4.0.1's `rustls` feature and `quinn-proto` enable the aws-lc-rs
provider alongside the workspace's ring provider - plus `ring`'s C code,
`windows-sys` raw bindings and the vendored Swiftide crates. Zero local unsafe
does not mean an unsafe-free binary.

## 5. Strictness scoreboard

| Metric | Baseline | Current | Evidence |
|---|---:|---:|---|
| `unsafe` sites | 137 | **100 rows; 211 literal occurrences** | four-category recount above plus the 2026-12-08 drift note below - `311ab777` changed granularity (one operation per block), not the operations |
| `allow`/`expect` attributes | 1,177 | **1,117** | direct `#[allow]`/`#[expect]` attributes (regex below); 11 more are `cfg_attr`-wrapped and not counted |
| `#![forbid(unsafe_code)]` roots | not recorded | **157 in 155 crates** | `rg -l '#!\[forbid\(unsafe_code\)\]' crates -g '*.rs'` |
| Clippy-verified crates | - | **phoenix-provider-contracts** | `cargo clippy -D warnings` green at `3883a300` |

The `allow`/`expect` count uses
`rg --count-matches '#!?\[(allow|expect)\b' crates -g '*.rs'`; adding the 11
`cfg_attr`-wrapped occurrences would give 1,128. The `unsafe` count uses the
four-category rule in "Counting rule and justification classes".

Independent recount 2026-12-07: **verified** at `4335884f` against a clean
`git archive` extraction - 90 three-alternative + 10 `unsafe extern` = **100**
sites (per-crate table matches), **1,117** direct `allow`/`expect` (+11
`cfg_attr`-wrapped = 1,128), and **157** `forbid(unsafe_code)` roots in 155
crates. The working tree was excluded because it was dirty with in-flight
edits; at recount time its counts differed only in uncommitted files -
`phoenix-sandbox/src/windows.rs`, `phoenix-computer/src/computer_windows.rs`,
`phoenix-outbound-proxy/src/outbound_proxy/windows.rs`,
`phoenix-agent-types-platform/src/platform/dirs.rs`, and `allow`/`expect`
removals in 11 other modified files.

Recount drift 2026-12-08: `311ab777` split multi-operation `unsafe` blocks into
one operation per block across `phoenix-sandbox`, `phoenix-computer`,
`phoenix-outbound-proxy` and `phoenix-agent-types-platform` (the workspace
forbids `multiple_unsafe_ops_per_block`). The literal occurrence count today is
**211**: the three-alternative pattern sums to 197 (sandbox `windows.rs` 95,
computer 27, outbound-proxy macOS 23 + Windows 10, agent-types-platform 23,
other crates 19) and `unsafe extern` adds 8 - both measured with the same
commands as above. The 100-row tables above are the `dfe044e4` occurrence
baseline and are still wrapper-level correct; a full per-block recount and
re-justification is pending, so the tested ratio in section 3 is a wrapper-level
ratio, not a claim about every literal occurrence.

## 6. `#![forbid(unsafe_code)]` coverage by area

Measured on 2026-12-07: **157 crate roots in 155 crates** (157 files; two
crates, `phoenix-cli` and `phoenix-file-search`, expose both a lib and a bin
root).

| Area | Crate roots | Representative crates |
|---|---:|---|
| `crates/plugins` | 83 | tools (16), memory (13), desktop (9), work (8), agents (8), delegation (6), scheduling (5), governance/learning (4 each), proactive/protocols (3 each), models (2), integrations/goals (1 each) |
| `crates/platform` | 36 | storage (21), durable (7), runtime (4), security (2), speech (1), observability (1) |
| `crates/hosts` | 23 | CLI (2 roots), API family (17), web, host-composition, shared helpers |
| `crates/contracts` | 8 | provider formats/types/contracts, TUI session, usage types, SDK types, model config, agent-types-incident |
| `crates/kernel` | 7 | core, config, contracts, plugins, events, plugin-sdk, arch-tests |
| **Total** | **157** | |

## 7. Ranked gap list (next work items)

1. **phoenix-outbound-proxy - 37 sites, OS-path FFI partly tested.** The
   largest FFI surface: WinHTTP proxy discovery/PAC on Windows and CFNetwork
   proxy/PAC on macOS. Pure helpers have tests (UTF-16 encoding, WinHTTP error
   classification, bypass matching, proxy-list mapping, PAC error mapping);
   `WinHttpGetIEProxyConfigForCurrentUser` is read and the
   `WinHttpGetProxyForUrl` argument-rejection path is covered. The successful
   proxy query still needs a live proxy/PAC endpoint, and non-null
   `GlobalWideString` ownership is untestable without `unsafe` in the test.
2. **phoenix-computer - 8 sites, 5 FFI sites tested.** The pure
   `bmp_bytes`/`truncate_chars` helpers, the `perform` window-gone and
   paste-refusal paths, read-only desktop enumeration (including the
   `on_window` callback) and the capture-outcome contract now have Windows
   tests; synthetic input still needs an interactive desktop to assert
   deterministically.
3. **phoenix-security - 6 sites, 1 not behind a safe API, 2 untested.** The
   bubblewrap binary is the only remaining unwrapped site; it is a
   binary-entry boundary, and its `bwrap_argv` marshalling helper is Linux-only
   (`#[cfg(all(target_os = "linux", bwrap_available))]`) with Linux-only tests,
   so non-Linux builds compile only the refusal stub. The macOS `ptrace` call
   remains untestable in CI.
4. **phoenix-supervisor Windows stop path - 1 site.** The invalid-group error
   mapping now has a Windows test; a successful CTRL_BREAK delivery still needs
   a real console process group.
5. **phoenix-superagent watchdog - 1 site.** Round 5 added the expired-job reap
   test (a real child process is terminated, the job is removed and the child
   exits), the no-pid path, fresh-job retention, completion across clones and
   the loop window. The Unix `libc::kill` branch still needs a Unix host to
   execute.
6. **phoenix-agent-types-platform tty success path - 3 sites.** The calls are
   exercised on a non-tty descriptor; a pty-based test would need unsafe
   `libc` calls in the test itself.
7. **Missing SAFETY comments: none.** All 100 sites carry a `// SAFETY:`
   comment or a `# Safety` contract.
8. **Documentation depth (not a missing contract).** Five `unsafe fn` bodies in
   `phoenix-sandbox/src/windows.rs` (458, 491, 695, 710, 833) rely on the
   function-level `# Safety` contract; their internal FFI calls are not
   individually annotated.

## 8. Untestable in CI

- `phoenix-security` `bin/bwrap.rs` (28): needs a Linux host with vendored
  bubblewrap/libcap and a user namespace; exposes no safe library API. The
  `bwrap_argv` marshalling helper and its tests are
  `#[cfg(all(target_os = "linux", bwrap_available))]`, so on non-Linux builds
  only the platform-refusal `main` compiles and there is no argv helper to
  exercise.
- `phoenix-security` macOS `ptrace(PT_DENY_ATTACH)` (78): needs a macOS host and
  permanently disables debugging of the calling process.
- `phoenix-agent-types-platform` `terminal.rs` success path (73, 76, 85):
  needs a live controlling terminal; a pty test would require unsafe `libc`
  calls.
- `phoenix-outbound-proxy` WinHTTP/CFNetwork OS paths (`windows.rs` 255, 269;
  `macos.rs` 46-146, 213, 224, 298, 342, 375, 388, 400, 407, 413, 473, 480, 492):
  the successful WinHTTP proxy query and the macOS proxy/PAC calls need a live
  system proxy or PAC endpoint plus network access; the WinHTTP-owned strings
  and the macOS CFNetwork globals/functions only exist on their real host, and
  the macOS PAC run loop needs a macOS host with configured proxies. The
  invalid-PAC failure path of `WinHttpGetProxyForUrl` (141) and the
  current-user configuration read (194) are tested. Untestable in CI: the PAC
  result callback (400) and the callback array retained under the get rule
  (413) are only reached from `CFNetworkExecuteProxyAutoConfigurationScript`/
  `URL` inside a running CFRunLoop on macOS. `wide_ptr_to_string`
  (`windows.rs` 337, 341) is an `unsafe fn`: a test would need `unsafe` to
  fabricate a `GlobalAlloc`-owned wide string, and `GlobalFree` must only ever
  see `GlobalAlloc` memory.
- `phoenix-computer` synthetic input (`computer_windows.rs` 210, 276, 319):
  needs an interactive desktop session; `SendInput`/`SetCursorPos` move the
  real pointer and inject keystrokes. Read-only enumeration (15), the
  `on_window` callback (27, 30), the capture-outcome contract (105) and the
  `EnumWindows` declaration (446) are tested on Windows through
  `capture(false)` and `capture_desktop_bmp`; pixel-level screenshot assertions
  and the input calls inside 210, 276 and 319 are not.
- `phoenix-unified-exec` job-object ownership (36, 83): the success path is
  covered through spawned children; assigning the test runner itself to the
  kill-on-close job would terminate the runner on drop, so handle validity for
  the current process cannot be tested.
- `phoenix-supervisor` `GenerateConsoleCtrlEvent` (234): the invalid-group error
  mapping is tested on Windows, but delivering CTRL_BREAK to a live console
  process group needs an interactive console and would interrupt it.
