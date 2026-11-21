# Phoenix Build-Time Split Plan — Reducing Individual Crate Compile Times

Measured on this machine (6 GB RAM, msvc+lld, `-j 1`): the full build takes
2–4 hours. The root cause is **monolithic crates** that serialize behind one
build lock — a one-line change to `phoenix-storage-surrealdb` recompiles
everything downstream. This plan splits the heavy crates so each compiles
independently and a code change only rebuilds what changed.

---

## Measured crate sizes (source lines)

| Rank | Crate | Lines | Path-deps | Why it's slow |
|---|---|---|---|---|
| 1 | **phoenix-agent-terminal-ui** | 111,752 | 0 | The single biggest crate in the workspace |
| 2 | **phoenix-api** | ~85,000 (was 118k, parity extracted) | many | All HTTP routes in one unit |
| 3 | **phoenix-memory** | 38,189 | 0 | Memory substrate + HNSW + consolidation |
| 4 | **phoenix-agent-ai** | 37,403 | 0 | LLM chat engine, prompt chain |
| 5 | **phoenix-superagent** | 36,341 | 0 | Superagent orchestration |
| 6 | **phoenix-models** | 29,774 | 0 | Provider catalog + routing |
| 7 | **phoenix-cli** | 28,725 | many | CLI + serve + TUI adapter |
| 8 | **phoenix-agent** | 27,261 | 0 | Core agent runtime |
| 9 | **phoenix-tui** | 20,253 | 0 | Terminal UI |
| 10 | **phoenix-swarm** | 19,243 | 0 | Swarm orchestration |
| 11 | **phoenix-api-parity** | 33,183 | 1 (phoenix-api) | Alpha compatibility (new split) |
| 12 | **phoenix-tools** | 16,214 | 0 | All tool implementations |
| 13 | **phoenix-subagents** | 15,203 | 0 | Subagent management |
| 14 | **phoenix-orchestrator** | 14,579 | 0 | Goal orchestration |
| 15 | **phoenix-workflow** | 14,332 | 0 | Workflow engine |
| 16 | **phoenix-graph-engine** | 13,679 | 0 | Graph operations |
| 17 | **phoenix-harness** | 13,624 | 0 | Test harness |
| 18 | **phoenix-config** | 8,220 | 0 | Config parsing — EVERYTHING depends on it |
| 19 | **phoenix-storage-surrealdb** | ~45,000 | 0 | ALL durable state — EVERYTHING depends on it |

**The two worst offenders**: `phoenix-storage-surrealdb` (every crate
depends on it, so any change = full rebuild) and `phoenix-agent-terminal-ui`
(111k lines, zero dependencies — should be split but nothing depends on it
so it compiles last).

---

## Split plan — three tiers by impact

### Tier A: Split the two "everything depends on it" crates

These are the highest-value splits because a one-line change cascades
through the entire workspace.

#### S1: Split `phoenix-storage-surrealdb` (~45k lines, 0 path-deps)

Every phoenix crate depends on this. A schema change or a repository fix
recompiles ALL ~80 downstream crates. Split into:

| Sub-crate | Contents | Lines (approx) |
|---|---|---|
| `phoenix-storage-types` | Records, rows, value types, contracts (trait definitions) | ~12k |
| `phoenix-storage-surreal-core` | SurrealDB engine, connection, schema | ~15k |
| `phoenix-storage-repos-core` | Bot, goal, thread, message repositories | ~10k |
| `phoenix-storage-repos-ext` | Company, kanban, workspace, scheduled, artifact repos | ~8k |

**Dependency chain**: types → core → repos-core → repos-ext
**Payoff**: a change to one repository only recompiles that sub-crate + its
dependents, not all 80. Typical rebuild drops from ~2h to ~15 min.

#### S2: Split `phoenix-config` (8,220 lines, 0 path-deps)

Every crate imports `phoenix-config` for the `Config` type. Split into:

| Sub-crate | Contents |
|---|---|
| `phoenix-config-types` | The `Config` struct, `SecurityConfig`, `ServerConfig`, etc. |
| `phoenix-config-derive` | TOML parsing, validation, discovery |

**Payoff**: the types crate compiles in seconds (pure struct definitions),
so downstream crates don't recompile when parsing logic changes.

### Tier B: Split the "big independent" crates

These don't cascade to other crates (nothing downstream depends on them),
but they're slow to compile themselves.

#### S3: Split `phoenix-agent-terminal-ui` (111,752 lines — THE monster)

| Sub-crate | Contents |
|---|---|
| `phoenix-tui-core` | Terminal setup, event loop, rendering primitives |
| `phoenix-tui-chrome` | UI chrome, panels, popups |
| `phoenix-tui-chat` | Chat view, message bubbles, composer |
| `phoenix-tui-settings` | Settings screens, key bindings |
| `phoenix-agent-terminal-ui` | Thin assembler (re-exports all) |

**Payoff**: each sub-crate compiles in ~5–10 min instead of 60+ min for the
whole thing. A UI-only change rebuilds in minutes.

#### S4: Split `phoenix-memory` (38,189 lines)

| Sub-crate | Contents |
|---|---|
| `phoenix-memory-types` | Memory records, recall types, embeddings |
| `phoenix-memory-store` | SurrealDB substrate, HNSW, BM25 |
| `phoenix-memory-consolidation` | Consolidation, decay, reinforcement |
| `phoenix-memory` | Thin facade |

#### S5: Split `phoenix-agent-ai` (37,403 lines)

| Sub-crate | Contents |
|---|---|
| `phoenix-ai-types` | Message types, tool specs, streaming types |
| `phoenix-ai-providers` | Provider adapters (OpenAI, Anthropic, local) |
| `phoenix-ai-engine` | The actual LLM turn engine |
| `phoenix-agent-ai` | Thin facade |

#### S6: Split `phoenix-superagent` (36,341 lines)

| Sub-crate | Contents |
|---|---|
| `phoenix-superagent-core` | Goal decomposition, task DAG |
| `phoenix-superagent-sources` | GitHub, web, webhook sources |
| `phoenix-superagent` | Thin facade |

### Tier C: Feature gates (no split needed)

| Crate | Feature | Benefit |
|---|---|---|
| phoenix-api | `family-parity`, `family-company`, etc. | Skip route families you don't use |
| phoenix-agent-terminal-ui | `chat`, `settings`, `browser` | Skip UI sections |
| phoenix-tools | per-tool features | Skip tool implementations |

These don't reduce compile time for the full build but let CI / targeted
builds skip irrelevant code.

---

## Implementation order

| Step | What | Expected build-time improvement |
|---|---|---|
| **Step 1** | S1: Split `phoenix-storage-surrealdb` into 4 sub-crates | Full rebuild drops from ~2h to ~20min |
| **Step 2** | S2: Split `phoenix-config` into 2 sub-crates | Downstream recompiles drop to seconds |
| **Step 3** | S3: Split `phoenix-agent-terminal-ui` into 5 sub-crates | UI-only rebuild: minutes |
| **Step 4** | S4–S6: Split the other big independent crates | Each drops to 5–15 min |
| **Step 5** | Tier C: Feature gates for targeted builds | CI can skip irrelevant families |

**Combined payoff**: a typical code-change → test cycle drops from **2–4
hours** to **5–15 minutes** — an order of magnitude improvement.

---

## Safety rules (same as the API split)

1. **Verbatim moves** — `git mv`, no logic edits inside a split step
2. **One split per commit** — compile + test green before the next
3. **`pub use` re-exports** — dependent crates never notice the move
4. **Arch gates updated once** per split, then re-verified
5. **No feature deletion** — every public API stays available
6. **The thin facade crate preserves the old crate name** — so no
   downstream Cargo.toml changes are needed

## Relationship to the API split (PHOENIX_API_PLUGIN_SPLIT_PLAN.md)

The API split (W0–W8) and the storage split (S1) are independent and can
run in parallel. The API split's W0 kernel needs `phoenix-storage-types`
from S1 — so **S1 Step 1 (types) should land before W0** if both are in
progress. Otherwise, do S1 first, then the API split.

---

## Immediate action items (no split needed — quick wins)

| Fix | Impact |
|---|---|
| Enable sccache for msvc (it was crashing) | Cache hits reduce rebuild by 50–80% |
| Increase `-j 1` to `-j 2` for dependency-only builds | 2× faster deps phase |
| Add `--profile fast` (opt-level=0, debug=0) for check builds | `cargo check` drops to minutes |
| Pin `surrealdb-core` to a pre-built sccache artifact | No recompile unless the crate changes |
