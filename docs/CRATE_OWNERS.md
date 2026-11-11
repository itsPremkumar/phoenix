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

### Compat shims with no consumer

A re-export shim with no consumer is a name, not a crate. Each one below is a
single `pub use …::*;` line, so deleting it removes a name and nothing else.

| Shim | Canonical owner |
| --- | --- |
| `phoenix-agent-graph-store` | `phoenix-graph-engine` |
| `phoenix-ansi-escape` | `phoenix-tui` |
| `phoenix-async-utils` | `phoenix-utils` |
| `phoenix-attachment-store` | `phoenix-storage-surrealdb` |
| `phoenix-build-info` | `phoenix-runtime` |
| `phoenix-bwrap` | `phoenix-security` (the crate builds no `bwrap` at all) |
| `phoenix-codegraph` | `phoenix-graph-engine` |
| `phoenix-install-context` | `phoenix-runtime` |
| `phoenix-keyring-store` | `phoenix-security` |
| `phoenix-mcp-guidance` | `phoenix-mcp` |
| `phoenix-mcp-servers` | `phoenix-mcp` |
| `phoenix-model-catalog` | `phoenix-models` |
| `phoenix-palette` | `phoenix-tui` |
| `phoenix-process-hardening` | `phoenix-security` |
| `phoenix-rag` | `phoenix-graph-engine` |
| `phoenix-roaming` | `phoenix-runtime` |
| `phoenix-skill-evolution` | `phoenix-evolution` |
| `phoenix-swarms` | `phoenix-swarm` |
| `phoenix-terminal-detection` | `phoenix-tui` |
| `phoenix-terminal-tool-display` | `phoenix-tui` |
| `phoenix-terminal-workspace` | `phoenix-tui` |
| `phoenix-tui-permissions` | `phoenix-tui` |
| `phoenix-tui-render` | `phoenix-tui` |
| `phoenix-tui-session-picker` | `phoenix-tui` |
| `phoenix-tui-style` | `phoenix-tui` |
| `phoenix-tui-usage-overlay` | `phoenix-tui` |
| `phoenix-tui-visual-debug` | `phoenix-tui` |
| `phoenix-update-core` | `phoenix-runtime` |

**Three of them hold tests that belong to the canonical crate.** Today
`phoenix-model-catalog` carries 1,163 lines of tests and `phoenix-tui-render`
carries 898 lines of examples and tests — and the canonical crates have no
`tests/` directory at all. The tests move to the canonical crate *first*; the
shim goes second.

| Shim | What it holds | Where it goes |
| --- | --- | --- |
| `phoenix-model-catalog` | 1,163 lines of catalogue tests + the fixture | `phoenix-models/tests/` |
| `phoenix-tui-render` | 668 lines of examples + a 230-line fuzz audit | `phoenix-tui/examples/`, `phoenix-tui/tests/` |
| `phoenix-tui-style` | a 223-line light benchmark | `phoenix-tui/examples/` |
| `phoenix-mcp-servers` | six licence files for JS assets that live in `phoenix-mcp` | `phoenix-mcp` (or nowhere) |

### Plugin and platform crates nothing loads

| Crate | Why it is dead |
| --- | --- |
| `phoenix-agent-runtime` | re-declares the whole agent wire vocabulary; 19 of 19 canonical types |
| `phoenix-agent-engine` | a second agent loop, over a different message universe |
| `phoenix-rig-agent` | an adapter for a third-party framework nothing uses |
| `phoenix-agent-telemetry` | product telemetry with no sink wired up |
| `phoenix-agent-sdk` | uniffi bindings for a mobile SDK that is not built |
| `phoenix-context-management` | conversation compaction, used only by the SDK above |
| `phoenix-json-repair` | JSON repair, duplicated inside `phoenix-agent-ai` |
| `phoenix-http-client` | a capable HTTP stack nothing uses; three crates roll their own |
| `phoenix-session-query` | session search, unused |
| `phoenix-session-insight` | session insight, unused |
| `phoenix-session-projection` | session projection, unused |
| `phoenix-message-history` | message history, unused |
| `phoenix-agent-terminal-ui` | a second terminal UI, 4.9 MB — resolved in phase 3, not here |
| `phoenix-memory/advanced-source/` | 222 source files that are in neither `Cargo.toml` nor `lib.rs` |

## What the phases do to this map

Each phase removes rows from it and lowers a baseline. The map is empty when
every concern has one owner and every crate has a consumer.
