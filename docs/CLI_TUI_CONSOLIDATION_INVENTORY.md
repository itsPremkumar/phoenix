# CLI TUI consolidation inventory

**Status:** inventory and adapter decisions for the `phoenix tui` consolidation on
`codex/cli-tui-consolidation`. Evidence is from the current checkout; the
migration is staged and this document records what is verified, what is
deferred, and what is missing.

Related: `docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` (§ CLI and terminal UI
consolidation plan), `AGENTS.md` (CLI and terminal UI boundary).

## 1. The three terminal UI codebases

| | `phoenix tui` (CLI TUI) | `phoenix-agent-terminal-ui` | `phoenix-tui` |
|---|---|---|---|
| Home | `crates/hosts/phoenix-cli/src/commands/tui.rs` (~975 lines) | `crates/plugins/desktop/phoenix-agent-terminal-ui/` (~46,800 lines) | `crates/plugins/desktop/phoenix-tui/` |
| Role | the interactive transcript UI over the in-process agent runtime | a client for a daemon session protocol (Rust port of a TS reference TUI) | shared presentation primitives (palette, permissions UI, session picker, usage overlay, ANSI, terminal detection) |
| Runtime it connects to | `AgentRunner` + SurrealDB `Store`, in process | a daemon speaking `prime-agent.daemon` over a Unix socket / Windows named pipe | none (library) |
| Terminal stack | ratatui 0.29 / crossterm 0.28 (0.30 / 0.29 after this migration) | ratatui 0.30 / crossterm 0.29 | ratatui 0.30.2 / crossterm 0.29 |
| Dependents in-workspace | `phoenix-cli` dispatch, `server::tui` compat shim | none | `phoenix-tui-*` compat shims (`crates/compat/desktop/`) |

## 2. Feature inventory: `phoenix tui` (the contract to preserve)

Command contract: `phoenix tui` takes **no arguments** (`cli.rs` `Command::Tui`,
help text “Run the lightweight terminal interface.”). Dotenv is loaded by
`main.rs` before dispatch (`phoenix_config::load_dotenv()`); the command then
loads configuration with `Config::load().unwrap_or_default()` — config errors
fall back to the default configuration on this path. Errors exit with status 1
after printing `error: {error}`.

| Feature | Current implementation (file:line in `commands/tui.rs` unless noted) | Verified by |
|---|---|---|
| Transcript rows | `Row` (notice/user/assistant/tool/plan/error), rendered through a six-role `Theme` | `renders_transcript_and_composer`, `a_pending_approval_is_reported_in_the_status_line` |
| Composer + scrolling | `App.composer`, PageUp/PageDown ±10, Home/End, Alt+Enter newline | rendering tests |
| Streaming assistant output | `AgentStreamEvent::TextDelta` accumulates into a streaming row; flushed on tool start/error/idle | event-loop tests (added in this migration) |
| Tool events | `ToolCallStarted` → “running…” row; `ToolCallCompleted` patches the first output line; `update_plan` output renders in full as a plan row | event-loop tests (added) |
| Turn lifecycle | end detected by polling `store.list_runs_for_thread` for `completed/failed/cancelled`; status reflects the terminal state | event-loop tests (added) |
| Cancellation | Ctrl+C cancels the active turn through a `tokio_util` `CancellationToken`; quits when idle | adapter test + loop test (added) |
| Approvals | pending approvals polled from `store.list_pending_approvals`; `y`/`n`/Esc decide through `store.decide_tool_approval(id, allow, "tui", None, None)`; status bar shows the pending tool; detail is the first 120 chars of `args_json` | end-to-end adapter test against a real store (added) |
| Model selection | `/model [name]` validates against `config.models` ids + aliases; applies via `agent.specialize(None, Some(model), None)` before the next turn | kept tests + adapter test (added) |
| Insights | `/insights [run]` renders `crate::insights::build/render` over `store.list_usage_records(run, 200)`; failures surface `error.public_message()` | kept tests + adapter test (added) |
| Diffs | `TurnDiff` recorded per turn; diff pane (`Ctrl+D`, `/diff`) colors `+`/`-`/`@@` lines; history keeps every turn with `--- turn N ---` headers | kept tests |
| Themes | `orchestrator.tui.theme`: `default`, `mono`, `night`; unknown names keep the current theme | kept tests |
| Keymap | `orchestrator.tui.keymap` (`newline`, `send`, `page_up`, `page_down`, `toggle_diff`, `quit`) — **parsed but never consulted by the event loop before this migration** (dead config); see §6 | kept + new tests |
| Terminal lifecycle | `ratatui::init()`; restore on normal exit, error return, and panic (`RestoreTerminalOnDrop`, commit `f5e6f1c`); suspend/resume handled by the agent TUI on Unix only — the CLI TUI gains it in this migration (§6) | guard test + suspend helpers (added) |
| Sessions | one fresh `ThreadId` per launch; no picker/resume (never existed in this UI) | — |

Known pre-existing defect (not introduced by this migration): the event loop
body duplicated its event-drain, turn-end, and approval-pickup blocks
(562–752). The duplicates were collapsed behavior-preserving in this migration
(§6).

## 3. Feature inventory: `phoenix-agent-terminal-ui`

- **Transport:** the only transports are `daemon_client` (supervisor JSONL
  after a `daemon_hello` handshake) and `direct_transport` (a per-session
  worker link authenticated by a `peer_auth` ticket). There is no JSON-RPC and
  no in-process transport. `phoenix app-server`'s JSON-RPC daemon is **not**
  this protocol.
- **Session commands required by the interactive path** (subset of ~60):
  `attach`, `create`, `prompt`, `abort`, `set_model`, `set_thinking_level`,
  `get_state`, `get_messages`, `list`, `list_saved_sessions`, `get_model_catalog`,
  `set_session_name`, `export_html/jsonl`, tree/roster/heartbeats/factory/kernel-bash
  families, plus `get_direct_worker_transport` for the direct link.
- **Events:** `session_event` frames decoded into message/tool/turn updates
  (`message_start/update/end`, `tool_execution_start/update/end`,
  `turn_end`, auto-retry, compaction), plus `session_list_item`,
  `daemon_closing`, `roster_update`, `heartbeats_changed`,
  `model_catalog_changed`, `session_binding`, `side_question_event`.
- **Approvals:** none. There is no tool-approval prompt anywhere in the crate
  (the standalone approval UI lives in `phoenix-tui::permissions` and is unused
  here).
- **Terminal lifecycle:** `exit_restore.rs` (single restore funnel incl. Windows
  console restore), `exit_guard.rs` (double Ctrl+C force quit), `suspend.rs`
  (Unix-only Ctrl+Z cycle), `altscreen.rs` (process-global alternate screen).
- **Tests:** 52 integration files; 48 are `#![cfg(unix)]` headless runs driven
  by the `HeadlessPlan` seam against a mock supervisor socket.

**Missing runtime capability (blocking a command switch):** Phoenix has no
process that speaks `prime-agent.daemon`. Building one means implementing the
daemon supervisor + per-session workers, the full command surface the migrated
feature set needs, durable session persistence in SurrealDB, and approval
events the agent TUI does not even render today. That is a product subsystem,
not an adapter; it is reported as remaining work, not faked.

## 4. Theme comparison (three systems)

1. **CLI TUI `Theme`** (six roles: notice/user/tool/error/dim/accent; three
   built-ins `default`, `mono`, `night`; config key `orchestrator.tui.theme`).
2. **Agent TUI `Theme`** (47 fg + 9 bg slots, JSON themes `prime`, `dark`,
   `light`, color-mode detection) — self-contained, depends only on
   `phoenix-agent-types`.
3. **`phoenix-tui`** — the `Role` palette (`style::palette`, process-global
   with `set_palette`), role accessor functions in `style::theme`, and
   **`UiTheme` in `palette::themes`** (17 named presets; a `Copy` struct of
   explicit ratatui `Color` slots). There is no `phoenix_tui::style::Theme`
   type; `phoenix-tui` hands raw `ratatui::style::Style`/`Color` around, so the
   CLI and desktop crates are mechanically compatible once the terminal-stack
   versions align.

**Decision:** the CLI's three themes and their exact colors are product
behavior reached through `orchestrator.tui.theme`; they are preserved verbatim.
No palette values change in this migration. The transcript module keeps its own
six-role theme (an explicit product theme, mapped conceptually onto
`phoenix-tui` roles: notice→system/dim, user→user, tool→tool, error→error,
dim→dim, accent→accent); adopting `UiTheme` presets as *additional* themes via
config is a separately scoped, appearance-changing decision.

## 5. The adapter boundary

New contract crate `phoenix-tui-session` (`crates/contracts/`), versioned at
`SESSION_CONTRACT_VERSION = "1"`. It defines, without any host, model, or
storage dependency:

- `TuiStreamEvent` — the presentation vocabulary the transcript consumes
  (`Started`, `TextDelta`, `ToolCallStarted`, `ToolCallCompleted`, `TurnDiff`,
  `Completed`, `Error { cancelled }`). The runtime's `AgentStreamEvent`
  `ContextFragments` variant has no presentation meaning and is documented as
  dropped at the seam.
- `TuiApprovalRequest`, `TuiApprovalDecision` — pending-approval rows and the
  recorded decision (actor string, note, scope).
- `TuiRunSnapshot` — latest run state for a thread (terminal states
  `Completed/Failed/Cancelled`, plus other states passed through).
- `TuiSession` (object-safe, `async-trait`) — `known_models`, `default_model`,
  `set_model`, `submit(thread, prompt) -> event stream`, `cancel`,
  `pending_approvals`, `decide_approval`, `run_snapshot`, `usage_report` (the
  operator-facing report lines; insight assembly stays host-side).

The CLI's `TuiRuntimeAdapter` implements `TuiSession` over the real runtime:
`open_store` → usage sink → `build_router` → `build_tooling` → guardian
reviewer → `AgentRunner` (+ `with_approval_reviewer`). Approval decisions go
through the same `decide_tool_approval` policy/audit path as every other
execution surface; the adapter adds no approval logic of its own.

Ownership after the migration:

- **Host (`phoenix-cli`)**: command parsing, dotenv/config (`unwrap_or_default`
  preserved for this command), runtime composition, terminal init/restore, the
  event loop that binds input to the session contract.
- **UI (`phoenix-tui::transcript`)**: `App`, `Row`, `Theme`, `Keymap`,
  `PendingApproval`, rendering, and the testable restore guard. No host
  dependencies.
- **Contract (`phoenix-tui-session`)**: the seam types above. Implemented by
  the host, consumed by the UI's driver.

`phoenix-agent-terminal-ui` is unchanged; adopting the contract is meaningful
only once a Phoenix daemon exists (§3).

## 6. Behavior notes for reviewers

- **Keymap wiring.** Before this migration `orchestrator.tui.keymap` was
  parsed into `App.keymap` and never read by the event loop; the loop's keys
  were hard-coded. The loop now resolves actions through the keymap. The
  defaults are exactly the previous hard-coded bindings (`alt+enter`, `enter`,
  `pageup`, `pagedown`, `ctrl+d`, `ctrl+c`), so behavior is unchanged unless an
  operator configures a binding. Unparseable bindings fall back to the default;
  unknown action names are ignored as before.
- **Unix suspend/resume.** Ctrl+Z now suspends the TUI on Unix (restore
  terminal → `SIGTSTP` → re-init on `SIGCONT`), matching the agent TUI's
  lifecycle gate. Windows behavior is unchanged (Ctrl+Z still types `z` into
  the composer; the agent TUI gates suspend on Unix for the same reason).
- **Duplicated loop blocks.** The event drain, turn-end detection, and approval
  pickup each ran twice per iteration (pre-existing). The consolidated loop
  keeps the *effective* union: events are drained once (with the plan and
  diff-recording behavior of the first block), turn-end detection runs once,
  and approval pickup keeps the first block's any-thread acceptance plus the
  second block's clear-when-no-longer-pending rule.
- **Approval decision failures surface.** The pre-consolidation loop swallowed
  a failed `decide_tool_approval` call (`let _ = …`), cleared the prompt, and
  still printed “approved …”. The consolidated loop records the decision
  through the same store policy path and, when the decision cannot be
  persisted, shows `approval: <reason>` and keeps the prompt up so the next
  poll reflects the true persisted state. This is a deliberate safety
  refinement: an operator must not see “approved” for a decision the store did
  not record.
- **Config fallback.** `Config::load().unwrap_or_default()` is preserved for
  `phoenix tui` (invalid configuration silently uses defaults on this path, as
  before). Changing that is a separately reviewed behavior change.
- **Runtime dispatch.** Since the CLI moved every command into one async
  command worker (`handle.block_on(cli_main())`), any command that built its
  own nested runtime panicked at dispatch ("Cannot start a runtime from within
  a runtime") — `phoenix tui` and `phoenix app-server` were both affected and
  could not start at all. The interface and the app server now run on the
  CLI's ambient runtime: the interface loop and its turn tasks share the
  worker threads (with the same generous stacks), and the app-server serving
  loop is awaited directly. The app server's tracing output goes to stderr so
  its stdout stays a clean JSON-RPC channel for the scripted client.
- **Test runtime flavor.** The turn pipeline requires a multi-thread tokio
  runtime: under a default (current-thread) `#[tokio::test]` the run never
  reaches a running state and the stream deadlocks — the agent crate's own
  streaming and cancellation tests hang the same way, which is a pre-existing
  issue upstream of this work. The TUI session tests declare
  `#[tokio::test(flavor = "multi_thread")]` explicitly; production
  (`phoenix tui`, `phoenix exec`) already ran multi-threaded.
- **Terminal stack alignment.** `phoenix-cli` moves to ratatui 0.30 /
  crossterm 0.29 to match `phoenix-tui` and `phoenix-agent-terminal-ui`; no
  desktop crate is downgraded.

## 7. What is done here vs remaining

Landed on `main` (commits `e1e3ede`, `b2f03cd`, `df919e0`, integrated through
`0e50b96` and `63885f3`; each with focused tests, the command contract intact):

1. Inventory + decisions (this document).
2. `phoenix-tui-session` contract crate, registered in the workspace and the
   architecture boundary matrix.
3. CLI terminal stack aligned to ratatui 0.30 / crossterm 0.29.
4. Transcript presentation moved to `phoenix_tui::transcript`; public paths
   preserved (`phoenix_cli::commands::tui::*`, `server::tui` shim).
5. `TuiRuntimeAdapter` implements the contract over the real runtime; event
   loop consumes the contract; keymap wired; Unix suspend/resume added;
   duplicated blocks collapsed; approval/model/usage/streaming/cancellation
   covered by adapter and loop tests.

Verified on `main` (this update): targeted `cargo check` and clippy for the
touched crates, the architecture guard crate (all gates pass with the declared
boundaries), the transcript test module (13 tests), the contract test module
(5 tests), the CLI driver tests over the session contract, and the adapter's
end-to-end tests (scripted-provider streaming turn to a terminal persisted
run, cancellation to a `cancelled` run, the approval create→list→decide flow
against a real SurrealDB store, model validation against the configuration,
and the usage report). Manual smoke on this machine: `phoenix --help` lists
the no-argument `tui` command, `phoenix tui` starts and runs its loop (a real
TTY is not available in this environment, so an interactive keystroke session
was not driven), and `phoenix app-server --client` completes the scripted
JSON-RPC round-trip (initialize → newConversation → thread/read → shutdown).
The smoke surfaced and fixed two pre-existing dispatch bugs that predate this
work: `phoenix tui` and `phoenix app-server` could not start at all under the
async command worker (nested runtime), and the app server's tracing output
polluted its JSON-RPC stdout. A pre-existing `workspace/backup.rs` test
compile error (missing `DatabaseEngine` import) blocked the `phoenix-cli`
test target and was fixed to unblock it.

Remaining (explicitly out of scope here, requires its own effort):

- A Phoenix daemon implementing the `prime-agent.daemon` command/event surface
  the agent TUI requires (attach/create/prompt/model/session persistence…),
  plus approval events in that protocol and in the agent TUI, before
  `phoenix tui` can route through that UI without losing behavior.
- The agent crate's turn-executing tests need the multi-thread test flavor (or
  a turn path that tolerates current-thread runtimes); they currently deadlock
  under a default `#[tokio::test]`, pre-existing and upstream of the TUI work.
- `phoenix-durable-core` fails `cargo clippy` ("this loop never actually
  loops"), which blocks clippy for dependents; pre-existing on `main`.
- Adopting `phoenix-tui` `UiTheme` presets as additional CLI themes.
- Retiring the `phoenix-tui-*` compatibility shims and the `server::tui`
  re-export after a caller inventory (separately scoped; none exist in-tree
  today besides the shim itself).
