# Crate owners

One concern, one owner. This is the map of which crate owns what, which crates
shadow it, and what has to happen for the shadow to go.

The map is enforced, not merely written down: `crates/kernel/phoenix-arch-tests`
runs two ratchets over it.

* **G7** (`baselines/g7-concern-owners.json`) — a concern may not gain a second
  owner, and the crate that owns it may not stop owning it. The unit is the
  *file*, so a concern duplicated inside one crate counts too: two CDP clients in
  `phoenix-browser`, two HTML→text converters in `phoenix-web`.
* **G8** (`baselines/g8-unreachable-crates.json`) — a workspace member that
  nothing depends on may not be added.

The gates are ratchets: reality that shrank is always allowed, and the baseline
is lowered on purpose with `cargo run -p phoenix-arch-tests --bin phoenix-arch-gates
-- --update-baselines`.

The plan this map serves is `docs/CONSOLIDATION_PLAN.md`.

## The concerns

| Concern | Owner | Shadows today | Phase |
| --- | --- | --- | --- |
| provider wire formats | `phoenix-provider-types` | `phoenix-agent-ai` (4 files), `phoenix-agent-sdk` | 2 |
| agent wire vocabulary | `phoenix-agent-types` | `phoenix-agent-runtime` (2 files), `phoenix-acp`, `phoenix-provider-types` | 5 |
| embedding trait | `phoenix-models` | `phoenix-memory` | 6 |
| deterministic embedder | `phoenix-storage-surrealdb` | `phoenix-memory`, `phoenix-graph-engine` | 6 |
| rank fusion | `phoenix-memory` | `phoenix-storage-surrealdb`, `phoenix-graph-engine` (2 files) | 6 |
| terminal theme | `phoenix-tui` | `phoenix-agent-terminal-ui` | 3 |
| browser control | `phoenix-browser` | *itself*: `src/lib.rs` and `src/browser.rs` | 4 |
| html to text | `phoenix-web` | *itself*: `src/extract.rs` and `src/web_extract.rs` | 4 |
| web search | `phoenix-web` | *itself*: `src/search/mod.rs` and `src/web_search.rs` | 4 |
| conversation compaction | `phoenix-agent` | — | 5 |

## The dead crates

**Nothing loads these.** They have no Cargo consumer, and they are absent from
the live plugin inventory the service reports (122 plugins). A crate the plugin
host loads by identity would appear there; none of these does.

The compat shims are **gone**: all 49 were deleted, and every consumer now names
the crate that owns the code. `crates/compat/` is empty. The flip was mechanical
— the dependency, the import paths, the feature flags — and every shim's
canonical module was verified public before the flip.

The crates below are **not** deleted. A per-crate audit of their public symbols
against the whole tree showed that most of them hold features no other crate has:
they are unwired work, not copies, and sweeping them away would lose it. They
are declared in `crates/kernel/phoenix-arch-tests/unwired-crates.toml`, with a
reason and an explanation, and the G8 gate checks that the list covers them all
— so a new unwired crate fails the gate until someone says why it is acceptable.

| Crate | Why it is unwired |
| --- | --- |
| `phoenix-lsp` | Language-server support. The plugin id appears only in a design document. |
| `phoenix-jobs` | The job board surface. The plugin id appears only in a design document. |
| `phoenix-guard` | A policy guard that can refuse a call. |
| `phoenix-questions` | Asking the operator a question mid-turn. |
| `phoenix-todo` | The todo list tool. |
| `phoenix-session-query` | Session search over the message store. |
| `phoenix-session-insight` | Session insight and metering. |
| `phoenix-session-projection` | The projection registry that turns events into views. |
| `phoenix-message-history` | The durable message history. |
| `phoenix-credentials` | The credential surface; the secret store lives in `phoenix-security`. |
| `phoenix-settings` | The schema-driven settings surface. |
| `phoenix-session-policy` | The session policy surface. |
| `phoenix-diagnostics` | The process gauges and snapshots. |
| `phoenix-notify` | Operator notifications. |
| `phoenix-localization` | The translation catalogue. |
| `phoenix-deliverables` | Presenting the produced files to the operator. |
| `phoenix-subagent-control` | Controlling the subagent fleet. |
| `phoenix-gateway` | The protocol gateway. |
| `phoenix-extensions` | The extension point registry. |
| `phoenix-acp-macros` | The procedural macros the ACP protocol crate is built from. |
| `phoenix-experimental-api-macros` | The procedural macros for the experimental API. |
| `phoenix-collaboration-mode-templates` | The collaboration mode templates. |
| `phoenix-core-plugin-common` | The shared plugin helpers. |
| `phoenix-message-types` | The message wrapper types. |
| `phoenix-events` | The event vocabulary. |
| `phoenix-download-manager` | The download manager behind the updater. |
| `phoenix-sanitization` | Text sanitisation. |
| `phoenix-otel-trace-websocket` | The OpenTelemetry trace exporter. |
| `phoenix-tcp-tunnel` | The TCP tunnel. |
| `phoenix-spill` | Spilling a large context to disk. |
| `phoenix-file-watcher` | Watching the workspace for changes. |
| `phoenix-direct-tool-timing` | Timing the direct tool calls. |
| `phoenix-lane` | The lane scheduler. |
| `phoenix-workflow` | The workflow engine. |
| `phoenix-workflow-js` | The JavaScript workflow runtime. |
| `phoenix-json-repair` | JSON repair and schema coercion; the agent has its own copy under different names. |
| `phoenix-command-analysis` | Its shell scanner is byte-identical to the copy in the unbuilt experimental crate. |
| `phoenix-context-management` | Conversation compaction; `phoenix-agent` owns it over its own message type. |
| `phoenix-agent-runtime` | It re-declares the whole agent wire vocabulary that `phoenix-agent-types` already owns. |
| `phoenix-agent-engine` | A second agent loop, over a different message universe. |
| `phoenix-agent-telemetry` | Product telemetry with no sink wired up. |
| `phoenix-agent-sdk` | The uniffi bindings for a mobile SDK that is not built. |
| `phoenix-rig-agent` | An adapter for a third-party agent framework. |
| `phoenix-http-client` | A capable HTTP stack; three crates roll their own instead. |
| `phoenix-agent-terminal-ui` | A second complete terminal UI, 4.9 MB — phase 3 resolves it against `phoenix-tui`. |

## What the phases do to this map

Each phase removes rows from it and lowers a baseline. The map is empty when
every concern has one owner and every crate has a consumer.
