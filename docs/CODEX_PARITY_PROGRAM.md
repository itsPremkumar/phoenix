# Codex → Phoenix parity program

**Started:** 2026-10-18
**Status:** Phases 0–1 complete. Phase 2 (runtime core) is in progress — slices 2a and 2b landed 2026-10-19. Phases 3–9 are planned and gated on review checkpoints.

## 1. Locked decisions (2026-10-18)

| Decision | Choice |
|---|---|
| Implementation approach | **Phoenix-native reimplementation** — build each feature fresh in Phoenix's architecture. Keeps Phoenix MIT and independent; no codex-rs dependency; no code copying by default. |
| Near-term scope | **Headless CLI + runtime core first** (Phases 1–2). TUI, app-server, cloud/auth, voice, code-mode come later or are explicit exclusions. |
| Version control | **git initialized** in the Phoenix workspace; baseline commit `e3ca36f`, LF line endings pinned via `.gitattributes`. The Codex reference checkout stays outside the repository (Temp). |

## 2. Reference and licensing

- **Source:** `https://github.com/openai/codex`
- **Pinned commit:** `8c076942cb70fba8e5c4732c23f1faabc4aed484` (2026-10-18, "Allow agent messages to wake idle root sessions behind a feature flag")
- **Verified latest:** `git ls-remote` on 2026-10-18 returned the same hash for `HEAD` and `refs/heads/main`.
- **Local reference checkout:** `C:\Users\PREM KUMAR\AppData\Local\Temp\codex-reference-phoenix-20261018` (full history, partial-blob clone).
- **License:** Codex is Apache-2.0 with root `NOTICE` material (including a Ratatui-derived MIT notice). Phoenix is MIT.
- **Policy:** default is behavioral reimplementation without copying source. If a Codex snippet is ever copied: retain copyright/NOTICE, mark modified files, and record exact commit/path in the provenance log (§9). Never add a codex-rs crate as a dependency.
- Reference paths in this document are relative to `codex-rs/` in the pinned checkout.

## 3. Parity ledger convention

Feature rows use these statuses: `NOT_STARTED`, `IN_PROGRESS`, `IMPLEMENTED` (feature works, evidence recorded), `VERIFIED` (acceptance criteria demonstrated with tests), `EXCLUDED` (documented rationale). No status without evidence. All rows live in this document's phase sections; broad capability rollups remain in `docs/FEATURE_PARITY_MATRIX.md`.

## 4. Phase map

| # | Phase | Scope | Size | Status |
|---|---|---|---|---|
| 0 | Baseline & inventory | Pin clone, git baseline, program doc, Phase 1 inventory | S | **Complete** |
| 1 | Headless CLI parity | `exec` (JSONL, stdin, output files), `resume`/`fork`/`review`, `completion`, `doctor`, `features`, shared flags, security mapping | M | **Slices 1a–1c complete**; `--add-dir`, `--profile`, `--oss`, `--approve-for-me`, `--image` deferred to later phases (rows 14–18, 21) |
| 2 | Runtime core parity | Unified exec, typed tool router lifecycle, execpolicy rules engine, approval extensions, turn diffs, apply-patch engine, interruption | L | **In progress**: slices 2a (apply-patch engine + tool) and 2b (turn-diff tracker + `phoenix apply`) implemented; slices 2c–2g planned |
| 3 | Sandbox platform parity | Windows-first OS containment, Linux bwrap/landlock, macOS seatbelt, network proxy, capability detection, `sandbox setup/uninstall` | L, security-critical | Planned |
| 4 | Config & providers parity | TOML profiles, strict schemas, feature flags, model catalog/manager, Ollama/LM Studio/custom transports, keyring secrets, local login/logout | M | Planned |
| 5 | Interop parity | MCP client + server, skills loader, plugins/hooks over the Phoenix kernel, app-server protocol + SDK, exec-server design | L | Planned |
| 6 | TUI parity | ratatui TUI: composer, slash commands, approval/plan UI, diffs, keymap, notifications, pickers, transcript/pager, themes, snapshot tests | XL | Planned |
| 7 | Memory / history / rollout | Rollout store + compaction, trace/replay, memories read/write, context fragments, fork/resume fidelity | M | Planned |
| 8 | Orchestration parity | Agent roles/graph, thread manager, message board, guardian review, user verification, collaboration modes, worktrees; extends existing bots/swarms | M-L | Planned |
| 9 | Product surfaces | Local equivalents or documented exclusions: cloud tasks, ChatGPT auth, voice/realtime, code-mode/V8, web search, image gen, IDE context, desktop app, marketplace, analytics/otel | Decision-driven | Planned |

## 5. Phase 0 — baseline (complete)

- [x] Verified the pinned Codex commit is the latest `main` (`git ls-remote`, 2026-10-18).
- [x] `git init` + baseline commit `e3ca36f` (97 files, no build output, no secrets, no `rustup-init.exe`).
- [x] `.gitignore` (target, `phoenix.toml`, database files, logs, installer) and `.gitattributes` (LF).
- [x] This document with the Phase 1 inventory below.
- [ ] Follow-up: gate scripts wrapping `cargo check --workspace` / `cargo test --workspace` for per-phase evidence.

## 6. Phase 1 — headless CLI parity

**Goal:** `phoenix exec`-style non-interactive operation with Codex-equivalent flags, JSONL event streaming, session resume/fork/review, and diagnostics — mapped onto Phoenix's existing persisted run/thread model. Current state: `crates/phoenix-cli/src/main.rs` (178 lines) only starts the server; the CLI surface is greenfield (add `clap` subcommands).

**Slice 1a status (2026-10-18):** implemented — prompt intake (`PROMPT`, `-`, piped stdin with a `<stdin>` block; UTF-16 BOM decoding for Windows shells), `--json` JSONL stream (`thread.started`, `turn.started`, agent-message item lifecycle, `turn.completed` with real usage including cached/reasoning tokens, `turn.failed`, `error`), `-o/--output-last-message` (final assistant message read back from SQLite, not concatenated deltas), `--color`, `--ephemeral` (temporary SQLite database removed after the run), `--skip-git-repo-check` (no-op), `-m/--model`, `-C/--cd` (changes the working root before configuration load), `--ignore-user-config`, `--strict-config` (rejects unrecognized top-level keys), `--ignore-rules` (documented no-op), `-s/--sandbox` mapping (read-only tightens; workspace-write never widens; danger-full-access warns), `--dangerously-bypass-approvals-and-sandbox` (`max_auto_risk = privileged`, loud warning), plus `phoenix features` and the default `serve` command. `-i/--image` and `-c/--config` fail loudly as unsupported.

**Slice 1b status (2026-10-19):** implemented — `exec resume` (by thread id or title; `--last` newest, `--all` disables workspace filtering; positional reinterpretation matches Codex: with `--last` and no second positional the first positional is the prompt; no prompt prints the session summary) and `exec fork` (new thread with cloned message rows, original untouched). Live tool-call item events in the JSONL stream: `phoenix-agent` now streams `ToolCallStarted`/`ToolCallCompleted`, which `exec` maps to Codex-style items — `command_execution` (command, aggregated stdout/stderr, exit code, in_progress/completed/failed), `file_change` for `fs_write` (completed only, add/update), and `mcp_tool_call` (server `phoenix`) for every other tool. `--output-schema FILE` is enforced: a bounded (256 KiB) object schema file, a prompt annotation block, and post-turn validation through the shared `phoenix-tools` schema subset (`validate_json_schema`); mismatches emit `turn.failed` and exit 1. Bypass/danger CLI flags write a `security.override` audit event into the run (audit failure aborts the turn). Smoke-verified against a recorded thread: `resume --last` reuses the persisted thread id and `fork` creates a distinct one. Deferred to slice 1c: `exec review`, `completion`, and `doctor` commands.

**Slice 1c status (2026-10-19):** implemented — `exec review` with Codex's flag shape and conflicts (`--uncommitted` | `--base BRANCH` | `--commit SHA [--commit-title TITLE]` | custom `PROMPT`; an empty selection reproduces Codex's guidance message). A bounded git collector in `phoenix-runtime::review` builds the review context: worktree diff plus untracked-file excerpts, merge-base diff for `--base`, `git show` patch for `--commit`, 256 KiB cap with a truncation marker, and clear errors outside a repository. The diff is inlined in the prompt, so review works under read-only policy without shell access. `phoenix completion SHELL` generates clap completions (bash/zsh/fish/powershell) for the full command tree. `phoenix doctor [--json]` reports five read-mostly checks — configuration load, workspace-root jails, SQLite open plus migrations, default-model wiring, and loopback bind — as a schema-versioned camel-case JSON report, exiting non-zero on failure. Doctor surfaced a latent `phoenix-config` bug that is fixed here: Rust `Default` impls for `[server]`, `[database]`, `[tools]`, `[agent]`, `[observability]`, and `[python]` now match their serde field defaults, so omitted sections no longer produce `bind ""`/`port 0` or an empty database URL. Phase 1 CLI parity is complete except for rows deferred by design: `-c/--config` overrides (row 11), `--add-dir` (row 14), `--profile`/`--oss` (rows 15–16), `--approve-for-me` (row 18), and `--image` (row 21).

### 6.1 Feature rows

| # | Codex feature | Codex source | Phoenix plan | Acceptance |
|---|---|---|---|---|
| 1 | `exec [PROMPT]` new non-interactive session | `exec/src/cli.rs` (`prompt`, stdin rules L81-85) | New `phoenix exec` subcommand; prompt positional, `-` or piped stdin reads stdin; piped stdin with prompt appends a `<stdin>` block | Prompt from arg, `-`, and pipe all run one persisted thread; stdin echo semantics match |
| 2 | `--ephemeral` (no session persistence) | `exec/src/cli.rs` L40-42 | Run without writing threads/messages/runs to SQLite | DB file unchanged after ephemeral run |
| 3 | Thread identity + resume data | `exec_events.rs` (`thread.started`) | Emit persisted Phoenix thread id first; `exec resume` accepts it | `thread.started` id resumes into the same thread |
| 4 | `--json` JSONL events (alias `--experimental-json`) | `exec/src/exec_events.rs`, `event_processor_with_jsonl_output.rs` | Typed `ExecEvent` enum: `thread.started`, `turn.started`, `turn.completed`(usage), `turn.failed`, `item.started/updated/completed`, `error`; items: agent_message, reasoning, command_execution, file_change, mcp_tool_call, web_search, todo_list, error | Golden tests: schema-valid JSONL, one terminal event, Phoenix usage aggregates in `turn.completed` |
| 5 | Default human-readable output | `exec/src/event_processor_with_human_output.rs` | Stream assistant text; tool activity using existing report style; `--color` support | Manual + snapshot tests |
| 6 | `-o/--output-last-message FILE` | `exec/src/cli.rs` L72-79 | Write final assistant message bytes exactly | File equals final agent message |
| 7 | `--color always\|never\|auto` | `exec/src/cli.rs` L60-61 | Map to output styling; `auto` = TTY detection | Flag accepted; ANSI absent when never/not-TTY |
| 8 | Exit codes and stdout/stderr split | `exec/src/lib.rs` (verify during implementation) | Success 0; failure nonzero; JSON mode emits `error`/`turn.failed` before exit | Failure-path tests |
| 9 | `--output-schema FILE` (structured final response) | `exec/src/cli.rs` L52-54 | JSON Schema validated final answer, reusing the bounded validator where safe; response is a JSON string message | Invalid schema fails fast; valid schema returns JSON payload |
| 10 | `-m/--model` | `utils/cli/shared_options.rs` L21-23 | Select among configured `[[models]]` in `phoenix.toml` | Unknown model fails with listed options |
| 11 | `-c/--config key=value` overrides, `--strict-config` | `utils/cli/config_override.rs` | Typed overrides for known keys; strict mode rejects unknown fields (matches existing strict security/tools config) | Override + strict tests |
| 12 | `--ignore-user-config` | `exec/src/cli.rs` L44-46 | Skip `phoenix.toml`; env-based defaults only | Config ignored in run |
| 13 | `--ignore-rules` | `exec/src/cli.rs` L48-50 | Accept flag; execpolicy rules engine itself is Phase 2 | Documented no-op until Phase 2 |
| 14 | `-C/--cd DIR`, `--add-dir DIR` | `shared_options.rs` L66-76 | Map to workspace root selection; `--add-dir` extends `[security] workspace_roots` for the invocation only | Path jail honors selection; outside-root access still denied |
| 15 | `-p/--profile NAME` | `shared_options.rs` L34-36 | Accept and select a `[profiles.NAME]` TOML layer (full layering lands in Phase 4) | Profile selection affects model/security per config |
| 16 | `--oss`, `--local-provider lmstudio\|ollama` | `shared_options.rs` L25-32 | Map to Ollama/LM Studio provider selection (provider work itself is Phase 4) | Ollama runs end-to-end |
| 17 | `-s/--sandbox read-only\|workspace-write\|danger-full-access` | `utils/cli/sandbox_mode_cli_arg.rs` | Map onto `[security]`: read-only → `read_only = true`; workspace-write → roots + writes; danger-full-access → explicit loud opt-in equivalent to bypass (still fail-closed for `os_enforced`) | Mode mapping tests; dangerous modes require explicit flag and print warnings |
| 18 | `--approve-for-me` (auto review, alias `--not-so-yolo`) | `shared_options.rs` L43-50 | Sets approval policy to auto-review on-request; semantics depend on Phase 2 approval extension | Wired in Phase 2; Phase 1 rejects with clear message until then |
| 19 | `--dangerously-bypass-approvals-and-sandbox` (alias `--yolo`) | `shared_options.rs` L52-59 | Explicit bypass: auto-approve all risk levels + allow shell without approvals; loud warning; never default; incompatible with `os_enforced` claims | Flag requires explicit double opt-in; audit event recorded |
| 20 | `--skip-git-repo-check` | `exec/src/cli.rs` L36-38 | No-op (Phoenix never requires a git repo); accepted for compatibility | Flag accepted |
| 21 | `-i/--image FILE` | `shared_options.rs` L11-19 | Deferred: reject with a clear "not yet supported" error unless model/provider vision support is verified | Documented behavior |
| 22 | `exec resume [SESSION_ID] [--last] [--all] [PROMPT]` | `exec/src/cli.rs` L205-294 | Resume by thread id/name, `--last` most recent, `--all` disables cwd filtering, optional follow-up prompt | Resume continues persisted thread with prior messages |
| 23 | `exec fork SESSION_ID [PROMPT]` | `exec/src/cli.rs` L184-203 | New thread cloning prior messages up to fork point | Fork leaves original untouched |
| 24 | `exec review --uncommitted\|--base BRANCH\|--commit SHA --commit-title TITLE [PROMPT]` | `exec/src/cli.rs` L296-329 | Collect diffs via git (new `phoenix-runtime` helper), run review prompt through `AgentRunner`, print structured findings | Works against a real repo fixture; conflicting flags rejected |
| 25 | `completion SHELL` | `cli/src/main.rs` L247-252 | clap-generated completions | Scripts generate for bash/zsh/fish/powershell |
| 26 | `doctor` | `cli/src/doctor.rs` | Validate config, DB open/migrations, provider reachability, workspace jail sanity; JSON option | Healthy and broken-environment tests |
| 27 | `features` | `cli/src/main.rs` L243-245 | List config-gated Phoenix capabilities and statuses | Matches implemented flags |

### 6.2 Phase 1 non-goals (deferred with pointer)

- `apply` — depends on Phase 2 turn-diff capture (git apply of stored patch).
- Session `archive`/`delete`/`unarchive`/`queue` — after resume/fork land; needs thread lifecycle states.
- `--worktree`, `--bypass-hook-trust`, `--thread-source`, `--cyber-access-program`, `--oss` full provider matrix — Phases 2/4/5/9.
- Top-level TUI, `app-server`, `cloud`, `login`/`logout`, `plugin`, `mcp`, `sandbox` command groups — later phases.

### 6.3 Phase 1 acceptance criteria

1. `phoenix exec --json "…"` emits a schema-valid JSONL stream: one `thread.started`, per-turn `turn.started`/terminal event, agent-message item lifecycle, tool-call item events (delivered in slice 1b), `turn.completed.usage` filled from persisted usage records including cached/reasoning tokens.
2. Prompt intake: argument, `-`, and piped stdin; a `<stdin>` block when both prompt and pipe are present.
3. `--output-last-message` byte-exactness test.
4. `exec resume --last` continues the newest thread; `exec fork` clones without mutating the original.
5. Sandbox-mode mapping is fail-closed: `danger-full-access` and bypass flags require explicit opt-ins, print warnings, and never enable `os_enforced` behavior that is unavailable; per-run `security.override` audit events record bypass flags (slice 1b).
6. `cargo test -p phoenix-cli` covers flag parsing and error paths; `cargo check --workspace` clean.
7. `exec review` rejects conflicting modes, collects a real diff against a git fixture, and persists as a normal thread; `doctor --json` emits schema-versioned checks with healthy and broken-environment tests; `completion` emits scripts for bash, zsh, fish, and powershell (slice 1c).

## 7. Phase 2 — runtime core parity

**Goal:** Codex-equivalent runtime-core behavior: deterministic file editing (`apply_patch`), event-sourced turn diffs plus a `git apply`-backed `apply`, an explicit typed tool lifecycle (call id, policy decision, approval state, bounded output, cancellation), the execpolicy `.rules` engine wired to `--ignore-rules`, extended approvals (session grants, auto-review, escalation, permission requests), long-lived unified exec sessions (pipes/PTY, streaming, Windows shell detection), and item-level interruption. Current state: Phoenix has a bounded synchronous tool loop with central schema validation and call-bound one-time approvals; before slice 2a there was no patch tool, no turn-diff tracker, no rules engine, and no long-lived process sessions.

**Slice 2a status (2026-10-19):** implemented — a new zero-dependency `phoenix-apply-patch` crate (parser, fuzzy seek with the four-step match ladder, line-ending-preserving text engine, sequential non-atomic apply producing an `AppliedPatch` delta of committed changes) plus an `apply_patch` built-in tool. The tool takes a JSON-schema `patch` string (256 KiB cap), resolves every patch path through `JailPatchFs`/`PathJail` (reads by capability, writes create parents only after containment, deletes require an in-jail regular file), reports Codex's `Success. Updated the following files:` summary with `A`/`M`/`D` lines, is Mutating risk with a 15 s timeout and 8 KiB output cap, and is discovered only when a workspace root exists and `[security] read_only = false`. Lenient parsing accepts Gpt-style heredoc wrappers (`<<EOF`, `<<'EOF'`, `<<"EOF"`) and a `*** Environment ID:` marker, which the tool rejects because Phoenix has no environments. Exec JSONL maps each patch to Codex's `file_change` item: `item.started` publishes the parsed plan (Codex parity), `move_to` collapses to a plain `update` entry carrying the source path, and a partially applied patch reports only the changes that landed (documented enhancement over Codex, which repeats the full plan) plus an internal `partial` flag. Evidence: `cargo test -p phoenix-apply-patch` 36, `phoenix-tools` 22 (6 new), `phoenix-cli` 30 — 296 workspace tests green. Documented divergences: `apply_patch` is exposed as a normal JSON-schema tool rather than Codex's freeform custom tool; environment selection is unsupported; parsing is whole-input (no streaming increment API).

**Slice 2b status (2026-10-19):** implemented — a `TurnDiffTracker` in `phoenix-runtime` accumulates committed `apply_patch` deltas into a git-renderable unified diff (own Myers-style diff with blob SHA-1 `index` lines, 3-line context, hunks merged across gaps of ≤ 6 lines, `\ No newline at end of file` markers, rename pairs collapsed to origin→destination pair diffs; a coarse 4M-cell fallback keeps very large rewrites linear). Every `apply_patch` execution reports its committed delta out of band — structured payloads are size-capped, so the delta rides a dedicated channel — with display-normalized jail-relative paths, including partial failures; an inexact delta permanently invalidates tracking instead of fabricating content (Codex parity). Each tracked delta publishes a persisted `turn.diff` event (`payload = {"unified_diff": "..."}`, empty string = invalidated) and an `AgentStreamEvent::TurnDiff`; run end republishes only when the text changed (documented divergence: Codex repeats the near-duplicate). Exec human mode prints the diff to stderr when it changed and is non-empty; JSONL emits no turn-diff item (Codex parity). `phoenix apply TASK_ID` resolves the newest run linked to the task through the real claim/link flow and its most recent `turn.diff` event, then runs `git apply --3way` via `phoenix-runtime::apply`; a missing task, missing linked run, or empty/invalidated diff fails loudly with `Git apply failed (applied=..., skipped=..., conflicts=...)` plus git's stdout/stderr on conflicts. Documented divergences: no local-diff mode (Codex's command always targets a cloud task); a turn parked for approval restarts accumulation at the resume point, seeded with the approved call's delta (earlier changes remain in earlier events). Evidence: `phoenix-runtime` 39, `phoenix-tools` 25, `phoenix-agent` 16, `phoenix-cli` 35 — workspace total 340 green; `cargo check --workspace` clean.

**Remaining slices (approved plan, in order):**

- **2c — Typed tool lifecycle:** explicit `ToolInvocation`/`ToolOutcome` carrying call id and cancellation token, policy decision and approval state applied in the orchestrator, bounded output, and cancellation mapped to a structured aborted tool output ("aborted by user").
- **2d — Execpolicy engine:** `.rules` files per configuration layer with `prefix_rule`/`network_rule`/`host_executable`, strictest-decision-wins ordering (`allow < prompt < forbidden`), the hidden `execpolicy check` CLI, and `--ignore-rules` (row 13) skipping user/project layers only while keeping operator defaults.
- **2e — Approval extensions:** session-scoped in-memory grants, auto-review semantics for `--approve-for-me` (`--not-so-yolo`, row 18), sandbox-escalation requests, a `request_permissions`-equivalent tool, and multi-call batch continuation (today fail-closed).
- **2f — Unified exec:** long-lived process sessions over pipes and PTY with streaming output, `exec_command`/`write_stdin` equivalents, 1 MiB head/tail buffers, yield clamping (250 ms–30 s; 10 s Windows floor), pwsh→powershell→cmd detection, and turn-abort semantics that leave background sessions alive.
- **2g — Interruption item parity:** item-level aborted outputs and cancellation UX matching Codex's interruption semantics on top of the existing cancellation tokens.

### 7.1 Phase 2 feature rows

Statuses follow §3. Rows 28–35 are new features of this phase.

| # | Codex feature | Codex source | Phoenix plan | Acceptance | Status |
|---|---|---|---|---|---|
| 28 | `apply_patch` engine + built-in tool | `apply-patch/` (`parser.rs`, `streaming_parser.rs`, engine); tool `core/src/tools/handlers/apply_patch.rs`; events `core/src/tools/events.rs` | `phoenix-apply-patch` crate (I/O-agnostic `PatchFs`) + jailed `apply_patch` tool + exec `file_change` items | Engine tests cover add/update/delete/move, CRLF/CR preservation, `*** End of File`, duplicate targets, partial failure deltas; tool tests cover discovery gating, jail escape, parse/environment/size errors, structured delta; exec shape tests cover started/completed/failed and moves | IMPLEMENTED |
| 29 | Turn-diff tracker + `turn.diff` event | `core/src/turn_diff_tracker.rs`; events `core/src/tools/events.rs` | Delta-driven tracker in `phoenix-runtime`/agent, persisted per turn, rendered git-style | Diff for a multi-hunk turn matches `git diff` semantics (index lines, +/-/context); failed/inexact deltas invalidate instead of lying | IMPLEMENTED |
| 30 | `apply` command | `cli/src/main.rs` → `chatgpt/src/apply_command.rs` (`git apply --3way`) | `phoenix apply` applying a stored task diff with `git apply --3way` | Applies a fixture diff; conflicts fail with git's output; no local-diff mode | IMPLEMENTED |
| 31 | Typed tool router lifecycle | `core/src/tools/router.rs`, `orchestrator.rs`, `approvals.rs` | `ToolInvocation`/`ToolOutcome` through orchestrator with call id, policy decision, approval state, bounded output, cancellation→aborted | Lifecycle tests for allow/deny/ask/abort; cancelled call yields the aborted output; existing tools migrated | NOT_STARTED |
| 32 | Execpolicy rules engine + `--ignore-rules` | `execpolicy/` (`parser.rs`, `policy.rs`, `decision.rs`, `execpolicycheck.rs`) | `.rules` per config layer (Starlark subset), strictest-decision-wins, hidden `execpolicy check`, wire row 13 | Parser/decision tests; `--ignore-rules` skips user/project layers only; check CLI emits JSON decisions | NOT_STARTED |
| 33 | Approval extensions (session grants, auto-review, escalation, `request_permissions`) | `core/src/tools/approvals.rs`, `sandboxing.rs`; `--approve-for-me` in `utils/cli/shared_options.rs` | Session-scoped `ApprovalStore`, auto-review policy, escalation requests, permission-request tool, multi-call continuation | Session grant survives only its session; auto-review decides safely; row 18 stops rejecting | NOT_STARTED |
| 34 | Unified exec sessions | `core/src/unified_exec/` (process manager, async watcher, PTY) | Process store with session ids, pipes+PTY, 1 MiB head/tail buffers, clamped yields, pwsh detection, `write_stdin` control-C | Session tests: streaming, yield clamping, Ctrl-C via `write_stdin`, background survival across turn abort | NOT_STARTED |
| 35 | Interruption item parity | `core/src/` tool-loop interruption paths; `exec` aborted item rendering | Item-level aborted tool outputs and cancellation events on top of existing tokens | Cancel mid-tool emits aborted output and terminal turn event; no orphaned processes | NOT_STARTED |

### 7.2 Phase 2 acceptance criteria

1. `apply_patch` edits are deterministic, jailed, and shape-compatible with Codex's `file_change` exec items for started/completed/failed outcomes (slice 2a).
2. A turn's file mutations (when exact) produce a git-renderable unified diff event; inexact deltas invalidate the turn diff rather than fabricate content.
3. `phoenix apply` reproduces Codex's `git apply --3way` behavior for stored task diffs.
4. Every tool call flows through one typed lifecycle: call id, policy decision, approval state, bounded output, and cancellation as an aborted outcome.
5. `.rules` decisions are strictest-first and `--ignore-rules` excludes only user/project layers; the hidden check CLI reports decisions as JSON.
6. Approval extensions cover session grants, auto-review, escalation, and multi-call continuation without weakening fail-closed defaults.
7. Unified exec supports long-lived sessions with bounded buffering, deterministic yield clamping, and Windows shell detection; turn aborts do not kill background sessions.
8. `cargo check --workspace` stays clean and each slice lands with focused tests and a changelog entry.

## 8. Deferred surfaces and decision points

- **TUI (Phase 6)** — largest surface; depends on runtime + protocol maturity.
- **App-server / editor interop (Phase 5)** — JSON-RPC protocol, daemon, SDK; decide scope when Phase 5 starts.
- **Cloud / ChatGPT auth / marketplace / analytics (Phase 9)** — coupled to OpenAI services; implement local equivalents or record `EXCLUDED` rationale. None of these may become a hidden runtime dependency.
- **Voice, realtime WebRTC, code-mode/V8, image generation, web search** — Phase 9 decisions; each needs a provider story before it is scheduled.

## 9. Provenance log

No Codex source has been copied into Phoenix. All work to date is behavioral reimplementation against the pinned commit. If source is ever copied, record here: file, commit, license/NOTICE handling, modifications.

## 10. Change log

- 2026-10-18: Program started. Baseline commit `e3ca36f`; LF pin `0427cf1`; this document added (Phase 0 complete, Phase 1 inventory).
- 2026-10-18: Phase 1 slice 1a implemented: `phoenix exec` with Codex-compatible prompt intake, JSONL events, `--output-last-message`, ephemeral runs, sandbox/bypass flag mapping, `--strict-config` top-level key rejection, and `phoenix features`. `phoenix-config` gained `load_with_options`; `phoenix-storage`'s `UsageTotals` gained cached/reasoning token aggregates. Tests: `phoenix-config` 12, `phoenix-cli` 13; workspace build and tests re-run.
- 2026-10-18: Fixed a Windows containment bug in `phoenix-security`: absolute surface paths (`C:\...`) never matched the verbatim (`\\?\`) roots produced by `std::fs::canonicalize`, so capability reads/writes of absolute in-root paths were rejected fail-closed. Containment now compares through `relative_under_root`, which tolerates the verbatim prefix and case on Windows, and drives `capability_path` and `display_relative` consistently. Regression test added; `phoenix-security` 40 tests pass.
- 2026-10-19: Phase 1 slice 1b implemented: `exec resume`/`exec fork` against the persisted thread store; live tool-call stream events in `phoenix-agent` mapped to Codex JSONL items (`command_execution` with exit code and aggregated output, `file_change` for `fs_write` completions, `mcp_tool_call` with server `phoenix`); `--output-schema` enforcement (256 KiB cap, object schemas only, prompt annotation, post-turn validation via the shared `phoenix-tools` schema subset, `turn.failed` + exit 1 on mismatch); `security.override` audit events for bypass/danger flags (audit write failure aborts the turn). `phoenix-tools` exposes `validate_json_schema` for reuse. Focused tests re-run: `phoenix-agent` 11, `phoenix-cli` 22, `phoenix-tools` 16, plus `phoenix-config` 12, `phoenix-security` 40, `phoenix-storage` 31; live smoke verified resume reuses the recorded thread id and fork creates a distinct thread. Slice 1c (`exec review`, `completion`, `doctor`) remains.
- 2026-10-19: Phase 1 slice 1c implemented. `exec review` (Codex flag conflicts; custom, uncommitted, base-branch, and commit modes; `--commit-title` as in Codex) runs through the shared exec pipeline with the diff inlined from the new bounded `phoenix-runtime::review` collector. `phoenix completion SHELL` generates clap completions via `clap_complete` (bash, zsh, fish, powershell). `phoenix doctor [--json]` runs five read-mostly checks (config load, workspace jails, SQLite open/migrations, default-model wiring, loopback bind) with a schema-versioned camel-case JSON report and non-zero exit on failure. `phoenix-config` `Default` impls for `[server]`/`[database]`/`[tools]`/`[agent]`/`[observability]`/`[python]` now match their serde defaults (fixing `:0` binds and empty database URLs when sections were omitted). Live smoke: four-shell completions, doctor exit 0/1 in healthy/broken environments, review conflict (exit 2) and empty-mode (exit 1) errors, and a persisted `review: current changes` thread carrying the composed prompt.
- 2026-10-19: Phase 2 slice 2a implemented: new `phoenix-apply-patch` crate (zero-dependency parser/seek/text engine with `PatchFs`, sequential non-atomic apply, `AppliedPatch` delta) and the jailed `apply_patch` built-in tool (JSON-schema `patch` argument, 256 KiB patch/file caps, Mutating risk, discovered only with a writable workspace root). Exec JSONL `file_change` items now cover `apply_patch`: the parsed plan is published at `item.started`, `move_to` collapses to the update's source path, and partial failures report only committed changes with a `partial` flag. Documented divergences: JSON-schema tool instead of Codex's freeform tool, no environment selection, whole-input parsing. Tests: `phoenix-apply-patch` 36, `phoenix-tools` 22, `phoenix-cli` 30; workspace total 296 green; `cargo check --workspace` clean. Phase 2 section rewritten with the approved slice plan (2b–2g) and rows 28–35; review checkpoint before slice 2b.
- 2026-10-19: Phase 2 slice 2b implemented: per-turn workspace diffs and `phoenix apply`. A `TurnDiffTracker` in `phoenix-runtime` renders committed `apply_patch` deltas as a git-style unified diff (blob SHA-1 `index` lines, 3-line context, hunks merged across ≤ 6-line gaps, no-newline markers, rename pairs collapsed to origin→destination pair diffs, coarse 4M-cell fallback for very large rewrites); deltas travel out of band from `phoenix-tools` (structured payloads are size-capped) with jail-relative display paths, partial deltas included, and an inexact delta permanently invalidates the turn diff instead of fabricating content. Each tracked delta persists a `turn.diff` event (`{"unified_diff": ...}`, empty string = invalidated) and streams `AgentStreamEvent::TurnDiff`; run end republishes only when the text changed (divergence: Codex repeats the near-duplicate), human exec prints the diff to stderr when changed and non-empty, and JSONL stays quiet (Codex parity). `phoenix-runtime::apply::apply_git_patch` plus `phoenix apply TASK_ID [-C DIR]` resolve the task's newest linked run through the storage claim/link flow (`list_task_run_ids`, `latest_turn_diff`) and run `git apply --3way`, reporting applied/skipped/conflict counts with git's stdout/stderr on failure; a missing task, missing linked run, or empty/invalidated diff fails loudly. The conflict fixture now authors its patch in a separate repository and applies it to an untouched checkout, removing a Windows stat-cache flake in `--3way`'s index check. Tests: `phoenix-runtime` 39 (+29), `phoenix-apply-patch` 37 (+1), `phoenix-tools` 25 (+3), `phoenix-agent` 16 (+5), `phoenix-cli` 35 (+5), `phoenix-storage` 32 (+1); workspace total 340 green; `cargo check --workspace` clean. Review checkpoint before slice 2c.
