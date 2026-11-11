# One owner per concern

Phoenix has 178 crates. A survey found that the duplication is not copy-pasted
files — it is the same *concern* owned by several crates at once. This plan
collapses each concern onto one owner, in an order that keeps the installation
working at every step.

Everything below is measured, not assumed. The numbers come from a survey of
the tree on 2026-11-11, and each phase names the gate that proves it.

## What the survey found

| Finding | Size | Evidence |
| --- | --- | --- |
| Every crate under `crates/compat/` is a pure re-export shim — **not one** reimplements anything | 49 crates | each `src/lib.rs` is one `pub use …::*;` and zero declarations |
| …and 28 of them have no consumer at all | 28 crates | `cargo metadata` dependency scan |
| Crates with no Cargo consumer **and** absent from the live plugin inventory | 50 crates, 593 files, 11.9 MB | live `/api/ops/integration-health` lists 122 plugins; none of the 50 is among them |
| The provider wire stack exists three times over | ~2.27 MB | `phoenix-agent-ai/src/providers/`, `phoenix-models/src/providers/`, `phoenix-provider-types/src/formats/` each implement Anthropic/OpenAI/Google message+tool conversion |
| …and **none** of the three is on the runtime path | — | `phoenix-agent-ai`'s `providers` module is private and used only by its own tests; `phoenix-models/src/providers/` is reachable only through a compat shim |
| `phoenix-agent-runtime` re-declares the whole agent wire vocabulary | 19 of 19 types | `src/types.rs` vs `phoenix-agent-types/src/ai/mod.rs` |
| Two live theme systems | 819 KB + 4.9 MB | `phoenix-tui` (16 built-in themes, ~90 colour tokens) vs `phoenix-agent-terminal-ui` (3 JSON themes) |
| Two CDP browser clients inside one crate | 164 KB | `phoenix-browser/src/lib.rs` (async) vs `src/browser.rs` (sync) — with **different** screenshot caps (16 MB vs 32 MB) and different production paths |
| Two HTML→text converters and two search stacks inside `phoenix-web` | 325 KB | `src/extract.rs` vs `src/web_extract.rs`; `src/search/mod.rs` vs `src/web_search.rs` |
| The retrieval vocabulary has many owners | — | `Embedder` trait ×3, deterministic embedder ×3, RRF fusion ×4, `SearchMode` ×4, `Usage` ×8, `ToolCall` ×6, `Message` ×5, `HttpResponse` ×3 |
| Literal duplicate files | **2 of 3,573** | only `shell_scan.rs` and the Tauri schema pair |
| An uncompiled source tree | 222 files | `phoenix-memory/advanced-source/` is in neither `Cargo.toml` nor `lib.rs` |

The last two rows are the important ones: **copy-paste is not the problem**.
The problem is that a concern has several owners, so a fix lands in one of them
and the other keeps the old behaviour. That is what the owner-split in the
storage crate was: two labels, one operator.

The workspace already has the right instrument for this. `crates/kernel/phoenix-arch-tests`
runs ratchet gates G2–G6, and **G6 is exactly a compat-shim burn-down** — the
count may only decrease, and the baseline (`{"count": 49}`) is a diff a reviewer
can read.

## The rules this plan follows

* **One canonical implementation per capability.** Where a concern has two
  owners, the second becomes a re-export of the first — the same shape the
  compat shims already use, and the shape G6 already enforces.
* **Nothing is deleted without its replacement landing first.** Every phase
  ends with the canonical owner in place, its users moved onto it, and only then
  the old copy removed.
* **A fix lands with the probe that would have caught it.** The capability
  harness (`phoenix capabilities`) is the gate; each phase adds or tightens a row.
* **The build stays green.** The workspace builds in one shared target
  directory, so a phase that breaks compilation costs everyone.

## Phase 0 — Make the duplication visible, and stop it coming back

*Nothing is consolidated yet. This phase makes the problem measurable and
permanent.*

1. Add a **G7 ratchet** to `phoenix-arch-tests`: a baseline of the
   duplicate-`pub`-symbol inventory (the same extraction the survey used) with
   the rule that the count may only decrease, and the same
   `--update-baselines` story as G2–G6. A reviewer reads a one-line diff when a
   concern gains a second owner.
2. Add a **G8 ratchet** for crates with no consumer and no live plugin: a
   crate may not *become* one. The 50 measured today are recorded in the
   baseline and burn down from there.
3. Write `docs/CRATE_OWNERS.md`: one row per concern — the concern, its
   canonical owner, the crates that shadow it, and the phase that resolves it.
   This is the map the other five agents work from, and the document the next
   agent reads first.
4. Extend `phoenix capabilities` with a row per concern: `working` when the
   canonical owner is the only live one, `FAIL` when a second owner is
   registered at runtime.

**Gate:** `cargo test -p phoenix-arch-tests`; the harness reads one more row.

## Phase 1 — Burn the dead names

*The lowest-risk phase and the biggest immediate clarity: 50 crates and 593
files that nothing loads.*

1. Delete the **28 compat shims with no consumer**, and lower the G6 baseline
   to match.
2. For the **21 shims that still have consumers**: move the shim's own `tests/`
   and `examples/` into the canonical crate first. Today `phoenix-model-catalog`
   holds 1,163 lines of tests and `phoenix-tui-render` holds 898 — testing the
   *shim* while the canonical crate has no test directory at all. The tests
   move, then the consumers move onto the canonical crate, then the shim goes.
3. Delete the **50 dead crates** (no Cargo consumer, absent from the live
   122-plugin inventory). For each, first confirm with the plan's own evidence
   that nothing loads it by id: `phoenix-lsp`, `phoenix-jobs`, `phoenix-guard`,
   `phoenix-agent-runtime`, `phoenix-agent-engine`, `phoenix-agent-telemetry`,
   `phoenix-agent-sdk`, `phoenix-rig-agent`, `phoenix-context-management`,
   `phoenix-json-repair`, `phoenix-agent-terminal-ui`, `phoenix-http-client`,
   `phoenix-session-query/insight/projection`, `phoenix-message-history`, and
   the rest.
4. Deal with the **222 uncompiled files** in `phoenix-memory/advanced-source/`:
   either wire them in or delete them. Uncompiled source is a trap — it looks
   like an implementation and is not one.
5. Fold the two genuine file duplicates: `shell_scan.rs` (identical in
   `phoenix-brain-agent` and `phoenix-command-analysis`) and the Tauri schema
   pair.

**Gate:** G6 and G8 baselines drop; `cargo build` is green; the harness is
unchanged at 69 probes, 0 failed.

**Risk:** low. The blast radius is the workspace manifest and the consumers of
21 shims.

## Phase 2 — One provider stack

*The largest single duplication in the tree: ~2.27 MB of the same wire formats,
three times, none of it on the runtime path.*

The live path today is `phoenix-models/src/adapters.rs`. The canonical home for
wire *formats* is `crates/contracts/phoenix-provider-types/src/formats/` — a
contract crate is where a format belongs, because both the agents and the
provider adapter must agree on it.

1. `phoenix-provider-types::formats` becomes the only implementation of the
   Anthropic, OpenAI and Google message and tool conversion.
2. `phoenix-agent-ai/src/providers/` and `phoenix-models/src/providers/` become
   re-exports of it. The OAuth flows, the transport specifics and the model
   catalogue table stay where they are — those are not the format.
3. `phoenix-agent-ai`'s `Provider` trait and `phoenix-provider-types`'s
   `Provider` alias converge on one name in one crate.
4. The **model catalogue** keeps exactly one home: `phoenix-models`
   (which already owns `models_generated`), with `phoenix-agent-ai`'s copy
   deleted.

**Gate:** the live agent turn still answers — `phoenix exec 'Reply with exactly
the word ACK'` — and the harness's tool rows are unchanged.

**Risk:** medium. The formats are the most behaviour-dense code in the tree;
the three copies have drifted, so "pick one" is not "delete two".

## Phase 3 — One theme, one terminal UI

*The second largest duplication: two complete terminal-UI stacks, each with its
own theme system.*

`AGENTS.md` already sets the direction: reuse `phoenix-tui`'s palette roles and
`UiTheme`, and keep product-specific behaviour through an explicit mapping
rather than assuming a shared `Theme` type exists.

1. `phoenix-tui` is canonical for the theme: `UiTheme`, `ThemeId`, `Role`,
   the ~90 colour tokens, `ThemeMode`, `adapt_color_for_theme`.
2. `phoenix-agent-terminal-ui`'s three JSON themes become **mappings onto
   `phoenix-tui`'s theme set**, not a second theme system.
3. The duplicated primitives inside `phoenix-tui` itself collapse:
   `indexed_to_rgb` is implemented twice in one crate
   (`src/style/color.rs:311` and `src/terminal_workspace/color_support.rs:273`),
   and `luminance` exists in two places.
4. The CLI's transcript currently ignores its own crate's palette and hardcodes
   `Color::Cyan` — it is a *third* theme in the same repository. It moves onto
   the crate's palette.
5. Terminal restore (`TerminalRestoreGuard` vs `exit_restore.rs`) and the ANSI
   handling (`ansi_escape` vs `strip_ansi`) each get one owner.

**Gate:** the TUI still renders, the theme is still switchable, and the
harness's rows are unchanged. A screenshot before and after is the evidence.

**Risk:** medium-high, and it is the one phase with a visible surface. It is
worth doing *after* phases 1–2, because phase 1 removes 4.9 MB of the
competing stack.

## Phase 4 — One browser, one web stack

*Two owners of the same concern inside single crates — the cheapest real
duplication to remove.*

1. `phoenix-browser`: one CDP client. The async one (`src/lib.rs`) and the sync
   one (`src/browser.rs`) become one; the **divergent screenshot caps
   (16 MB vs 32 MB)** are resolved to one number, which is a real behaviour
   decision, not a merge detail.
2. `phoenix-web`: one `html_to_text` (today `src/extract.rs:408` returns a
   `String` and `src/web_extract.rs:39` returns `(String, Option<String>)`),
   one title extractor, one search stack (`src/search/mod.rs` vs
   `src/web_search.rs`), one HTTP client.
3. Browser *discovery* is one concern with three owners today
   (`phoenix-browser::detect_binary`, `phoenix-browser::which`,
   `phoenix-web::find_browser`).

**Gate:** the browser family row in the harness stays `working`, and the
web-search family stays `working` — both are measured against the live
service.

**Risk:** low-to-medium.

## Phase 5 — One agent wire vocabulary

*`phoenix-agent-runtime` re-declares 19 of the 19 canonical agent types.*

1. `phoenix-agent-types::ai` is the one vocabulary. `phoenix-agent-runtime`
   either re-exports it or is deleted (phase 1 removes it as dead, which is
   the cheaper answer — so this phase may be mostly about making sure the
   *live* crates use one vocabulary).
2. The same name, the same meaning, one home: `Message` (5 owners),
   `ToolCall` (6), `Usage` (8), `Provider` (5), `HttpResponse` (3),
   `SearchHit` (4), `SearchMode` (4), `ModelUsage` (3), `RetryPolicy` (2),
   `CircuitBreaker` (2), `SandboxPolicy` (3), `RedactionPolicy` (2),
   `FileMatch` (2), `ProviderError` (2), `JsonRepairError` (2).
3. The **compaction** concern has three owners (`phoenix-agent/src/compaction.rs`,
   `phoenix-context-management/src/summarize.rs`,
   `phoenix-agent/src/context_archive.rs`) over two different message types.
   The message types unify first; then compaction has one owner.

**Gate:** G7's duplicate-symbol baseline drops; the agent turn still answers.

**Risk:** medium — these types cross crate boundaries, so the migration is
mechanical but wide.

## Phase 6 — One retrieval vocabulary

*The seam the agent's own memory runs on.*

1. One `Embedder` trait (three today: `phoenix-models`, `phoenix-memory`,
   `phoenix-graph-engine`).
2. One deterministic embedder (three: `phoenix-models`,
   `phoenix-storage-surrealdb::support`, `phoenix-graph-engine` — the
   graph-engine copy is its own FNV-1a + trigram implementation).
3. One RRF fusion (four: `phoenix-memory`, `phoenix-graph-engine`,
   `phoenix-storage-surrealdb::records::memory_search`,
   `phoenix-memory/src/letta/search.rs`).
4. One `SearchMode` (four owners, two different meanings — `Lexical/Vector/Hybrid`
   against `Local/Global/Drift/Ppr`).

**Gate:** the harness's memory row stays `working`, the agent's recall still
returns the record it quoted, and the reinforcement probe still passes.

**Risk:** medium. This is the layer the agent's own memory depends on, and it
already has one live bug class (the owner split) behind it.

## The order, and why

| Phase | Removes | Risk | Why here |
| --- | --- | --- | --- |
| 0 instrument | — | none | every later phase is checked by something |
| 1 dead names | 50 crates, 11.9 MB | low | deletes what nothing loads; shrinks every later review |
| 2 provider stack | ~2.27 MB | medium | the largest real duplication, and none of it is live |
| 3 terminal UI | ~5.7 MB | medium-high | after phase 1 has removed the competing stack's bulk |
| 4 browser / web | ~0.5 MB | low-medium | self-contained inside two crates |
| 5 agent vocabulary | wide | medium | mechanical, but crosses crate boundaries |
| 6 retrieval vocabulary | small | medium | the layer the agent's own memory runs on |

Phases 1 and 2 are independent and can run in parallel on different worktrees.
Phases 3–6 each touch one concern and should be sequential.

## What each phase leaves behind

* A lower ratchet baseline (G6, G7, G8) that a reviewer reads as a diff.
* A row in `docs/CRATE_OWNERS.md` that says *resolved*, with the canonical
  owner named.
* A harness row that would have caught the problem.

## What this plan does not do

* It does not merge crates that share a *name* but not a concern — the session
  store and the session insight are different subjects, and merging them would
  make the code worse.
* It does not change the plugin-first architecture. Every canonical owner stays
  where it is today; only the shadows go.
* It does not delete the `crates/compat` pattern. The pattern is the *mechanism*
  — a re-export shim keeps the old name working while the new owner takes over
  — and G6 keeps the count honest.
