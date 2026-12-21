# Unsafe-boundary register

Date: 2026-12-10 (final recount on `6f71e0d2`). Read-only source audit: no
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
- Elimination groups: `5c874ba5` (A, 5 sites), `8b66deef` (B, 11 sites),
  `6d720394` (C, 6 sites) = **22 eliminated**.
- Round 4a/4b: `e5a1e10a` (sandbox 95 to 30 literal blocks, proxy callback and
  extern safety), `7499e33e` (std handle/error accessors, thread-local capture
  state, safe callback types).
- Round 5: `87eeb3b4` (proxy), `cfe2b9b6` (sandbox/computer), `01178d11`
  (vitals, security, unified-exec, superagent).
- Final recount 2026-12-10 (`6f71e0d2`): last eliminations - `OpenProcess`/
  `CloseHandle` replaced by `OwnedHandle`, console modes declared `safe fn`,
  `MaybeUninit` for the `sigaction`/`termios` out-parameters,
  `kCFRunLoopDefaultMode` as a safe static, and the `SetHandleInformation`
  calls consolidated behind `make_inheritable`.
- Test coverage: `7a9b0d78` added safe-contract tests (no site or wrapper
  changed). Later test rounds added pure-helper tests in
  `phoenix-outbound-proxy`, argument-validation tests in
  `phoenix-agent-types-platform`, `phoenix-computer` helper/window-gone tests,
  `phoenix-unified-exec` process-tree tests, `phoenix-supervisor` signal tests,
  WinHTTP invalid-configuration/current-user tests, a `phoenix-sandbox`
  DACL-query error-path test, and `phoenix-superagent` watchdog tests; no site
  or wrapper changed.

**Final total: 85 operations / 109 literal occurrences in 9 crates**
(independent re-read, 2026-12-10, tree at `6f71e0d2`). The 109 literals are 106
three-alternative occurrences plus 3 `unsafe extern` blocks. The reduction lane
reported **86** operations; this re-read counts **85**. The one-operation
difference is one of two judgment calls in the reduction arithmetic: the Win32
process-handle path (the previous register counted the `CloseHandle`
`unsafe extern` declaration and its call as two operations, so converting them
to `OwnedHandle` nets -2 here; the lane's 86 implies -1), or the now-safe
`kCFRunLoopDefaultMode` read (counted as -1 here, and as no reduction if the
lane still counts the OS read as an operation). The console-mode change is -3
either way (three call blocks removed, extern declarations unchanged). The
`dfe044e4`
baseline was 100 operations / 211 literal occurrences. The two numbers differ
because the workspace forbids multiple unsafe operations per block: one
operation can now be several literal blocks, and one `unsafe extern` block
declares several operations.

## Counting rule and justification classes

A **literal occurrence** is one `unsafe` keyword match in code: an
`unsafe { ... }` block/expression, an `unsafe fn`, an `unsafe impl`, an
`unsafe extern` block, or an `unsafe extern "..." fn` type. `unsafe` in
comments, doc text, string literals, test names and `#![forbid(unsafe_code)]`
is not a site.

An **operation** is one logical interaction with the OS/vendor boundary.
Blocks that jointly implement one interaction count once: a call plus the
adoption of the handle it returned, the same API repeated for one purpose
(two `GetSystemMetrics` calls, `SetHandleInformation` for a set of inherited
handles), or a struct initialization paired with the call that fills it. Each
C ABI function declaration in an `unsafe extern` block is its own operation
(the block is only a container); this keeps the count comparable with the
original register, which counted `unsafe extern` declarations individually
(macos.rs 6, computer_windows.rs 2, process.rs 1, windows_console.rs 1 = 10).
An `unsafe impl`/`unsafe fn` type declaration is one operation.

Recount command (2026-12-10):

```powershell
rg --count-matches 'unsafe\s*\{|unsafe\s+fn|unsafe\s+impl' crates -g '*.rs'
rg --count-matches 'unsafe\s+extern' crates -g '*.rs'
```

The three-alternative pattern matches **106** occurrences; `unsafe extern`
adds **3** blocks (macos.rs, process.rs, windows_console.rs) for **109**
literal occurrences. Per area: plugins/tools 36 (unified-exec 9, computer 27),
platform/security 33 (sandbox 28, security 5), agent-types-platform 19
(17 + 2 `unsafe extern`), platform/network 16 (outbound-proxy; 15 + 1
`unsafe extern`), agent-types 2, supervisor 2, tui-palette 1.
`phoenix-vitals` and `phoenix-superagent` have none.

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

Column values in the operation lists:

- **SAFETY**: `yes` = a `// SAFETY:` comment at the site or a documented ABI
  contract on the extern block; `yes*` = function-level contract only.
- **Wrapper**: `yes` = reachable only through a safe (non-`unsafe`) API; `no` =
  no safe API exists; `n/a` = test-only code.
- **Test**: `yes` = a test exercises the safe contract where the site
  compiles; `no` = none found; `n/a` = test-only code.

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

### Round 5 recount (2026-12-09)

- `01178d11` - **phoenix-vitals, 3 operations + the module deleted.** The
  Windows process-name probe (`OpenProcess`, `QueryFullProcessImageNameW`,
  `CloseHandle`) was replaced by `sysinfo`; the crate is fully safe.
- `01178d11` - **phoenix-security, 1 operation.** The two
  `prctl(PR_SET_DUMPABLE, 0)` blocks were consolidated behind one
  `disable_dumping` helper.
- `01178d11` - **phoenix-unified-exec, 2 unsafe operations eliminated; literal
  blocks 4 to 9.** `mem::zeroed` for the job limits became `Default::default`,
  and the manual `CloseHandle` of the process handle became `OwnedHandle`
  ownership. The literal count rose because the single attach block - which
  performed six unsafe operations - was split into six one-operation blocks
  (create, adopt, configure, open, adopt, assign), each with its own SAFETY
  invariant; the workspace denies `multiple_unsafe_ops_per_block`. The file's
  operation count is unchanged at 4.
- `01178d11` - **phoenix-superagent, 1 operation.** The watchdog reaps through
  the safe child-handle API instead of `libc::kill`; the crate is fully safe.
- `87eeb3b4` - **phoenix-outbound-proxy.** The CFNetwork globals became
  `safe static` reads (11 literal blocks) and `wide_ptr_to_string` became a
  safe function with one owned-wide-string invariant (1 block); 29 literal
  blocks to 17.
- `cfe2b9b6` - **phoenix-sandbox, 1 operation.** The no-op handle flag was
  removed.
- `cfe2b9b6` - **phoenix-computer, 0 operations.** `SendInput` blocks were
  narrowed to one unsafe call each (the `INPUT` construction is safe); the
  literal blocks were re-partitioned, the operations are unchanged.

## 2. Site register (final recount)

Line numbers refer to the current working tree. Justification classes and the
SAFETY/wrapper/test verdicts are stated per crate; every operation below is
class A.

### phoenix-outbound-proxy - 18 operations (16 literal occurrences)

`crates/platform/network/phoenix-outbound-proxy/src/outbound_proxy/macos.rs`
(CFNetwork/CoreFoundation, macOS only) and `windows.rs` (WinHTTP, Windows
only). All documented and wrapped in a safe API; the OS paths are not all
tested (section 8).

Operation groups (`macos.rs` unless noted):

- `60` `unsafe extern "C"` block - three declared functions = 3 operations:
  `CFNetworkCopyProxiesForURL`, `CFNetworkExecuteProxyAutoConfigurationURL`,
  `CFNetworkExecuteProxyAutoConfigurationScript` (the CFNetwork globals,
  including `kCFRunLoopDefaultMode`, are `safe static` reads and add no
  operation).
- `204` `CFNetworkCopyProxiesForURL` and the create-rule adoption of its array.
- `287` `CFNetworkExecuteProxyAutoConfigurationScript`.
- `331` `CFNetworkExecuteProxyAutoConfigurationURL`.
- `364` adopt the create-rule run-loop source.
- `377` `CFRunLoopSourceInvalidate`.
- `390` dereference the callback's `PacRunLoopState`.
- `396` retain the callback array under the get rule.
- `456` `CFEqual`.
- `464` `CFURLCreateWithString` and the create-rule adoption.
- `windows.rs:65` `WinHttpGetProxyForUrl`.
- `windows.rs:118` `WinHttpGetIEProxyConfigForCurrentUser`.
- `windows.rs:177` scan and slice the WinHTTP-owned wide string.
- `windows.rs:198` `GlobalFree`.
- `windows.rs:212` `WinHttpOpen`.
- `windows.rs:234` `WinHttpCloseHandle`.

Tests: bypass matching, null `GlobalWideString`/`ProxyInfo`, WinHTTP error
classification, UTF-16 encoding, proxy-list mapping, current-user IE
configuration, `WinHttpGetProxyForUrl` argument rejection, and the WinHTTP
session open/close wrapper. The successful proxy query and the CFNetwork
proxy/PAC calls are untestable in CI (section 8).

### phoenix-agent-types-platform - 24 operations (19 literal occurrences)

`crates/contracts/phoenix-agent-types-platform/src/platform/`. All documented
and wrapped (test-only operations are `n/a`); the tty success path is not
tested in CI.

- `process.rs:54` `gmtime_r`.
- `process.rs:60` `strftime_l`.
- `process.rs:111` `proc_pidpath`.
- `process.rs:170` `kill` in `send_signal`.
- `process.rs:182` `signal(SIGINT, handler)`.
- `process.rs:329` `sysctl(KERN_PROC_PID)`.
- `process.rs:375` `unsafe extern "system"` block - four declared functions =
  4 operations: `OpenProcess` (now a `safe fn`), `QueryFullProcessImageNameW`,
  `GetExitCodeProcess`, `GetProcessTimes`.
- `process.rs:404` adopt the `OpenProcess` handle as `OwnedHandle` = 1
  operation (the call itself is safe; `OwnedHandle` closes it once).
- `process.rs:414` `QueryFullProcessImageNameW`.
- `process.rs:424` `GetProcessTimes`.
- `process.rs:445` `GetExitCodeProcess`.
- `process.rs:628` `waitid` (test).
- `process.rs:657` zeroed `sigaction` out-parameter and the query (test) = 1
  operation.
- `terminal.rs:75` zeroed `termios` out-parameter and `tcgetattr` = 1
  operation.
- `terminal.rs:86` `tcsetattr`.
- `windows_console.rs:23` extern block - four declared functions = 4
  operations: `GetConsoleMode`; `SetConsoleMode`, `GetConsoleOutputCP` and
  `GetConsoleCP` are declared `safe fn` and add no unsafe call.
- `windows_console.rs:46` `GetConsoleMode`.
- `dirs.rs:149` + `153` `set_var`/`remove_var` in the test helper = 1
  operation.

Tests: process identity, liveness, the signal helper, the SIGINT shield,
Darwin process records, the Win32 wrappers and argument-validation paths;
Windows console; `read_attrs`/`write_attrs` on a non-tty pipe (the success
path needs a live controlling terminal); `dirs.rs` is test-only.

### phoenix-sandbox - 18 operations (28 literal occurrences)

`crates/platform/security/phoenix-sandbox/src/windows.rs` (Windows only). All
documented and wrapped; Windows tests cover the elevation probe, a real
restricted-token `cmd.exe` run, the DACL grant/revoke round trip and the
invalid-SID, missing-root and DACL-query error paths.

- `54` + `63` + `68` current-process pseudo-handle, `OpenProcessToken` and the
  token adoption = 1 operation.
- `86` `LocalFree` in `LocalAllocation::drop`.
- `102` `ConvertStringSidToSidW`.
- `120` `GetLengthSid` and the SID byte slice.
- `301` `GetTokenInformation` elevation query.
- `628` + `649` `CreateRestrictedToken` and the token adoption = 1 operation.
- `604` `SetHandleInformation` through the single `make_inheritable` helper
  (pipe write end and inherited standard handles) = 1 operation.
- `701` + `728` + `731` `CreateProcessAsUserW` and the process/thread handle
  adoptions = 1 operation.
- `735` + `742` + `754` + `765` job creation, adoption, limit configuration
  and process assignment = 1 operation.
- `778` `ResumeThread`.
- `797` `WaitForSingleObject`.
- `801` `GetExitCodeProcess`.
- `848` + `876` + `904` `GetNamedSecurityInfoW`, `GetAclInformation` and the
  ACL byte slice = 1 operation.
- `946` + `966` `AddAce` and `SetNamedSecurityInfoW` (grant) = 1 operation.
- `994` `InitializeAcl`.
- `1003` `AddAce` (rewrite).
- `1019` `SetNamedSecurityInfoW` (rewrite).

### phoenix-computer - 11 operations (27 literal blocks)

`crates/plugins/tools/phoenix-computer/src/computer_windows.rs` (Windows
only). All documented and wrapped; read-only enumeration, the callback,
capture-outcome and helper tests exist, synthetic input is untested.

- `36` + `41` + `51` + `82` enumerate windows and read each window's
  visibility, title and rect = 1 operation.
- `97` + `102` foreground window and title = 1 operation.
- `123` + `125` screen metrics = 1 operation.
- `131` + `136` + `139` + `142` + `145` + `185` desktop capture (DC, memory
  DC, bitmap, select, `BitBlt`, `GetDIBits`) = 1 operation.
- `202` + `204` + `206` + `208` release the capture objects = 1 operation.
- `249` window rect.
- `257` + `271` + `311` `SetCursorPos` = 1 operation.
- `263` + `295` `SetForegroundWindow` = 1 operation.
- `289` wheel `SendInput`.
- `343` mouse `SendInput`.
- `366` key `SendInput`.

### phoenix-security - 5 operations (5 literal blocks)

All documented. `process_hardening` has Unix/Windows/Linux tests; the
bubblewrap binary entry point is the only operation without a safe API and
without a CI test, and the macOS `ptrace` call is untestable in CI.

- `process_hardening/mod.rs:41` `prctl(PR_SET_DUMPABLE, 0)` (one
  `disable_dumping` helper serves every caller).
- `process_hardening/mod.rs:77` `ptrace(PT_DENY_ATTACH)`.
- `process_hardening/mod.rs:100` `setrlimit(RLIMIT_CORE)`.
- `process_hardening/mod.rs:119` `env::remove_var` during pre-main hardening.
- `bin/bwrap.rs:28` call `bwrap_main` (binary entry point, wrapper `no`).

### phoenix-unified-exec - 4 operations (9 literal blocks)

`crates/plugins/tools/phoenix-unified-exec/src/process.rs`. All documented and
wrapped; the process-tree tests exercise attach, terminate and drop on both
platforms.

The 9 literals for 4 operations are deliberate: `multiple_unsafe_ops_per_block`
is denied workspace-wide, so the attach path is six one-operation blocks -
create, adopt, configure, open, adopt, assign - each carrying its own SAFETY
invariant, instead of the single six-operation block the file had at
`dfe044e4` (4 literals). The split adds no boundary; it makes each unsafe
operation independently auditable. Two unsafe operations (`mem::zeroed` and the
manual `CloseHandle`) were eliminated in the same change.

- `36` `TerminateJobObject`.
- `48` `kill(-pgid, SIGKILL)`.
- `80` + `86` + `97` + `111` + `118` + `123` attach: create the job, adopt it,
  configure it, open the process, adopt it and assign it = 1 operation.
- `197` `kill(-pid, 0)` probe (test).

### phoenix-agent-types - 2 operations (2 literal blocks)

`crates/contracts/phoenix-agent-types/src/memory_release.rs` (Linux/glibc
only; the functions are no-ops elsewhere). Both documented, wrapped and
tested on `linux/gnu`.

- `6` `mallopt(M_ARENA_MAX, 8)`.
- `16` `malloc_trim(0)`.

### phoenix-supervisor - 1 operation (1 literal block)

`crates/hosts/phoenix-supervisor/src/process.rs`. Documented and wrapped.

- `233` `GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid)`.

Amended 2026-12-21 (U3): the snapshot's other operation, `165`
`kill(pid, signal)`, no longer exists - POSIX signalling now goes through
`rustix::process::kill_process` (rustix 1.1.6), a safe wrapper over the same
`kill` syscall. The supervisor tests are `#[cfg(all(test, unix))]` except for a
Windows test of the `GenerateConsoleCtrlEvent` error mapping
(`request_stop(u32::MAX)`); the successful CTRL_BREAK delivery to a live console
process group is untested.

### phoenix-tui-palette - 1 operation (1 literal block)

`crates/plugins/desktop/phoenix-tui-palette/src/palette/osc11.rs` (Unix only).

- `333` `libc::poll` - retained: std has no `poll`/`select`, and a timeout read
  of a terminal needs it. Documented and wrapped; `osc11_tests.rs` drives
  `read_terminal_reply` through an isolated pipe, which exercises the call.

### phoenix-vitals - 0 operations (fully safe)

Round 5 (`01178d11`): the Windows process-name probe was replaced by
`sysinfo` and the Windows module was deleted. No `unsafe` remains.

### phoenix-superagent - 0 operations (fully safe)

Round 5 (`01178d11`): the watchdog reaps through the safe child-handle API.
No `unsafe` remains.

## 3. Per-crate summary

| Crate | Operations | Literal occurrences | All documented | All wrapped | All tested |
|---|---:|---:|---|---|---|
| phoenix-outbound-proxy | 18 | 16 | yes | yes | **no** |
| phoenix-agent-types-platform | 24 | 19 | yes | yes | yes |
| phoenix-sandbox | 18 | 28 | yes | yes | yes |
| phoenix-computer | 11 | 27 | yes | yes | **no** |
| phoenix-security | 5 | 5 | yes | **no** (bubblewrap binary) | **no** |
| phoenix-unified-exec | 4 | 9 | yes | yes | yes |
| phoenix-agent-types | 2 | 2 | yes | yes | yes |
| phoenix-supervisor | 2 | 2 | yes | yes | yes |
| phoenix-tui-palette | 1 | 1 | yes | yes | yes |
| **Total** | **85** | **109** | **85/85 (100%)** | **84/85 (98.8%)** | see notes |

Amended 2026-12-21 (U3): the `phoenix-supervisor` row is superseded - the crate
now has 1 operation (1 literal block) after `kill` moved to
`rustix::process::kill_process`. The table (and the section 4 justification row
for the crate) keeps the 2026-12-10 snapshot values, and the aggregate totals
were not recomputed.

Exactly one operation (the bubblewrap binary entry point) has no safe API, so
the wrapper column is 84/85. Test-only operations are `n/a` and are treated as
wrapped. "All tested" treats `n/a` test-only operations as passing. Crates
marked **no** have documented untestable OS paths (section 8);
`phoenix-security` is also the crate with the unwrapped operation.

## 4. End-state statement

### Crates at zero unsafe

- **155 crates carry `#![forbid(unsafe_code)]` (157 roots) and contain no
  `unsafe` in their own source.** `phoenix-cli` and `phoenix-file-search` each
  expose a lib and a bin root, hence 157 roots in 155 crates.
- Five further crates have zero unsafe but no forbid root: `phoenix-tools`
  (a workspace-member facade whose `lib.rs` carries no crate-level allow or
  forbid attribute),
  the two vendored third-party path dependencies `swiftide-core` and
  `swiftide-indexing` under `phoenix-graph-engine/vendor`, and `phoenix-vitals`
  and `phoenix-superagent`, which reached zero in round 5.
- The 9 crates that still contain `unsafe` are the FFI exceptions and cannot
  carry `forbid(unsafe_code)` while their OS boundary exists.

### Why the remaining 9 cannot reach zero

Reaching zero would mean deleting the OS functionality each crate exists to
provide, or adding a dependency that has not been verified. The exact upstream
gap per crate:

| Crate | Operations | Upstream gap |
|---|---:|---|
| phoenix-outbound-proxy | 18 | No safe CFNetwork proxy/PAC API in the dependency graph (`system-configuration` exposes CoreFoundation wrappers, not the CFNetwork proxy functions), and `windows-sys` exposes WinHTTP as raw `unsafe extern`. Removing the calls removes system-proxy discovery (PAC, IE settings). |
| phoenix-agent-types-platform | 24 | No safe `std` API for termios, `kill`/`signal`, `sysctl`/`proc_pidpath`, or the Win32 process/console calls; `windows-sys` is raw bindings. Removing them removes tty repair, suspend/resume, liveness, process identity and console mode. |
| phoenix-sandbox | 18 | Restricted-token creation, SID/DACL editing and `CreateProcessAsUserW` are Win32 security APIs; `windows-sys` provides only raw bindings and there is no verified safe wrapper in the graph. |
| phoenix-computer | 11 | `EnumWindows`, GDI capture (`BitBlt`/`GetDIBits`) and `SendInput` are Win32 user32/gdi32 APIs exposed raw by `windows-sys`; no safe wrapper. |
| phoenix-security | 5 | `prctl`, `ptrace` and `setrlimit` are OS process-control syscalls with no safe `std` equivalent; the bubblewrap binary exposes only the C `bwrap_main` entry point. |
| phoenix-unified-exec | 4 | No safe `std` API for Win32 job objects or POSIX process-group signalling; `windows-sys` and `libc` are raw bindings. |
| phoenix-agent-types | 2 | `mallopt`/`malloc_trim` are glibc allocator tuning with no safe `std` equivalent. |
| phoenix-supervisor | 2 | No safe `std` API to signal an arbitrary process or send a Windows console control event. |
| phoenix-tui-palette | 1 | No safe `std` poll API (std has no `poll`/`select`); a timeout read of a terminal needs `libc::poll`. |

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
| `unsafe` sites | 137 | **85 operations / 109 literal occurrences (2026-12-10, `6f71e0d2`)** | recount commands above plus the per-crate reading in section 2; down from the 100-operation / 211-literal `dfe044e4` baseline. The reduction lane reported 86 operations; the independent re-read counts 85 (one-operation difference, see the total paragraph) |
| `allow`/`expect` attributes | 1,177 | **102** | `rg --count-matches '#!?\[(allow\|expect)\b' crates -g '*.rs'` (2026-12-10); 9 more are `cfg_attr`-wrapped and not counted (111 with them) |
| `#![forbid(unsafe_code)]` roots | not recorded | **157 in 155 crates** | `rg -l '#!\[forbid\(unsafe_code\)\]' crates -g '*.rs'` |
| Clippy-verified crates | - | **phoenix-provider-contracts** | `cargo clippy -D warnings` green at `3883a300` (last recorded) |

The `allow`/`expect` count uses
`rg --count-matches '#!?\[(allow|expect)\b' crates -g '*.rs'`; adding the 9
`cfg_attr`-wrapped occurrences would give 111. The `unsafe` count uses the
literal and operation rules in "Counting rule and justification classes".

Final recount 2026-12-10 (`6f71e0d2`): **109 literal occurrences** (106
three-alternative + 3 `unsafe extern`) measured on the working tree, grouped
into **85 operations** by reading every block (section 2). The earlier
2026-12-08 drift note (211 literal occurrences after the one-operation-per-block
split) is superseded: rounds 4a/4b, round 5 and the final reduction removed most
of those blocks. The per-crate tables in section 2 are no longer the
`dfe044e4` row list; they are the current operation groups.

Verification status (2026-12-10): this recount is source-only. Two items
remain unverified from the final reduction pass: the `cargo check` gates for
`phoenix-agent-types-platform`, `phoenix-sandbox` and `phoenix-outbound-proxy`
are queued, and `phoenix-computer` was skipped as a dirty tree in the last
pass.

## 6. `#![forbid(unsafe_code)]` coverage by area

Measured on 2026-12-10: **157 crate roots in 155 crates** (157 files; two
crates, `phoenix-cli` and `phoenix-file-search`, expose both a lib and a bin
root).

| Area | Crate roots | Representative crates |
|---|---:|---|
| `crates/plugins` | 83 | tools (16), memory (13), desktop (9), work (8), agents (8), delegation (6), scheduling (5), governance/learning (4 each), proactive/protocols (3 each), models (2), integrations/goals (1 each) |
| `crates/platform` | 36 | storage (21), durable (7), runtime (4), security (2), speech (1), observability (1) |
| `crates/hosts` | 23 | CLI (2 roots), API family (18), web, host-composition, shared helpers |
| `crates/contracts` | 8 | provider formats/types/contracts, TUI session, usage types, SDK types, model config, agent-types-incident |
| `crates/kernel` | 7 | core, config, contracts, plugins, events, plugin-sdk, arch-tests |
| **Total** | **157** | |

## 7. Ranked gap list (next work items)

1. **phoenix-outbound-proxy - 18 operations, OS-path FFI partly tested.** The
   largest boundary surface: WinHTTP proxy discovery/PAC on Windows and
   CFNetwork proxy/PAC on macOS. Pure helpers and the WinHTTP
   argument-rejection/current-user configuration paths are tested. The
   successful proxy query needs a live proxy/PAC endpoint, and non-null
   `GlobalWideString` ownership is untestable without `unsafe` in the test.
2. **phoenix-computer - 11 operations, synthetic input untested.** Read-only
   enumeration (including the callback), the capture-outcome contract and the
   pure helpers have Windows tests; `SendInput`/`SetCursorPos` need an
   interactive desktop to assert deterministically.
3. **phoenix-security - 5 operations, 1 unwrapped, 1 untested.** The
   bubblewrap binary is the only operation with no safe API; the macOS
   `ptrace` call remains untestable in CI.
4. **phoenix-supervisor Windows stop path - 1 operation.** The invalid-group
   error mapping has a Windows test; successful CTRL_BREAK delivery needs a
   real console process group.
5. **phoenix-agent-types-platform tty success path - 2 operations.** The
   calls are exercised on a non-tty descriptor; a pty-based test would need
   unsafe `libc` calls in the test itself.
6. **phoenix-unified-exec job ownership - 1 operation.** The success path is
   covered through spawned children; assigning the test runner itself to the
   kill-on-close job would terminate the runner on drop, so handle validity
   for the current process cannot be tested.
7. **Missing SAFETY comments: none.** Every operation carries a `// SAFETY:`
   comment or a documented ABI contract on its extern block.
8. **Documentation depth (not a missing contract).** The extern blocks in
   `macos.rs`, `process.rs` and `windows_console.rs` rely on their block-level
   ABI contract; individual declarations are not separately annotated.

## 8. Untestable in CI

- `phoenix-security` `bin/bwrap.rs` (28): needs a Linux host with vendored
  bubblewrap/libcap and a user namespace; exposes no safe library API. The
  `bwrap_argv` marshalling helper and its tests are
  `#[cfg(all(target_os = "linux", bwrap_available))]`, so on non-Linux builds
  only the platform-refusal `main` compiles.
- `phoenix-security` macOS `ptrace(PT_DENY_ATTACH)` (77): needs a macOS host
  and permanently disables debugging of the calling process.
- `phoenix-agent-types-platform` `terminal.rs` success path (75, 86):
  needs a live controlling terminal; a pty test would require unsafe `libc`
  calls.
- `phoenix-outbound-proxy` WinHTTP/CFNetwork OS paths (`windows.rs` 177, 198;
  `macos.rs` 60, 204, 287, 331, 364, 377, 390, 396, 456, 464): the
  successful WinHTTP proxy query and the macOS proxy/PAC calls need a live
  system proxy or PAC endpoint plus network access; the WinHTTP-owned strings
  and the macOS CFNetwork globals/functions only exist on their real host, and
  the macOS PAC run loop needs a macOS host with configured proxies. The
  invalid-PAC failure path of `WinHttpGetProxyForUrl` (65) and the
  current-user configuration read (118) are tested. The PAC result callback
  (390, 396) is only reached from the execute functions inside a running
  CFRunLoop on macOS.
- `phoenix-computer` synthetic input (`computer_windows.rs` 257, 263, 271,
  289, 295, 311, 343, 366): needs an interactive desktop session;
  `SendInput`/`SetCursorPos` move the real pointer and inject keystrokes.
  Read-only enumeration, the callback, the capture-outcome contract and the
  helpers are tested on Windows; pixel-level screenshot assertions are not.
- `phoenix-unified-exec` job-object ownership (80, 86, 97, 111, 118, 123): the
  success path is covered through spawned children; assigning the test runner
  itself to the kill-on-close job would terminate the runner on drop.
- `phoenix-supervisor` `GenerateConsoleCtrlEvent` (234): the invalid-group
  error mapping is tested on Windows, but delivering CTRL_BREAK to a live
  console process group needs an interactive console and would interrupt it.
