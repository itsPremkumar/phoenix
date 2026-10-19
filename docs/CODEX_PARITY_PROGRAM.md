# Codex → Phoenix parity program

**Started:** 2026-10-18
**Status:** Phase 0 complete. Phases 1–2 (headless CLI + runtime core) are the near-term scope; Phases 3–9 are planned and gated on review checkpoints.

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
| 2 | Runtime core parity | Unified exec, typed tool router lifecycle, execpolicy rules engine, approval extensions, turn diffs, apply-patch engine, interruption | L | Planned |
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

## 7. Phase 2 — runtime core parity (summary backlog)

- **Unified exec**: `core/src/unified_exec` — long-lived PTY/interactive session model with output streaming; PowerShell-aware startup and version detection on Windows.
- **Typed tool router lifecycle**: `core/src/tools/router.rs` — explicit `ToolInvocation`/`ToolOutcome` with call id, policy decision, approval state, bounded output, cancellation (extends the current central validator and call-bound approvals).
- **Execpolicy rules engine**: `execpolicy/` — `.rules` files, prefix/pattern matching, decision map, CLI (`execpolicy` is hidden in Codex; Phoenix version optional), `--ignore-rules` wiring from Phase 1 row 13.
- **Approval extensions**: sandbox-escalation requests, remembered approvals with bounds/expiry/revocation, `request_permissions` tool equivalent, task/multi-call continuation (currently fail-closed), auto-review semantics for `--approve-for-me`.
- **Turn diffs + `apply`**: capture workspace diffs per turn (git-aware, cwd-relative) to power `phoenix apply` and `exec review` attachments.
- **Apply-patch engine**: `apply-patch/` — `*** Begin Patch` grammar, line-ending preservation, streaming events; powers file edits with deterministic diffs.
- **Interruption semantics**: cooperative cancel with immediate tool-loop interruption (Phoenix already has cancellation tokens; add item-level UX/event parity).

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
