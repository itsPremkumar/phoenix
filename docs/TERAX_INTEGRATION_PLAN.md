# Terax AI backend integration

Status: implemented in the Phoenix workspace; targeted tests pass. Workspace-wide verification is recorded in [Verification](#verification).

## 1. Source baseline and selection method

[Terax AI](https://github.com/crynta/terax-ai) is a Tauri 2 + Rust terminal-first development environment. Phoenix was compared against commit [`5502f826a6476556182ddbe1466ec2ba94c0fd47`](https://github.com/crynta/terax-ai/commit/5502f826a6476556182ddbe1466ec2ba94c0fd47) (2026-10-19, Apache-2.0). The complete Rust backend under `src-tauri/src/modules` was reviewed, including `pty`, `proc`, `fs`, `shell`, `agent`, `control`, `workspace`, `secrets`, `lsp`, `git`, `history`, `net`, and the Tauri runtime/plugin modules.

Phoenix already owns equivalent surfaces for most of that backend. The integration therefore only adopts mechanisms that fill a concrete gap and fit Phoenix's existing ownership and policy boundaries. A mechanism was rejected when Phoenix already had an equal or stronger implementation, when it only made sense inside Terax's Tauri/UI architecture, or when adopting it would have introduced a second lifecycle for an existing concern. The source was adapted into Phoenix's naming, error types, and crate boundaries; Terax is not a Cargo dependency and none of its Tauri commands or IPC protocol are linked.

## 2. Existing Phoenix coverage that made wholesale porting inappropriate

| Concern | Phoenix implementation | Terax components not adopted |
|---|---|---|
| Agent loop, tools, approvals | `phoenix-agent`, `phoenix-tools`, `phoenix-execpolicy`, `/api/approvals`; persisted runs and budgets | `modules/agent.rs`, `ai_sessions.rs`, `shell/agent_detect.rs`, hook installers |
| Subagents and orchestration | `phoenix-orchestrator`, parent-linked child runs, delegation depth and shared concurrency limits | `shell/hub.rs` and the Tauri event hub |
| IPC and API | Axum routes, SSE streaming, CLI, owner-scoped resources | `control.rs`, `ipc_body.rs`, `crates/terax-control-protocol`, `wire.rs`, `protocol.rs` |
| Configuration | `phoenix-config` with typed TOML/environment layering and validation | Tauri store settings, workspace registry |
| PTY transport and sessions | `phoenix-unified-exec` with portable-pty, poll-based output, 1 MiB head/tail capture, LRU pruning | `pty/queue.rs`, `gate.rs`, `wake.rs`, credit/ack protocol, foreground detection |
| Sandbox and secure execution | `phoenix-sandbox` OS-enforced process sandbox, allowlists, cleared environment, egress/path jails | Terax shell policy and platform sandbox helpers |
| Filesystem reads, search and writes | `fs_read`, `fs_list_dir`, `fs_find`, `fs_grep`, `fs_write`, `apply_patch`, path jail, bounded reads | `fs/grep.rs`, `search.rs`, `index.rs`, watcher and fuzzy matcher |
| Logging | `tracing` across the workspace and persisted audit/events | `tauri-plugin-log`, Terax logging setup |

### 2.1 Assessment against the requested focus areas

- **Terminal/PTY management:** Phoenix already had portable-pty sessions, polled output, and session ids. The missing operations were resize and current-size readback, so only those were adopted.
- **Process lifecycle:** the real gap was descendant cleanup. Job objects and process groups were adopted and connected to normal termination, shutdown, eviction, and one-shot timeouts.
- **Filesystem operations:** Phoenix already had a jailed, bounded writer. The valuable changes were crash-safe replacement and the missing directory/copy operations; atomic writes, bounded recursive copy, and directory creation were adopted without replacing Phoenix's jail or read/search tools. Copy deliberately rejects links rather than rebuilding them.
- **Secure command execution:** Phoenix's allowlist, cleared environment, execpolicy, approvals, and OS sandbox remain authoritative. Terax's shell policy was not duplicated; the capture runner inherits the same command construction and policy checks.
- **Permissions and approvals:** Phoenix's call-bound approvals, session grants, auto-review, escalation, and scheduler fail-closed behavior are already broader than Terax's Tauri permission surface. No second approval model was added.
- **AI agent and tool execution:** `phoenix-agent` and `phoenix-tools` already provide the persisted loop, budgets, cancellation, and policy dispatch. Terax's agent module is UI-coupled and was not ported.
- **Subagent orchestration:** Phoenix's parent-linked child runs, delegation depth, shared concurrency, and collect/list tools remain authoritative. Terax's hub/event model was not imported.
- **Error handling and logging:** Phoenix error enums were extended only where the new operations need distinct failures (`NotTty`, `Resize`), and the new paths use the existing `tracing` stack. Capture timeout returns partial data rather than converting it into an opaque error.
- **IPC and configuration:** Phoenix's Axum/SSE/CLI and `phoenix-config` were not replaced. No Terax control protocol, Tauri command, or settings store was added.
- **Resource management:** existing session LRU and 1 MiB caps were preserved. The new capture runner bounds each stream, reaps timed-out children, and bounds post-exit draining, which closes a real resource leak without introducing a second flow-control protocol.

Dependency impact is limited to platform crates already used elsewhere in the workspace: `windows-sys`, `libc`, `tracing`, and `rand`. No Terax dependency or transitive Terax crate is present in `Cargo.lock`. These crates are licensed under MIT/Apache-2.0-compatible terms and do not change Phoenix's licensing obligations beyond the source attribution recorded for Terax itself.

## 3. Adopted slices

| Terax source | Phoenix destination | What changed |
|---|---|---|
| `src-tauri/src/modules/proc/job.rs` | `crates/plugins/tools/phoenix-unified-exec/src/process.rs` | Windows job creation and assignment are retained. Phoenix adds Unix process-group termination, a fallible `attach` that callers can downgrade to a warning, and an idempotent explicit `terminate`. |
| `src-tauri/src/modules/proc/capture.rs` | `crates/plugins/tools/phoenix-unified-exec/src/capture.rs` | Rewritten around `tokio::process` and `ProcessTree`. Keeps concurrent draining, per-stream caps, timeout, and the two drain grace periods. Drops Terax's `stop_on_stdout_cap` option to preserve Phoenix's existing "finish or time out, then report truncation" behavior. |
| `src-tauri/src/modules/pty/session.rs` | `crates/plugins/tools/phoenix-unified-exec/src/lib.rs` | Adds `SessionManager::resize` and `pty_size`, PTY-only errors, and keeps the master handle addressable. The existing poll/capture model is unchanged. |
| `src-tauri/src/modules/fs/file.rs` (`write_atomic`) | `crates/platform/security/phoenix-security/src/path.rs` | Keeps the same-directory temporary file, `sync_all`, and rename. Phoenix creates the temporary file through its capability directory with `create_new` and no-follow semantics, uses a random name, preserves existing permissions, and keeps the existing symlink/hard-link rejection. |
| `src-tauri/src/modules/fs/copy.rs`, `src-tauri/src/modules/fs/tree.rs` | `crates/platform/security/phoenix-security/src/fs_ops.rs`, `crates/platform/security/phoenix-security/src/path.rs` | Adapts recursive copy and no-clobber destination semantics into a capability-handle walk with depth, entry and byte bounds. Phoenix creates entries with `create_new`/`create_dir`, removes a partial destination on failure, and rejects symbolic links and hard links instead of recreating them. The numeric-aware directory ordering from `tree.rs` is used by `fs_list_dir`. |

### 3.1 Process-tree containment

`ProcessTree` closes the gap between killing a spawned child and stopping the work that child started. Shells launch pipelines, build tools launch compilers, and a direct child can exit or be killed while descendants keep running.

- **Windows:** the child is assigned to a job object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. `terminate` calls `TerminateJobObject`; dropping the last `ProcessTree` closes the job handle and therefore kills anything still in the job.
- **Unix:** pipe children are spawned with `process_group(0)` and PTY children are already session leaders, so the child pid is the process-group id. `terminate` sends `SIGKILL` to `-pgid`. `Drop` is intentionally inert because Unix has no kernel object that kills a group on close.
- **Failure policy:** containment is defence in depth. If a Windows process cannot be assigned (for example because an outer job forbids nesting), the session logs a warning and continues with the direct-child kill path. A spawn is never failed solely because containment was unavailable.
- **Wiring:** both `ProcessHandle::Pipes` and `ProcessHandle::Pty` carry an optional tree. Normal `terminate`, blocking `terminate` during `Drop`, and LRU eviction all terminate the tree before they kill the direct child. The one-shot capture runner attaches the same containment before waiting.

This does not change the public session API, output format, or the existing `kill_on_drop` fallback.

### 3.2 Bounded one-shot capture

`run_allowlisted_command` in `phoenix-tools` previously spawned with piped stdout/stderr, drained both streams in a joined future, and applied `tokio::time::timeout` around the join. A backgrounded grandchild inheriting the pipes could keep that join alive until the timeout even after the direct child exited, turning a completed command into a false timeout. The new `capture::run`:

1. configures `stdin(Stdio::null())`, piped output, `kill_on_drop`, and (on Unix) a new process group;
2. spawns and attaches `ProcessTree`;
3. drains stdout and stderr concurrently into independent bounded sinks;
4. waits for the direct child with the caller's timeout;
5. on timeout, terminates the tree, starts a direct kill, reaps the child with a bounded wait, and returns `timed_out: true` with partial output;
6. after normal exit, drains for at most 750 ms; after a timeout kill, at most 500 ms; then aborts the readers.

Per-stream caps split the tool's existing `output_limit` equally through `Limits::shared`. Truncation is reported separately for each stream, and the caller keeps the first bytes, matching the old sink behavior. The structured failure payload for a timeout now also reports `truncated`; successful and non-timeout output keeps the previous shape.

Terax's optional `stop_on_stdout_cap` was deliberately not adopted. Killing a command merely because its output exceeded the retention cap would change side effects of commands that Phoenix previously allowed to finish, and would make the truncation result depend on timing.

### 3.3 PTY resize and dimensions

`ProcessHandle::Pty` now keeps its `MasterPty` in a named `master` field instead of `_master`, allowing terminal operations after spawn. `SessionManager` exposes:

- `resize(session_id, rows, cols)` — rejects zero dimensions before touching the platform, returns `ExecError::NotTty` for pipe sessions, and maps platform failures to `ExecError::Resize`;
- `pty_size(session_id)` — reads the kernel's current size, primarily as a diagnostic and test hook.

The default spawn size remains 24×80, matching the previous behavior. The poll protocol, capture semantics, and session pruning are unchanged.

### 3.4 Atomic `PathJail::write_file`

The previous implementation opened the final component without following symlinks and truncated it before writing. A crash or failed write could leave a truncated or partially written file, and replacing a file required an in-place write.

The adapted implementation:

1. validates the final component with `symlink_metadata`, rejecting symlinks and multiply-linked regular files before any write;
2. creates an exclusive, no-follow temporary file in the target's directory through the capability `Dir`, using a random suffix;
3. writes, flushes, and calls `sync_all`;
4. copies the replaced file's permissions to the temporary file;
5. renames the temporary file over the target within the same directory;
6. removes the temporary file on any write, permission, or rename failure.

`write_file` still returns `true` when it created a new file and `false` when it replaced one. The rename is same-directory, so it does not cross filesystems. Path-jail containment, bounded reads, and the existing error variants are unchanged. A failed write leaves the old file intact rather than truncating it.

### 3.5 Bounded workspace copy and directory creation

Phoenix had no way to copy a file or tree, and `fs_write` requires its parent to exist. `apply_patch` can create a text file and move one, but it is not a general binary or directory-copy surface. Two Mutating tools now close that gap:

- `fs_mkdir` creates a directory and any missing parents. Each component is created relative to the previously opened capability handle and is inspected with `symlink_metadata`; a file or symbolic-link component is refused.
- `fs_copy` copies one file or directory tree to a destination that must not exist. Sources may be under any configured root; the destination must be under a configured root and its parent must already exist.

The copy walk starts at the source capability handle and never follows symbolic links. Every entry is checked with `symlink_metadata`; links, device nodes, sockets and other non-regular entries are refused. Regular files are opened read-only with `FollowSymlinks::No` and rejected when `nlink > 1`, so an outside inode cannot be pulled into the workspace. Destination entries use `create_new` and `create_dir`, which also makes the no-overwrite rule race-resistant for each entry.

Budgets are enforced before bytes are copied: 64 directory levels, 10,000 created entries and 64 MiB in total. The root directory counts as one entry. If any step fails, only the entries this call created are removed; the copy is not staged or atomic, so a concurrent reader can observe a partial tree while it is being built. The destination parent is intentionally required rather than created implicitly: the agent can call `fs_mkdir` first, and a typo cannot silently manufacture a new hierarchy. A copy whose destination lies inside the source directory is refused, including when two configured roots overlap.

Directory listings now sort directories before files and use the numeric-aware, case-insensitive ordering adapted from Terax's `natural_cmp`. This makes `fs_list_dir` deterministic across platforms and avoids `file10` appearing before `file2`.

## 4. Deliberate exclusions

These are not silently missing; they were evaluated and rejected for the stated reason.

### 4.1 PTY output queue, credits, and acknowledgements

Terax uses an `OutputQueue` with consumer credits, wakeups, and an exit acknowledgement because its React terminal subscribes to a push stream. Phoenix sessions are tool-owned and pull output with `write_stdin` polling. Adding credits would require a new chunk/ack protocol, change every tool caller, and duplicate the existing bounded poll buffer. Phoenix already caps each session at 1 MiB with a stable head and newest tail and returns only bytes produced since the previous poll. Rejected.

### 4.2 Foreground-process and job detection

Terax tracks foreground jobs so a terminal tab can warn or refuse to close. Phoenix has no terminal tab UI and sessions are explicitly owned by tools; a session is terminated through the manager, LRU eviction, or shutdown. Job detection would add platform readers and state with no consumer. Rejected.

### 4.3 No-replace move

Terax's `fs_move_impl` adds a no-replace move with an optional conflict token. Phoenix exposes text-file moves through `apply_patch`, and the recursive-copy part of that filesystem slice is now implemented as `fs_copy` (section 3.5). A general `fs_move` was still not added: `cap-std`'s directory rename replaces an existing target on Unix, so a no-clobber move would need platform-specific `renameat2`/`renamex_np` plumbing or a copy-and-delete fallback that is no longer atomic. That is a larger operation than the copy gap justified, and it would create a second move path beside `apply_patch`. Deferred until there is a concrete binary/directory-move requirement and a tested no-replace primitive.

### 4.4 Watchers, search index, fuzzy matching

Phoenix already exposes `fs_find` and `fs_grep` with jail enforcement and bounded output, and tools are invoked per request rather than from a persistent editor. Terax's `notify` watcher, persistent index, and `nucleo-matcher` fuzzy search exist to serve its desktop file explorer. Rejected as desktop-specific and duplicative.

### 4.5 Tauri IPC, control server, and wire protocol

Terax's `control.rs`, `ipc_body.rs`, `crates/terax-control-protocol`, `wire.rs`, `protocol.rs`, and `hub.rs` implement a desktop command bridge and a local control surface. Phoenix's contract is its authenticated Axum API, SSE stream, CLI, and in-process services. Importing the Tauri layer would introduce a second IPC/authorization model. Rejected.

### 4.6 Agent sessions and hook installers

Phoenix's `AgentRunner` already provides persisted runs, bounded model/tool loops, approvals, cancellation, budgets, delegation, and tool policy. Terax's `agent.rs` and `ai_sessions.rs` are tied to its Tauri UI and would duplicate that state machine. Hook installers mutate third-party tool configuration and need a separate consent/rollback design; Phoenix's existing hooks crate remains authoritative. Rejected.

### 4.7 Secrets and keyring

Terax uses the platform keyring for provider secrets. Phoenix has `phoenix-secrets` and a separate credential/configuration model. Adopting a second keyring path would split secret ownership and complicate headless operation. Rejected.

### 4.8 LSP, git, network, RSS, and benchmark modules

These support Terax's editor, source-control pane, preview, and release benchmarks. Phoenix's corresponding capabilities are either absent by design or owned by other crates and APIs. They are not process-lifecycle primitives and were not ported. Rejected.

### 4.9 Workspace registry, session UI, WSL, window presentation

`workspace.rs`, `history`, the spaces/tab restoration logic, WSL environment selection, `vibrancy.rs`, `window_presentation.rs`, and `app_menu.rs` are desktop-application concerns. Phoenix is a Rust service/CLI with a served web workspace; it has no Tauri window to decorate or desktop tab layout to restore. Rejected.

### 4.10 Logging plugin

Terax uses `tauri-plugin-log`. Phoenix already uses `tracing` with its own observability and audit layers. The new unified-exec paths emit `tracing` debug/warn events instead of introducing a second logging stack. Rejected.

## 5. Behavior changes and compatibility

- `fs_write` is now atomic. A failed write no longer truncates an existing file. Existing callers still receive the same `created` boolean, and path/approval policy is unchanged. The temporary file is removed on failure.
- Atomic replacement requires the target to accept a same-directory rename. If another process holds an incompatible handle (notably on Windows), the write fails and leaves the old file intact instead of partially overwriting it.
- When writes are allowed, the tool catalog now also advertises `fs_mkdir` and `fs_copy`. Both are Mutating and auto-approved by the default local policy, like `fs_write` and `apply_patch`. `fs_copy` never replaces an existing destination and is not atomic; `fs_mkdir` is idempotent for an existing directory.
- `fs_list_dir` now returns directories before files and uses natural, case-insensitive ordering. Callers that depended on filesystem iteration order should sort explicitly.
- A command that times out under `shell_exec` now kills its descendants as well as the direct child and returns partial output after a bounded drain. The timeout error payload adds `truncated`; existing fields remain.
- A command whose direct child exits while a background descendant keeps the pipes open now returns after the drain grace instead of waiting for the tool timeout. This is the intended fix, but it means late output from a background descendant may be omitted.
- Managed pipe sessions on Unix now run in their own process group; managed PTY sessions additionally attach a process tree. Killing a session therefore reaches descendants. On Windows, job assignment is best-effort and logged when unavailable.
- PTY sessions can be resized. Pipe sessions return `ExecError::NotTty`; zero rows or columns are rejected with `ExecError::Resize`.
- New `tracing` debug/warn events cover session start, termination, pruning, and unavailable containment. Event payloads contain ids, programs, pids, transports, and errors, not command output or environment values.

## 6. Security and resource invariants

- Path containment is still checked before every write; the atomic path does not canonicalize through symlinks or bypass the capability directory.
- Existing symlinks and multiply-linked targets are rejected before the temporary file is created.
- Temporary names are randomized and created with `create_new` and `FollowSymlinks::No`; an existing file or link at a candidate name causes a retry rather than a follow.
- The temporary file is always removed on a failed write, permission copy, or rename.
- `fs_copy` walks through capability directory handles and inspects every entry without following links. Symbolic links, non-regular entries, and regular files with `nlink > 1` are refused. The destination must not exist, destination entries are created with `create_new`/`create_dir`, and a failed copy removes the partial destination.
- `fs_copy` is bounded to 64 levels, 10,000 entries, and 64 MiB. Counts are checked before each entry and byte budget is reserved before a file is copied. It refuses to place a directory inside itself.
- `fs_mkdir` creates one component at a time through the root capability, rejecting a file or symlink at any component; it never follows a pre-staged link out of the workspace.
- Capture remains bounded per stream; excess bytes are counted as truncated and discarded while the pipe continues to be drained to avoid child deadlock.
- A timed-out one-shot command is terminated through the tree, then the direct child is reaped with a bounded wait. Session ids and LRU limits are unchanged.
- Containment failures degrade to direct-child termination and are logged; they never silently widen the tool allowlist or sandbox.

## 7. Verification

Targeted commands and results are recorded below. Counts refer to the tests in the named package and may include pre-existing tests.

| Command | Result |
|---|---|
| `cargo check -p phoenix-unified-exec --tests` | Pass |
| `cargo test -p phoenix-unified-exec` | 18 passed |
| `cargo test -p phoenix-security path::tests` | 13 passed |
| `cargo check -p phoenix-tools --tests` | Pass |
| `cargo test -p phoenix-tools shell_` | 6 passed |
| `cargo check --workspace --all-targets` (isolated target directory) | Pass |
| `cargo test -p phoenix-security --lib` (filesystem slice) | 72 passed |
| `cargo test -p phoenix-tools --lib` (filesystem slice) | 76 passed |
| `cargo test -p phoenix-cli --lib` (filesystem slice) | see the table note below |
| `cargo check -p phoenix-cli --lib` (filesystem slice) | Pass |

The filesystem slice re-ran the two owning packages end to end after the copy and directory
tools landed: `phoenix-security` reports 72 passing tests (13 in `path::tests` plus the new
`fs_ops::tests` and the natural-ordering cases) and `phoenix-tools` reports 76 passing tests,
including `workspace_tools_create_directories_and_copy_bounded_trees`. Both runs used an
isolated target directory so that concurrent workspace builds in the shared directory could
not invalidate the artifacts mid-run.

The `phoenix-cli` change (publishing `fs_mkdir` and `fs_copy` as file-change items) compiles:
`cargo check -p phoenix-cli --lib` passes. Its test binary could not be executed here. Every
attempt to build it was terminated by the environment while several other concurrent
workspace builds were compiling, and the host repeatedly fell below 1 GB of free memory. The
new assertions in the CLI's item-rendering test are therefore unexecuted; rerun
`cargo test -p phoenix-cli` on a quiet host.

Workspace-wide checking initially failed on a merge artifact outside this integration: `crates/phoenix-storage/src/store.rs` contained a duplicated `(` in the migration table introduced by the concurrent OpenClaw parity merge. Removing that one stray line restored compilation; the workspace check then passed. That one-line fix is intentionally separate from the Terax slices and is called out here rather than hidden in the integration.

A second stray character appeared later in the same class of artifact: `crates/hosts/phoenix-cli/src/setup.rs` carried a `<` in front of a doc comment, which made the whole `phoenix-cli` binary fail to compile. The single character was removed so the crate builds again. It is unrelated to this integration and is recorded here for the same reason.

`cargo test --workspace` was attempted twice with an isolated target directory. Both attempts were terminated by the environment while compiling test binaries, with several concurrent workspace test builds competing for about 6 GB of RAM (free memory fell below 1 GB). No test binary reported a failure, but the workspace test run did not complete. The three affected crates and the direct tool integration were tested independently; rerun `cargo test --workspace` when the host is not running concurrent builds.

The Unix-only tests for process-group termination and backgrounded-grandchild drain are compiled but were not executed on this Windows host.

## 8. Attribution and maintenance

Terax AI is Apache-2.0. The license text is retained at [`licenses/Apache-2.0-Terax-AI.txt`](../licenses/Apache-2.0-Terax-AI.txt), and the attribution summary is in [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md). Adapted source files carry a header naming the Terax source path, upstream commit, and license.

When changing these modules, preserve the following:

- do not make pipe draining depend on child exit or vice versa; the drain grace is what prevents a background descendant from pinning the caller;
- do not remove the Unix process-group creation without providing another way to terminate descendants;
- keep `ProcessTree::attach` fallible and keep containment best-effort;
- keep temporary files in the target directory and keep the rename same-directory;
- keep copy entries no-clobber and capability-relative, reject links and multiply-linked regular files, and preserve the depth/entry/byte bounds;
- keep directory creation component-by-component so an intermediate link cannot be followed;
- keep capture and session buffers bounded, and keep timeout paths reaping the direct child;
- do not add Terax as a dependency or copy its Tauri commands; adapt behavior into the owning Phoenix crate.
