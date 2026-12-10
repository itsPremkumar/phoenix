# Old AI provider stack — shim retirement inventory (deletion-readiness)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-05. Scope: inventory only — **no runtime code changed, no cargo
command run** (shared cargo lock in use), no commit. This is the
deletion-readiness companion to `docs/consolidation/provider-parity.md`
(commit `383982e2`): parity already proves cost is one implementation via
re-exports to `phoenix_provider_contracts::cost`. Here every remaining
dependent of the old stack is listed with its exact replacement and deletion
order.

Method: `rg` only (ripgrep), excluding `target/`, `node_modules/`, `wt/`.
Baseline: HEAD `82acd894` (contains `383982e2`) **plus working-tree state as
found** — two pre-existing uncommitted items affect the counts and are
marked † below: (1) untracked
`crates/plugins/models/phoenix-models/tests/provider_parity.rs` (the Task 4.1
parity test, in progress), (2) a modified
`crates/plugins/models/phoenix-models/Cargo.toml` adding a dev-only
`phoenix-provider-contracts` path dep (`Cargo.toml:68-70`). Neither was
touched by this inventory. If the parity test lands as-is, its † lines pin
several shims in Table 3 and must be rewritten in Step 5 before those shims
can go.

Old stack in scope: `crates/plugins/agents/phoenix-agent-ai` (facade) and
`crates/plugins/agents/phoenix-ai-providers` (implementations). The extracted
crates they re-export — `phoenix-ai-types`, `phoenix-ai-utils`,
`phoenix-ai-oauth` — are **not** in retirement scope; "canonical replacement"
below therefore has two tiers: (i) exact-object direct import from the
underlying extracted crate (zero behaviour change, kills the shim), and
(ii) final canonical home per `provider-parity.md` (contracts / formats /
model-providers), where a blocker exists.

## Counts by class

Unit: Rust code lines outside the two old crates matching
`phoenix_agent_ai::` / `phoenix_ai_providers::` (23 lines in 8 files; 2 further
hits are doc comments: `canonical_bridge.rs:5` inside old stack,
`provider_parity.rs:3` †).

| Class | Lines | Detail |
|---|---|---|
| (a) Transportable to canonical target now | 3 production (+11 test-only mechanically) | `registry.rs:6` → contracts cost; `transports.rs:238,240` → ai-types (see Table 2) |
| (b) Test-only | 19 | `pinning.rs:106` (in-src `#[cfg(test)]`), 8 in `tests/integration/phoenix-agent-ai/*`, 1 in `tests/integration/phoenix-models/custom_ca_native_once.rs`, 9 in †`provider_parity.rs` |
| (c) Genuine blocker (flagged subset) | 6 lines, 2 structural blockers | Production: `fetch.rs:70` (TLS). Test-only lines that also block: `custom_ca_native_once.rs:21`, `provider_parity.rs:547` † (TLS), `opencode_session.rs:60`, `codex_extra_ca.rs:148,177` (legacy stream facade / Codex WS). Structural: TLS builder divergence; payload-builder trait incompatibility (no external import lines — blocks wholesale `providers/*` transport, §Blockers) |

Manifest dependents (`Cargo.toml` only, `rg -g Cargo.toml`):

| Dependent manifest | Line | Depends on | External to old stack? |
|---|---|---|---|
| `crates/plugins/models/phoenix-models/Cargo.toml` | 28 | `phoenix-agent-ai.workspace = true` | **Yes — live** (imports in Table 2) |
| `crates/plugins/models/phoenix-model-providers/Cargo.toml` | 25 | `phoenix-agent-ai.workspace = true` | **Yes — unused**: zero `phoenix_agent_ai::` hits in that crate (full-tree `rg -g *.rs`) |
| `crates/plugins/agents/phoenix-agent-ai/Cargo.toml` | 17 | `phoenix-ai-providers = { path = "../phoenix-ai-providers" }` | No — the only ai-providers dependent anywhere; internal to old stack |
| `Cargo.toml` (workspace root) | 48 | member `phoenix-ai-providers` | Membership, not a dependency edge (no `[workspace.dependencies]` entry for ai-providers) |
| `Cargo.toml` (workspace root) | 144 | member `phoenix-agent-ai` | Membership |
| `Cargo.toml` (workspace root) | 345 | `phoenix-agent-ai = { path = "crates/plugins/agents/phoenix-agent-ai" }` in `[workspace.dependencies]` | Definition consumed by the two `workspace = true` edges above |

Descriptions mentioning the old stack (`phoenix-ai-utils/Cargo.toml:6`,
`phoenix-ai-types/Cargo.toml:6`, `phoenix-ai-oauth/Cargo.toml:6`,
`phoenix-ai-providers/Cargo.toml:6`) are prose, not dependency edges.

## Table 2 — Every external Rust import of the old stack

"Outside" = outside `crates/plugins/agents/phoenix-agent-ai` and
`crates/plugins/agents/phoenix-ai-providers`. Verification command form for
every row (PowerShell): `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p <crate> -j 1`
with the crate shown.

| # | File:line | Import | Class | Canonical replacement | Step | Verify (`-p`) |
|---|---|---|---|---|---|---|
| 1 | `crates/plugins/models/phoenix-models/src/registry.rs:6` | `phoenix_agent_ai::canonical_cost::{CostInput, CostMath, CostRates, TokenCounts}` | (a) | `phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts}` — identical types (agent-ai `lib.rs:58-60` re-exports that module). Add main dep on contracts to phoenix-models (path already proven by †dev-dep at its `Cargo.toml:68-70`) | 2 | phoenix-models |
| 2 | `crates/plugins/models/phoenix-models/src/model_catalog/fetch.rs:70` | `phoenix_agent_ai::utils::tls::http_client_builder()` | **(c) blocker** | Interim exact-object: `phoenix_ai_utils::utils_inner::tls::http_client_builder()` (same fn, `phoenix-ai-utils/.../tls.rs:42-49`; agent-ai chain is `lib.rs:27→utils`). Final target `ApiClient` builder in phoenix-model-providers is **blocked** — see TLS blocker below (`http_client_builder` is `pub(crate)`, `api_client.rs:312`; semantics diverge) | 8 gate | phoenix-models |
| 3 | `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:238` | `phoenix_agent_ai::models_generated::get_providers()` | (a) | `phoenix_ai_types::models_generated::get_providers()` — identical fn (agent-ai `lib.rs:17` re-exports ai-types). Add `phoenix-ai-types` dep to phoenix-models (no root workspace-deps entry exists; path from phoenix-models is `../../../plugins/agents/phoenix-ai-types`, or add a workspace entry in this step). Type identity holds: ai-types `Model` = `phoenix_agent_types::ai::Model` = phoenix-models' `Model` (`model_catalog/mod.rs:14`) | 3 | phoenix-models |
| 4 | `.../transports.rs:240` | `phoenix_agent_ai::models_generated::get_models` (`.flat_map(...)`) | (a) | `phoenix_ai_types::models_generated::get_models` — same step/site as #3 | 3 | phoenix-models |
| 5 | `crates/plugins/models/phoenix-models/src/model_catalog/pinning.rs:106` | `phoenix_agent_ai::types::zero_model_cost()` | (b) test-only (inside `#[cfg(test)] mod tests`, `pinning.rs:81`) | Inline zero `phoenix_agent_types::ai::ModelCost{input:0.0.into(),output:0.0.into(),cache_read:0.0.into(),cache_write:0.0.into()}` (mirror of `phoenix-ai-types/src/types.rs:160-167`; phoenix-models already deps agent-types) — or ai-types `types::zero_model_cost()` once Step 3 adds the dep | 4 | phoenix-models |
| 6 | `tests/integration/phoenix-agent-ai/opencode_session.rs:1` | `phoenix_agent_ai::types::{CacheRetention, SimpleStreamOptions, StreamOptions}` | (b) | `phoenix_ai_types::types::{CacheRetention, SimpleStreamOptions, StreamOptions}` (identical; agent-ai `lib.rs:18`) | 10 | phoenix-agent-ai harness |
| 7 | `.../opencode_session.rs:60` | `phoenix_agent_ai::complete_simple(&model, &context, Some(options))` | (b)+(c) | No canonical equivalent: legacy `stream_simple` facade over the old `Provider` trait (agent-ai `stream.rs:50-69`). New trait is async with incompatible inputs (payload blocker). Disposition with Step 10: rewrite as trait-capture test or delete with the facade | 10 gate | phoenix-agent-ai harness |
| 8 | `tests/integration/phoenix-agent-ai/codex_extra_ca.rs:6` | `phoenix_agent_ai::types::{Context, Model, StopReason, StreamOptions, Transport}` | (b) | `phoenix_ai_types::types::{...}` (identical re-exports of agent-types vocabulary; `Context`/`Model` already imported from `phoenix_agent_types::ai` at `:2` in the sibling test) | 10 | phoenix-agent-ai harness |
| 9 | `.../codex_extra_ca.rs:148` | `phoenix_agent_ai::stream(` | (b)+(c) | Legacy facade (agent-ai `stream.rs:30-39`); no canonical equivalent — see #7 | 10 gate | phoenix-agent-ai harness |
| 10 | `.../codex_extra_ca.rs:170-172` | `phoenix_agent_ai::types::AssistantContent::{Text,Thinking,ToolCall}` (patterns) | (b) | `phoenix_ai_types::types::AssistantContent::{...}` | 10 | phoenix-agent-ai harness |
| 11 | `.../codex_extra_ca.rs:177` | `phoenix_agent_ai::codex_debug::close_websocket_sessions(...)` | (b)+(c) | **No canonical home**: `rg close_websocket_sessions` in `phoenix-model-providers` + `phoenix-provider-contracts` = 0 hits. Exists only via agent-ai `lib.rs:45-50` → ai-providers `openai_codex_responses::session`. Port or formally drop this coverage in Step 10 | 10 gate | phoenix-agent-ai harness |
| 12 | `tests/integration/phoenix-models/custom_ca_native_once.rs:21` | `phoenix_agent_ai::utils::tls::http_client_builder()` | (b)+(c) | Same TLS gate as #2. Test premise *is* the old semantics (native roots read once per process via `LazyLock`, `tls.rs:6-40`): an `ApiClient` replacement changes what is being asserted, so this is a blocker to preserving the test unchanged, not a mechanical swap | 8 gate | phoenix-models harness |
| 13† | `crates/plugins/models/phoenix-models/tests/provider_parity.rs:62` | `phoenix_agent_ai::models::CostOverrides as LegacyOverrides` | (b) | `phoenix_ai_types::models::CostOverrides` (identical; agent-ai `lib.rs:16`) | 5 | phoenix-models |
| 14† | `.../provider_parity.rs:63` | `phoenix_agent_ai::types::{Model, ModelCost, ModelInput, Usage}` | (b) | `phoenix_ai_types::types::{Model, ModelCost, ModelInput, Usage}` (agent-types re-exports, `phoenix-ai-types/src/types.rs:5-15`) | 5 | phoenix-models |
| 15† | `.../provider_parity.rs:126` | `phoenix_agent_ai::models::calculate_cost_values(` | (b) | `phoenix_ai_types::models::calculate_cost_values` (same fn; delegates to contracts `CostMath`, parity fact 1). Preserves the test's old-vs-new pin as ai-types-wrapper vs contracts | 5 | phoenix-models |
| 16† | `.../provider_parity.rs:219` | `phoenix_agent_ai::get_anthropic_cache_write_cost(...)` | (b) | Exact-object: `phoenix_ai_types::cache_pricing::get_anthropic_cache_write_cost`; canonical: `phoenix_provider_contracts::cost::get_anthropic_cache_write_cost` (agent-ai `lib.rs:77-84` root re-export; values pinned in parity S3) | 5 | phoenix-models |
| 17† | `.../provider_parity.rs:236` | `phoenix_agent_ai::get_anthropic_cache_costs(input_cost, "1h")` | (b) | `phoenix_provider_contracts::cost::get_anthropic_cache_costs` (S3 canonical; same-object alternative ai-types `cache_pricing`) | 5 | phoenix-models |
| 18† | `.../provider_parity.rs:313` | `phoenix_agent_ai::types::ModelInput` | (b) | `phoenix_ai_types::types::ModelInput` | 5 | phoenix-models |
| 19† | `.../provider_parity.rs:366` | `phoenix_agent_ai::types::zero_model_cost()` | (b) | As #5 (inline agent-types `ModelCost` zero, or ai-types after Step 3) | 5 | phoenix-models |
| 20† | `.../provider_parity.rs:428` | `phoenix_agent_ai::types::ModelInput` | (b) | `phoenix_ai_types::types::ModelInput` | 5 | phoenix-models |
| 21† | `.../provider_parity.rs:547` | `phoenix_agent_ai::utils::tls::http_client_builder()` | (b)+(c) | TLS gate as #2 (build-succeeds pin only, parity proposed test 7 — interim ai-utils direct import preserves it exactly) | 8 gate | phoenix-models |

Internal old-stack imports (not external, listed for completeness — these are
the edges Table 3 steps must rewire or delete with the crates):
`phoenix-agent-ai/src/lib.rs:21` `pub use phoenix_ai_providers::providers`;
`phoenix-agent-ai/src/registry.rs:3` `pub use phoenix_ai_providers::registry::*`;
`phoenix-agent-ai/src/stream.rs:12` `pub(crate) use phoenix_ai_providers::stream::clamp_output_budget`;
`phoenix-agent-ai/src/stream.rs:14` `use phoenix_ai_providers::stream::estimated_input_tokens` (`#[cfg(test)]`).

Tests under `tests/integration/` are not referenced by any `Cargo.toml`
(`rg` for their filenames across manifests = 0 hits beyond the files
themselves): they are compiled by an external/manual harness. Their
verification is therefore "the harness that compiles them" plus
`cargo check -p phoenix-agent-ai -j 1` for the facade they exercise; the
controller must confirm the harness before Step 10.

## Table 3 — `phoenix-agent-ai/src/lib.rs` shims

External = `phoenix_agent_ai::<path>` hits outside the old crates (Table 2).
Internal = `crate::<path>` hits inside `phoenix-agent-ai/src` (`rg` line
count; the crate is now just `canonical_bridge.rs`, `stream.rs`,
`registry.rs`, `oauth_token_bridge.rs`, `phoenix_inference_differential_test.rs`).

| lib.rs line | Shim | Underlying / canonical home | External | Internal | Verdict |
|---|---|---|---|---|---|
| 13 + 81-84 | `pub use phoenix_ai_types::cache_pricing` + root fns `get_anthropic_cache_costs`, `get_anthropic_cache_write_cost`, `has_standard_anthropic_cache_pricing`, `AnthropicCacheCreationUsage` | ai-types `cache_pricing` (exact); contracts `cost.rs:223-285` (canonical — note `has_standard_anthropic_cache_pricing` signature differs: contracts `(provider, model_id, input_cost)` vs ai-types `(&Model)`) | 0 at HEAD; †2 (parity :219,:236 pin root fns) | 0 | **First-safe group at HEAD**; after †lands, only after Step 5 rewrites. Remove 13+81-84 together |
| 14 | `pub use phoenix_ai_types::env_api_keys` | `phoenix_ai_types::env_api_keys` | 0 | 0 | **First-safe** |
| 15 | `pub use phoenix_ai_types::event_stream` | `phoenix_ai_types::event_stream` | 0 | 4 (`canonical_bridge.rs:12,466,624`, `stream.rs:19`) | Zero-external; rewire internal then remove (Step 7) |
| 16 | `pub use phoenix_ai_types::models` | `phoenix_ai_types::models` | 0 at HEAD (†parity :62,:126) | 0 | First-safe at HEAD; Step 5 if †landed |
| 17 | `pub use phoenix_ai_types::models_generated` | `phoenix_ai_types::models_generated` | 2 lines (transports :238,:240) | 0 | Remove immediately after Step 3 |
| 18 | `pub use phoenix_ai_types::types` | `phoenix_ai_types::types` | pinning :106 + integration tests + †parity | 25 lines (`canonical_bridge.rs`, `stream.rs`, differential test) | Last: external fixes (Steps 4,5,10) + internal rewire (Step 7) |
| 21 | `pub use phoenix_ai_providers::providers` | `phoenix_ai_providers::providers` (interim); ports to model-providers/formats (final, blocked) | 0 | 2 (`lib.rs:46` codex_debug, differential test :3) | Step 7 interim rewire; wholesale transport blocked (Step 10) |
| 24 | `pub use phoenix_ai_oauth::oauth` | `phoenix_ai_oauth::oauth` | 0 | 0 | **First-safe** |
| 27 | `pub use phoenix_ai_utils::utils` | `phoenix_ai_utils::utils` | fetch :70, custom_ca :21, †parity :547 (all via `utils::tls`) | 0 (`crate::utils::` = 0) | Gated with TLS Step 8 (interim rewire to `phoenix_ai_utils::utils::tls`) |
| 28 | `pub use phoenix_ai_utils::utils_inner` | `phoenix_ai_utils::utils_inner` | 0 | 1 (`stream.rs:22` `crate::utils_inner::ProviderError` → `phoenix_ai_utils::utils_inner::stream_failure::ProviderError`, defined `stream_failure.rs:308`) | Zero-external; rewire 1 line (Step 7) |
| 35 (+52 root) | `pub mod registry` / `pub use registry::{Provider, ProviderRegistry}` — module itself re-exports `phoenix_ai_providers::registry::*` (`registry.rs:3`) | `phoenix_ai_providers::registry` (old trait) / contracts `Provider` (final, incompatible) | 0 | 2 (`stream.rs:20,24`) | Root re-exports first-safe; module removal Step 7/10 |
| 41 | `pub use event_stream::{AssistantMessageEventExt, AssistantMessageEventStream}` | `phoenix_ai_types::event_stream::{...}` | 0 | 0 root-path (internal uses go via `crate::event_stream::`) | **First-safe** |
| 42 | `pub use phoenix_provider_types::formats` | `phoenix_provider_types::formats` | 0 | 0 | **First-safe** |
| 43 | `pub use providers::faux` | `phoenix_ai_providers::providers::faux` | 0 | 0 root-path | **First-safe** (line only; `providers` module itself stays till Step 7/10) |
| 45-50 | `pub mod codex_debug { close_websocket_sessions, ... }` | none canonical (see Table 2 #11) | 1 test line (codex :177) | 0 | Step 10 gate |
| 51 | `pub use providers::simple_options::{default_request_max_tokens, effective_request_max_tokens}` | `phoenix_ai_providers::providers::simple_options::{...}` | 0 | 0 | **First-safe** |
| 53-55 | `pub use stream::{complete, complete_canonical, complete_simple, stream, stream_canonical, stream_simple}` | local `stream.rs` facade; canonical `stream_canonical` still wraps legacy producer | integration tests (`stream`, `complete_simple` only) | 0 root-path | Step 10 gate with facade deletion |
| 58-60 | `pub use phoenix_provider_contracts::{cost as canonical_cost, events as canonical_events, usage_marker as canonical_usage_marker}` | contracts directly | `canonical_cost`: registry :6. `canonical_events`/`canonical_usage_marker`: 0 | `canonical_events`: 2 (`stream.rs:77,88`); others 0 | `canonical_usage_marker` **first-safe now** (split the block); `canonical_cost` after Step 2; `canonical_events` after rewiring `stream.rs:77,88` (Step 7) |
| 61-64 | root fns from `canonical_bridge::{event_from_canonical, ..., upgrade_stream}` | `crate::canonical_bridge::{...}` module path / contracts | 0 | 0 root-path (`stream.rs:78` uses `canonical_bridge::upgrade_stream`) | **First-safe** (root re-exports only) |
| 65-67 | root fns from `oauth_token_bridge::{validate_token_response, TokenFieldError, TokenFieldOptions, ValidatedTokenFields}` | `phoenix_ai_types::oauth_token_fields::{...}` (the module at `oauth_token_bridge.rs:8-10` is itself only this re-export) | 0 | 0 | **First-safe** |
| 69-76 | root fns/types from `utils::{json_parse, overflow, stream_failure}` (`parse_json_with_repair`, `is_context_overflow`, `classify_stream_failure`, `ProviderError`, …) | `phoenix_ai_utils::utils::{...}` | 0 | 0 root-path | **First-safe** |

**First safe shim removal (zero external + zero internal-root dependents):**
lines 14, 24, 41, 42, 43, 51, 52, 61-64, 65-67, 69-76, the
`canonical_usage_marker` arm of 58-60 — plus 13+81-84, 16, 17-after-Step-3,
58-60 `canonical_cost` after Step 2 — conditional on †parity-test lines
13-17/19-20 in Table 2 being rewritten (Step 5) first if that test has landed.

## Table 4 — `phoenix-ai-providers/src/lib.rs` shims

External here = outside `phoenix-ai-providers` (agent-ai is the only
consumer). Internal = `crate::<path>` lines inside ai-providers (`rg` count).

| lib.rs line | Shim | Underlying home | External dependents | Internal | Verdict |
|---|---|---|---|---|---|
| 4-6 | `pub use phoenix_ai_types::{cache_pricing, env_api_keys, event_stream, models, models_generated, types}` | `phoenix_ai_types::{...}` (agent-ai already imports ai-types directly, bypassing these) | **0** | Heavy: `types` 241 lines/40 files, `event_stream` 33/22, `models` 17/15, `env_api_keys` 11/11, `cache_pricing` 2/2, `models_generated` 1/1 | Zero-external but **not first-removable**: every `crate::types::` etc. breaks. Rewiring internally is pure churn if the crate is being deleted — let it die with the crate (Step 12). Only rewire if Step 10 ports providers in place |
| 7 | `pub use phoenix_ai_utils::{utils_inner, utils_inner as utils}` | `phoenix_ai_utils::utils_inner` | **0** | `crate::utils_inner::` 131 lines/30 files; `crate::utils::` 1 line | As above — die with crate |
| 9 | `pub mod providers` | ports to formats/model-providers (blocked) | 1 (agent-ai `lib.rs:21`) | 142 lines/36 files (`crate::providers::`) | Step 10 gate; external edge dies in Step 11 |
| 10 | `pub mod registry` | old trait home; final = contracts `Provider` (incompatible) | 1 (agent-ai `registry.rs:3` wildcard) | 13 lines/12 files | Step 10 gate |
| 11 | `pub mod stream` | agent-ai-local copies exist (`stream.rs:12,14` import `clamp_output_budget`, `estimated_input_tokens`) | 2 lines (agent-ai `stream.rs:12,14`) | 1 line (`crate::stream::`) | Dies with agent-ai facade (Steps 10-11) |

**Conclusion for ai-providers:** no shim in its `lib.rs` is a standalone
first deletion — the module re-exports (4-7) are load-bearing internally,
and the real modules (9-11) are load-bearing for agent-ai. Delete the crate
whole in Step 12 after Steps 10-11 cut its only external edges.

## Exact deletion order

Verify after every step: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p <crate> -j 1`
(crate in parentheses). Do not batch steps across a gate.

- **Step 0 — Baseline (no change).** Re-run the `rg` inventories in this doc
  and confirm counts (23 external code lines, 3 manifest edges). If †parity
  test has landed by execution time, Table 2 † rows become HEAD rows.
- **Step 1 — Drop the unused dep.** Remove
  `phoenix-model-providers/Cargo.toml:25` (`phoenix-agent-ai.workspace = true`).
  Zero `phoenix_agent_ai::` references exist in that crate. Verify
  (phoenix-model-providers). *This is the first safe deletion.*
- **Step 2 — Cost transport.** `phoenix-models/src/registry.rs:6` →
  `phoenix_provider_contracts::cost::{...}`; add contracts as a main
  dependency of phoenix-models. Then delete `canonical_cost` arm of
  agent-ai `lib.rs:58-60`. Verify (phoenix-models, then phoenix-agent-ai).
- **Step 3 — Generated catalogue transport.** `transports.rs:238,240` →
  `phoenix_ai_types::models_generated::{get_providers, get_models}`; add
  ai-types dep (or root workspace-deps entry). Then delete agent-ai
  `lib.rs:17`. Verify (phoenix-models, then phoenix-agent-ai).
- **Step 4 — Test-helper zero cost.** `pinning.rs:106` → inline agent-types
  `ModelCost` zero (or ai-types after Step 3). Verify (phoenix-models).
- **Step 5 — †Parity-test rewrites (only if landed).** Table 2 rows 13-20 →
  ai-types/contracts direct imports (TLS row 21 waits for Step 8). Verify
  (phoenix-models).
- **Step 6 — First-safe agent-ai shims.** Delete the Table 3 first-safe set:
  `lib.rs` lines 14, 24, 41, 42, 43, 51, 52, 61-64, 65-67, 69-76,
  `canonical_usage_marker` arm of 58-60, and (post-Step-5) 13 + 81-84 and
  16. Verify (phoenix-agent-ai).
- **Step 7 — Zero-external shims with internal dependents.** Rewire internal
  `crate::` paths to underlying crates, then delete the pub uses:
  `crate::event_stream` (`canonical_bridge.rs:12,466,624`, `stream.rs:19`) →
  `phoenix_ai_types::event_stream`; `crate::types` (25 lines) →
  `phoenix_ai_types::types`; `crate::utils_inner::ProviderError`
  (`stream.rs:22`) → `phoenix_ai_utils::utils_inner::...`;
  `crate::canonical_events` (`stream.rs:77,88`) →
  `phoenix_provider_contracts::events`; `crate::providers` (lib :46,
  differential test :3) → `phoenix_ai_providers::providers`. Delete
  `lib.rs` lines 15, 21, 28, 35/`registry.rs` shim module (after
  `stream.rs:20,24` rewire to `phoenix_ai_providers::registry`), 18
  (`types`, after Steps 4/5/10-external fixes). Verify (phoenix-agent-ai).
- **Step 8 — TLS gate (BLOCKER, decision required).** Interim exact-object
  transport: `fetch.rs:70`, `custom_ca_native_once.rs:21`, †parity `:547` →
  `phoenix_ai_utils::utils_inner::tls::http_client_builder()` (+ ai-utils dep
  for phoenix-models). This unblocks Step 9 with zero behaviour change.
  Final `ApiClient` transport is blocked — see TLS blocker; requires a
  decision + visibility change in phoenix-model-providers. Verify
  (phoenix-models).
- **Step 9 — Cut phoenix-models → agent-ai.** After Steps 2,3,4,(5),8:
  remove `phoenix-models/Cargo.toml:28`. Verify (phoenix-models). At this
  point **no production code** depends on either old crate.
- **Step 10 — Provider/payload gate (BLOCKER).** Disposition the old
  provider implementations and everything that exercises them:
  ai-providers `providers/*` + `registry.rs` old trait + ai-providers
  `stream.rs`; agent-ai `stream.rs` facade (lib :53-55), `codex_debug`
  (lib :45-50), differential test (`phoenix_inference_differential_test.rs`
  + `tests/integration/phoenix-agent-ai/differential/run.sh:44`);
  integration tests `opencode_session.rs`, `codex_extra_ca.rs`. Options per
  provider: port to `phoenix-provider-formats` payload builders behind the
  contracts `Provider` trait (needs Tier-2 wiremock parity first, parity
  doc proposed test 8), or formally delete as dead duplicate with the
  parity fixtures as the safety pin. No mechanical transport exists —
  see payload blocker. Verify (phoenix-agent-ai, phoenix-ai-providers)
  after each provider disposition.
- **Step 11 — Delete phoenix-agent-ai.** Remove any remaining lib shims
  (`models_generated`/`types`/`utils` lines if not already gone, stream
  re-exports, `codex_debug`), delete the crate directory, root member
  `Cargo.toml:144`, workspace dep `:345`. Update non-code references in the
  same change (see sweep below). Verify (phoenix-models,
  phoenix-model-providers — both must check with no agent-ai in graph).
- **Step 12 — Delete phoenix-ai-providers.** Its only external edges were
  agent-ai's (gone in Step 11). Delete crate directory + root member
  `Cargo.toml:48` (its `lib.rs:4-7` shims die with it — no shim-first step).
  Update agent-evals references (sweep below). Verify (`cargo check -p
  phoenix-models -j 1` and the workspace member list parses —
  `cargo metadata` is a cargo command: controller runs it after unlock).

### Non-code references to update on deletion day (Steps 11-12)

`rg phoenix-agent-ai|phoenix-ai-providers` (excluding docs narrative):
`crates/OWNERS.toml:31` (`shadows`), `:299-304` (crate entry);
`crates/kernel/phoenix-arch-tests/shared-vocabulary.toml` (8 hits),
`no_panics_baseline.toml:323-380` (per-file baselines for deleted files),
`baselines/g7-concern-owners.json:76`, `baselines/g4-unused-workspace-deps.json:10,158`;
`tests/agent-evals/harness/tools-providers.inventory.mjs:147,151` and
`tests/agent-evals/cases/providers/PROV-001..006*.json` (`reference_solution`
paths into ai-providers); `config/providers.toml:2286` (comment);
`Cargo.lock` (regenerated by cargo — controller, after unlock; current
dependents at `:8428` phoenix-model-providers and `:8475` phoenix-models,
both dropped by Steps 1/9).

## Blockers (precise)

### B1. TLS builder divergence — `fetch.rs:70` (production), `custom_ca:21`, †parity `:547`

Old builder (canonical impl `phoenix-ai-utils/src/utils_inner/tls.rs:42-49`,
reached via agent-ai `lib.rs:27`):
`reqwest::Client::builder().tls_certs_only(roots)` where roots =
`rustls_native_certs::load_native_certs()` (`:6-15`) + optional
`NODE_EXTRA_CA_CERTS` PEM bundle (`:17-40`). Both are `LazyLock` process
globals, read **once per process** (env must be set before first use).
No builder timeouts; caller adds per-request timeout + `Policy::none`
(`fetch.rs:70-72,90`).

New builder (`phoenix-model-providers/src/providers/api_client.rs`):
`http_client_builder` is **`pub(crate)`** (`:312`) — phoenix-models cannot
call it; only the built-client `http_client` (`:308-310`) is public, and a
built client cannot receive `.redirect(Policy::none())` afterwards.
Semantics differ on every axis: reqwest **default** roots **plus additive**
`add_root_certificate` CAs and optional client `Identity` (`configure_tls`
`:381-410`), vs old `tls_certs_only` **restrictive** replacement;
`client_builder` bakes connect 30 s / read timeout (`:302-306`, defaults
600 s at `:19-20`) vs old none; custom-TLS without `rustls-tls`/`native-tls`
feature is a hard error (`:399-410`) vs old unconditional. Root-store
contents are not introspectable via reqwest, so parity can only be
handshake-tested with runtime-generated CAs (`rcgen` dev-dep exists).

Exact-object interim (Step 8) preserves behaviour bit-for-bit because it is
the same function. The `ApiClient` move is a **semantic decision** (which
root model does the catalog fetcher keep? what happens to
`NODE_EXTRA_CA_CERTS` support and to `custom_ca_native_once`'s
read-once assertion?), not a transport.

### B2. Payload-builder / provider-trait incompatibility — ai-providers `providers/*`, agent-ai facade

Old trait (`phoenix-ai-providers/src/registry.rs:7-23`):
`Provider::stream(&self, model: &Model, context: &Context, options: Option<&StreamOptions>) -> AssistantMessageEventStream`
(sync fn; ai-types `Model`/`Context` graph; legacy 12-kind events).
New trait (`phoenix-provider-contracts/src/base.rs:465-482`):
`async fn stream(&self, model_config: &ModelConfig, system: &str, messages: &[Message], tools: &[Tool]) -> Result<MessageStream, ProviderError>`
(contracts types; `rmcp::Tool`). Every signature element differs — sync vs
async, return type, and the whole input graph (`Context{system_prompt,
messages, tools}` fused vs split args).

Payload builders likewise: old are `pub(crate)` with old types
(`anthropic/params.rs:12 build_params`, `openai_completions/params.rs:14,304
build_params/build_headers`, `convert.rs:27 convert_messages(&Model,
&Context, &ResolvedCompat)`, `google_shared.rs:148`, `bedrock/convert.rs:163`);
new are pub in `phoenix-provider-formats` with new types
(`formats/openai.rs:1588,1611,1635`, `anthropic.rs:868,887`, `google.rs:709,718`
`create_request*`). There is no shared input type to adapt at the call site,
and no external import line to rewrite — the cost is a per-provider port
(15+ providers) or a formal dead-code deletion, gated on Tier-2 wiremock
parity (parity doc S9 / proposed test 8). Sub-blocker: Codex websocket
session handling (`codex_debug`, Table 2 #11) has no canonical counterpart
at all (`rg` = 0 in new stack).

## Explicit non-actions

No Rust code, plans, or config edited. No cargo run (shared lock;
`provider-parity.md` cost-unification claim relied on as-is). No commit.
`Cargo.lock` will drop `phoenix-agent-ai` at `:6396` and
`phoenix-ai-providers` at `:6538` only when the controller's cargo commands
run Steps 1/9/11/12.
