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

## Phase 1 — Burn the dead names, and record what is merely unwired

*The lowest-risk phase: the names and the files that carry nothing.*

**What the audit changed.** The plan originally proposed deleting the 50 crates
that nothing loads. A per-crate audit of their public symbols against the whole
tree showed that is **wrong for 44 of them**. Most are not duplicates: they hold
features no other crate has.

| | Crates | Public symbols | Symbols found nowhere else |
| --- | --- | --- | --- |
| Genuine copies | 4 | 84 | 6 |
| Unwired features | 42 | ~5,900 | ~4,700 |

`phoenix-lsp` is 21 symbols of language-server support, 13 of them unique.
`phoenix-agent-terminal-ui` is a whole second terminal UI, 1,871 symbols, 1,738
of them unique. Deleting them would not remove duplication; it would remove
work. So Phase 1 does what the measurement supports:

1. **Delete the 28 compat shims with no consumer.** Each one is a single
   `pub use …::*;` line, so its public surface *is* the canonical module's
   public surface. Verified mechanically: 27 re-export a module that is still in
   the tree, and the 28th (`phoenix-bwrap`) had no code at all — the `bwrap`
   binary it named is still built by `phoenix-security`.
2. **Move the tests that belong to the canonical crate.** `phoenix-model-catalog`
   carried 1,163 lines of catalogue tests and `phoenix-tui-render` carried 898
   lines of examples and tests, while the canonical crates had no `tests/`
   directory at all. The tests move first; the shim goes second.
3. **Delete the 225 uncompiled source files** in `phoenix-memory/advanced-source/`.
   They were in neither `Cargo.toml` nor `lib.rs`, so they were never built — and
   one of them was a fourth copy of the rank-fusion code.
4. **Flip the 21 remaining shims' consumers onto the canonical crate and delete
   the shim.** G9 proves each one resolves, so this is mechanical.
5. **Record the unwired crates instead of deleting them.**
   `crates/kernel/phoenix-arch-tests/unwired-crates.toml` lists every crate that
   nothing mounts, with the reason and an explanation. G8 checks that the list
   covers them all, so a new unwired crate fails the gate until someone says why
   it is acceptable. The knowledge is kept; the hole is named.

**Gate:** G6 is at 0, the workspace builds, the harness is unchanged at 69
probes, 0 failed, and the agent still answers.

**Risk:** low. Every deletion is a re-export or an uncompiled file, and each one
is checked against the tree before it goes.

**Done.** All 49 shims are gone and `crates/compat/` is empty. The 21 that still
had consumers were flipped onto the crate that owns the code — the dependency,
the import paths and the feature flags — with every canonical module verified
public first. The workspace went from 178 members to 123, the crates touching
Surreal outside the store from 367 to 275, and the crates pulling in the storage
engine from 37 to 32.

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
| 1 dead names | 49 shims, 225 uncompiled files | low | deletes what nothing loads; shrinks every later review |
| 2 provider stack | ~90 KB of conversion | medium | the canonical formats already exist in the contract crate |
| 3 terminal UI | ~5.7 MB | medium-high | a second complete UI with its own theme system |
| 4 browser / web | ~0.5 MB | low-medium | self-contained inside two crates |
| 5 agent vocabulary | wide | medium | mechanical, but crosses crate boundaries |
| 6 retrieval vocabulary | small | medium | the layer the agent's own memory runs on |

### What each phase is worth, measured

The audit changed two of the estimates. The provider stack is **not** 2.27 MB of
duplication: of `phoenix-agent-ai`'s 56 provider files only the four
`convert.rs` files duplicate the contract crate's formats. The rest — the
streams, the OAuth flows, the Bedrock and Codex transports, the Faux provider —
is unique work that happens to live in the same directory. And the terminal UI
is the phase that carries the risk: it is the only one with a visible surface.

### Who does what

The five work items in `docs/AGENT_PROMPTS.md` already partition the crates
this plan touches, so the phases map onto them:

| Phase | Owner | Crates |
| --- | --- | --- |
| 2 provider stack | the provider and model layer | `phoenix-provider-types`, `phoenix-models`, `phoenix-agent-ai` |
| 3 terminal UI | the terminal-UI crate | `phoenix-tui` and `phoenix-agent-terminal-ui` |
| 4 browser / web | the live web family | `phoenix-web`, `phoenix-browser` |
| 5 agent vocabulary | the agent's tool families | `phoenix-agent`, `phoenix-agent-types`, `phoenix-agent-runtime` |
| 6 retrieval vocabulary | the memory and storage layer | `phoenix-memory`, `phoenix-graph-engine`, `phoenix-models` |

The operator's work — the instrumentation, the safe deletions and the map — is
done. The gates are the handoff: each agent's phase lowers a baseline, and the
gate fails if a concern gains an owner.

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
