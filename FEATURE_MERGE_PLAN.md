# FEATURE-MERGE PLAN — one canonical capability per family, zero functionality change

**Principle:** where several plugins implement the same capability under different names,
the ALGORITHM moves to one canonical home in an existing shared crate; every plugin keeps
its exact public function (same name, same signature, same observable output) as a thin
delegate that passes its behavior as an explicit style/mode parameter. **Nothing is
deleted; nothing observable changes; the logic exists exactly once.**

Evidence base: the 43,441-function semantic scan (`DUPLICATE_FEATURES_REPORT.md`,
`.tmp/semantic_dup_scan.py`, full bodies in `.tmp/family_bodies.txt`).

**Rule set (from the mission):**
- Canonicals live ONLY in existing shared crates — `phoenix-utils` (text/formatting),
  `phoenix-agent-types::platform::dirs` (paths), `phoenix-core` (errors). No new crates.
- One family = one commit = one compile gate. A golden-output test per style variant is
  added with the canonical so merge correctness is provable, not assumed.
- Families whose differences are TYPE systems (not parameters) are not merged — listed
  in §4 so the "why not" is permanent.

---

## §1 Family merge plans (7 families, in execution order)

### F1 — slug generation (8 impls across 7 crates → 1 canonical)
**Home:** `phoenix-utils::text::slug`
**Canonical API:**
```rust
pub enum SlugStyle { CollapseDashes, PerCharDashes, Underscores }
pub struct SlugOpts { style: SlugStyle, trim: bool, separator: char, lowercase: bool }
pub fn slugify_with(name: &str, opts: SlugOpts) -> String
```
**Delegates (exact behavior preserved):**
| Current fn | Style it becomes |
|---|---|
| `phoenix-company-workspace::slugify` | CollapseDashes, no trim (current body's exact flags) |
| `phoenix-recipes::loader::slugify` | CollapseDashes + leading-dash guard |
| `phoenix-api::company_blueprints::slugify_department` | CollapseDashes (its exact pending-dash order) |
| `phoenix-storage-surrealdb::companies::slugify` | PerCharDashes + trim both ends |
| `phoenix-superagent::sanitize_slug` | PerCharDashes + collapse + trim (matches its body) |
| `phoenix-subagents::plugin::slugify` | Underscores |
| `phoenix-office::layout::slugify` | keeps its `Result<_, LayoutError>` wrapper; core algorithm delegated |
**Gate:** golden tests for each style (`"Hello World_2!"` → exact expected per style); each
delegate's output byte-compared against its old body's output on 10 fixed inputs before the swap.

### F2 — duration formatting (7 formatters across 5 crates → 1 canonical)
**Home:** `phoenix-utils::text::duration`
**Canonical API:**
```rust
pub enum DurationStyle { Clock(HmsPrecision), Human(WordStyle), BashSeconds, Banded }
pub fn format_duration_with(secs: u64 | ms: u64, style: DurationStyle) -> String
```
Each of the 7 current fns (`format_elapsed` H:MM:SS clock, `format_working_elapsed`,
`format_duration` ×3 variants, `format_goal_elapsed`, `format_bash_duration`,
`format_duration_estimate` banded, kanban `humantime_word` already unified) becomes a
2-line delegate passing its exact format. Golden tests per style.

### F3 — ANSI stripping (2 impls → 1 canonical)
**Home:** `phoenix-sanitization` (it has the richer `keep_sgr` variant) — OR keep
terminal-ui's as the canonical and let sanitization delegate with `KeepSgr=false`… decided
at implementation by which body is the superset. `terminal-ui::ansi::strip_ansi` delegates
to it; `error_summary` keeps delegating to terminal-ui (chain intact).

### F4 — safe_record_id (2 impls → 1 canonical with label parameter)
**Home:** `phoenix-core` (error helpers already live there)
```rust
pub fn safe_record_id_checked(id: &str, label: &str) -> Result<&str, String>
```
superagent (`"record id is required"`) and memory (`"record_id is required"`) keep their
exact error strings via the `label` param. Both delegate.

### F5 — home-directory lookup (2 stragglers → canonical already exists)
**Home:** `phoenix-agent-types::platform::dirs` (already canonical — lane/tui/terminal-ui
already delegate). Remaining:
- `phoenix-agent::letta::home_directory` → delegate to `dirs::home_dir()` **only if** the
  HOMEDRIVE/HOMEPATH extra fallback is confirmed acceptable — else parameterize
  (`HomeLookupMode::NoWindowsFallback`). Decided by a test comparing both outputs on the
  three env-var combinations.
- `phoenix-recipes::params::home_directory` (Windows-only USERPROFILE, no HOME) →
  delegate with `HomeLookupMode::UserProfileOnly`.

### F6 — test-fixture dedup (`write_json` ×38, `bind` ×20)
**Home:** per-crate `#[cfg(test)] mod test_support` — consolidated WITHIN each crate
(no new dev-crate). Mechanical, test-only, zero production impact. Lowest priority.

### F7 — record-id domain wrappers (13 wrappers)
**No merge** — they already share the primitive (`RecordId::new` / `ids::key`); the
wrappers ARE the domain vocabulary. Documented as non-duplicates.

## §2 What stays per-plugin (NOT duplication — domain boundaries)
kanban ≠ messages ≠ projects ≠ company ≠ groupchat: distinct domains with distinct
storage schemas and routes. The storage facade, HTTP routes, and tool surfaces are
per-domain by design. The 2026-11-11 audit's "boundary/different" vocabulary decisions
(117 boundary + 219 different) remain authoritative.

## §3 Non-mergeables (permanent, evidence-backed)
- `coerce_to_schema` tools vs json-repair — type systems (Value vs Schema), not parameters
- TLS triple-stack — deliberate fallback architecture (`route_aware_client_pool` tests)
- browser sync/async stacks — different consumers
- per-type constructors/error enums — Rust requires per-type impls

## §4 Execution protocol (per family)
1. Write the canonical + golden tests for EVERY delegate's current output (fixtures from
   the old body).
2. Swap each call site to a 2-line delegate; keep name + signature + error text.
3. `cargo check -p <affected crates in ONE invocation>` + run the family's golden tests.
4. One commit per family: `refactor(<family>): merge <N> implementations into one canonical`.
5. Record the before/after in BUILD_OPT_RESULTS.md (compile-time effect is the point:
   8 slugify impls → 1 = less codegen + one place to fix bugs).

## §5 Sequencing & STATUS (2026-11-17)

| Family | Status | Commit |
|---|---|---|
| F1 slug | ✅ **IMPLEMENTED** — canonical `phoenix_utils::text::collapse_slug` + 3 delegates (company-workspace, office, recipes) + golden tests + dep edges; the other 4 slug impls documented as distinct contracts | `db0d5e6` |
| F2 duration | ✅ **CLOSED** — the only true duplicate (`humantime_word` ×2 kanban) was fixed earlier; the remaining 7 formatters have different output contracts (UI-visible) and stay | earlier commit |
| F3 ANSI | ⏸ deferred — the two impls' equivalence is unproven without the compiler; merge after PHASE1 green | — |
| F4 safe_record_id | ✅ **IMPLEMENTED** — `phoenix_core::record_id::safe_record_id_checked(id, label)`; both delegates keep exact error strings | `abe026d` |
| F5 home-dir | ⏸ deferred — delegation needs a new `phoenix-agent → phoenix-agent-types` edge; land with compile feedback | — |
| F6 test fixtures | ⏸ deferred — test-only, zero production impact | — |

The pipeline (PID 9068) lands PHASE1 (green default check) first; deferred families
execute immediately after, one commit each, compile-gated.
Estimated total so far: ~90 lines deleted, ~60 canonical+test lines added, 0 features touched.
