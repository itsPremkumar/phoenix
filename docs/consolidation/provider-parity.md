# Provider parity fixture inventory (Task 4.1, fixture portion)

Date: 2026-12-05. Scope: inventory only — no provider runtime code was
changed and no cargo command was run (cargo lock in use). Sources read:
`crates/plugins/models/phoenix-models`,
`crates/plugins/models/phoenix-model-providers`, the old stack in
`crates/plugins/agents/phoenix-agent-ai` /
`crates/plugins/agents/phoenix-ai-providers` /
`crates/plugins/agents/phoenix-ai-types` /
`crates/plugins/agents/phoenix-ai-utils`, and the canonical homes in
`crates/contracts/phoenix-provider-contracts` (cost) and
`crates/contracts/phoenix-provider-formats` (payload builders).

Fixture files created (synthetic, non-secret; see
`crates/plugins/models/phoenix-models/tests/fixtures/provider-parity/README.md`):

| File | Kind |
|---|---|
| `catalog-v1-pinning.json` | RAW `schemaVersion: 1` catalog payload |
| `catalog-v1-pinning.templates.json` | helper input + expected ids/headers |
| `cost-golden-vectors.json` | cases with expected breakdown / registry / anthropic-cache / reported-cost values |
| `catalog-fetch-cases.json` | loopback-server cases (request, scripted response, expected outcome/headers) |
| `generated-catalog.json` | RAW generated-shape payload for `models_from_generated_json` |
| `provider-overlay.json` | RAW overlay JSON string for `parse_provider_overlay` |

All JSON files were validated with `node` JSON.parse and all cost
expectations recomputed in node (IEEE-754 doubles) during this inventory.
At inventory time no test was executed; equality claims below were
code-reading claims. Update (2026-12-10):
`crates/plugins/models/phoenix-models/tests/provider_parity.rs` now implements
the 8 proposed tests against these fixtures — test execution was not verified
in the documentation pass (no cargo run).

## Verified current-state facts (change what "parity" means today)

1. **Cost is already one implementation.** `phoenix_agent_ai::canonical_cost`
   is a re-export of `phoenix_provider_contracts::cost`
   (grouped re-export `cost as canonical_cost`,
   `crates/plugins/agents/phoenix-agent-ai/src/lib.rs:65-67`), and
   `phoenix-ai-types::models::calculate_cost_values`
   (`crates/plugins/agents/phoenix-ai-types/src/models.rs:26`) delegates to the
   same `CostMath`.
   So S1 parity is an identity pin against regression during Task 4.2,
   not a comparison of two independent engines.
2. **The model catalog imported the old stack at exactly the four sites the
   plan lists.** Two have since moved to canonical imports: cost
   (`registry.rs:5` now imports `phoenix_provider_contracts::cost` directly)
   and `zero_model_cost` (`model_catalog/pinning.rs:106` now calls
   `phoenix_ai_types::types::zero_model_cost()`, test helper only). Two
   old-stack sites remain: the TLS client (`model_catalog/fetch.rs:70`,
   unchanged) and the generated catalogue, now imported from
   `phoenix_ai_types::models_generated` (`model_catalog/transports.rs:238-240`).
3. **There is no wired new-stack equivalent yet for the catalog fetcher.**
   `CatalogFetcher::client()` builds from the old TLS builder today
   (`fetch.rs:68-75`); the new `ApiClient` builder is the Task 4.3 target.
   The fetch fixture therefore pins today's behaviour as a golden that
   Task 4.3 must keep passing unchanged.
4. **Old and new provider payload builders have different public
   traits and input types** (S8) — there is no shared `request()` helper
   to compare today (plan Task 4.1 step 3 wrappers do not exist yet).

## Surface inventory

### S1 — Cost breakdown (old wrapper vs canonical engine)

| | |
|---|---|
| Old path | `phoenix_agent_ai::models::calculate_cost_values` — `crates/plugins/agents/phoenix-ai-types/src/models.rs:26-60` (re-exported at `phoenix-agent-ai/src/lib.rs:16`); old call site `crates/plugins/agents/phoenix-ai-providers/src/providers/openai_completions/convert.rs:13` already imports `canonical_cost` |
| New path | `phoenix_provider_contracts::cost::{calculate_cost_values, CostMath::breakdown}` — `crates/contracts/phoenix-provider-contracts/src/cost.rs:118-136, 202-208` |
| Fixture | `cost-golden-vectors.json` → `cases[]` (`expected_breakdown`) |
| Redaction | Rates/token counts only; no provider names imply real prices — values copied from existing tests at `cost.rs:437-475, 594-654` |
| Acceptance assertion | For every case: old breakdown == new breakdown == `expected_breakdown`, field-wise within 1e-9 (exact equality also holds for the in-test legacy expressions per the existing corpus at `cost.rs:662-702`; prefer exact-vs-legacy-expression inside the test, 1e-9 vs fixture decimals) |

### S2 — Registry `estimate_cost` (fresh/cached split, cache-write ignored)

| | |
|---|---|
| Old path (at inventory) | `ModelRegistry::estimate_cost` — `crates/plugins/models/phoenix-models/src/registry.rs:250-275`, then importing `phoenix_agent_ai::canonical_cost` at `registry.rs:6`; now imports `phoenix_provider_contracts::cost` directly (`registry.rs:5`) |
| New path (Task 4.2 target) | same function importing `phoenix_provider_contracts::cost` directly; direct engine `CostMath::core_total/estimate_cost` — `cost.rs:138-153`. Note the separate `phoenix_core::Pricing::estimate` at `crates/kernel/phoenix-core/src/model.rs:82-94` uses the opposite operation grouping `(tokens/1e6)*rate` vs `CostMath::per_million` `rate/1e6*tokens` (`cost.rs:109-113`) — tolerance, not bitwise, across those two wrappers |
| Fixture | `cost-golden-vectors.json` → `cases[].expected_registry_estimate` |
| Redaction | as S1 |
| Acceptance assertion | Helper builds pricing `Pricing{input_per_million: rates.input, output_per_million: rates.output, cached_input_per_million: Some(rates.cache_read)}` and `Usage{input_tokens: tokens.input, cached_input_tokens: Some(tokens.cache_read), output_tokens: tokens.output}` (field names per `registry.rs:257-270`), then `estimate_cost == expected_registry_estimate` within 1e-9. Semantics pinned: fresh = `input.saturating_sub(cached)` (`registry.rs:258`), cache-write always passed as 0 (`registry.rs:266,272`), unusable pricing (zero input+output per `phoenix-core/src/model.rs:74-80`) → `None` — hence `cache-write-override` and `free-model` expect `null` even though their breakdowns are non-zero/zero |

### S3 — Anthropic cache pricing + reported (BYOK/OpenRouter) cost helpers

| | |
|---|---|
| Old path | re-exported at `phoenix-agent-ai/src/lib.rs:81-84` (`cache_pricing::{get_anthropic_cache_costs, get_anthropic_cache_write_cost, has_standard_anthropic_cache_pricing}`) |
| New path | `crates/contracts/phoenix-provider-contracts/src/cost.rs:232-285` (anthropic helpers), `cost.rs:292-312` (`reported_cost`), `cost.rs:332-384` (`scale_to_reported_cost`) |
| Fixture | `cost-golden-vectors.json` → `anthropic_cache_cases[]`, `reported_cost_cases[]` (values from existing tests `cost.rs:477-562`) |
| Redaction | synthetic token counts and usage JSON only; no real provider usage payloads |
| Acceptance assertion | `get_anthropic_cache_write_cost(10, "5m", blend)` == 18.125; no-creation fallback == 12.5 (10 × 1.25); `get_anthropic_cache_costs(10, "1h")` == (1.0, 20.0); `reported_cost` — plain 0.07 kept, 0.0 → `None`, BYOK with upstream → upstream+fee = 0.203, BYOK without upstream → `None` (`cost.rs:300-309` returns the upstream mapping only) |

### S4 — Model-catalog fetch transport (request shape + status handling)

| | |
|---|---|
| Old path (only path today) | `CatalogFetcher::{client, fetch, fetch_with}` — `crates/plugins/models/phoenix-models/src/model_catalog/fetch.rs:68-153`: client = `phoenix_agent_ai::utils::tls::http_client_builder()` + redirect `Policy::none()` (`fetch.rs:70-72`); request = GET + per-request timeout (`:90`) + `accept: application/json` (`:91`) + `cache-control: no-cache` (`:92`) + caller extra headers (`:93-95`) + optional `if-none-match` (`:96-98`); response = 304 → `NotModified` (`:106-107`), any other 3xx → `Transport "Catalog request refused a redirect"` (`:109-112`), non-2xx → `Status` (`:114-115`), `Content-Length` pre-check (`:117-128`) and streamed byte cap (`:139-143`) → `Transport "Catalog is too large"`, ETag returned on Fresh (`:145-152`). Production caller `cache.rs:231-233` passes stored etag + refresh headers. Frozen URLs `fetch.rs:6-10` already pinned by the existing test at `fetch.rs:167-177` — no fixture needed for those constants |
| New path (Task 4.3 target) | `ApiClient::http_client_builder/http_client` — `crates/plugins/models/phoenix-model-providers/src/providers/api_client.rs:308-321` (see S7 for visibility limits); the fetcher must keep its per-request timeout, headers, `Policy::none`, and status handling after the builder swap |
| Fixture | `catalog-fetch-cases.json` (6 cases: fresh+ETag, 304, extra headers, redirect refused, 500, oversized) |
| Redaction | Loopback server only (`127.0.0.1`, wiremock is already a dev-dependency at `phoenix-models/Cargo.toml:73`). Extra headers are synthetic (`x-parity-fixture`). Never add `Authorization` to `extra_headers`; if a future case needs auth, assert header *name* presence and redact the value before any snapshot/print |
| Acceptance assertion | Per case: outcome kind and (for errors) message/status equal the fixture; server saw exactly `request_count` requests (redirect case == 1 proves `Policy::none` survived); received headers include every `expected.request_headers` entry (header names case-insensitive); Fresh body bytes == bytes of `body_file` and returned etag == fixture etag. Caveat for the controller: `CatalogFetcher` has no `no_proxy()` call, so a stray `HTTP_PROXY` env could route loopback traffic — clear proxy env in the test setup if the run environment sets one |

### S5 — Catalog v1 parse + transport pinning (headers from templates only)

| | |
|---|---|
| Old path | Compiled catalogue supply: `compiled_models()` — `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:236-247`, built from `phoenix_ai_types::models_generated::{get_providers, get_models}` (`transports.rs:238-240`; canonical impl `crates/plugins/agents/phoenix-ai-types/src/models_generated.rs` — at inventory time this import was the old-stack `phoenix_agent_ai::models_generated`). `zero_model_cost` old impl: `crates/plugins/agents/phoenix-ai-types/src/types.rs:160-167` |
| New/current path | `parse_model_catalog` — `crates/plugins/models/phoenix-models/src/model_catalog/schema.rs:62-114` (`deny_unknown_fields` at `:25`, entry validation `:147-178`, duplicate `(provider,id)` rejected even in SkipInvalid `:99-104`); `PinnedTemplates::{from_compiled, from_models}` — `model_catalog/pinning.rs:14-38`; `parse_provider_model_catalog` / `pin_catalog_models` — `pinning.rs:41-79` (drops `phoenix-inference` at `:55-57`, drops unknown `(provider,api,baseUrl)` tuples at `:63-65`, exact-template headers win over transport headers at `:70-72`, empty result is an error at `:75-77`). `load_runtime_models_from_path` legacy-envelope branch delegates here too (`transports.rs:99-104`), so the same fixture covers that entry point |
| Fixture | `catalog-v1-pinning.json` (RAW) + `catalog-v1-pinning.templates.json` (helper input). Entry design derived from the existing tests at `pinning.rs:148-220` and `schema.rs:254-264`, with synthetic ids/domains |
| Redaction | Templates carry only a synthetic `User-Agent`; catalog entries must never carry headers (fixture's `evil-parity` entry proves the drop). No auth/cookie headers anywhere |
| Acceptance assertion | (a) Plain `parse_model_catalog(payload, SkipInvalid)` ids == `expected_plain_parse_ids` (evil entry dropped by `deny_unknown_fields`). (b) `parse_provider_model_catalog(payload, templates)` — templates built by a helper mirroring `pinning.rs:92-131` but reading id/provider/api/baseUrl/headers from the templates fixture and `cost: zero_model_cost()` — yields exactly `expected_pinned`: ids `[known-parity, exact-parity]` in input order, `known-parity` headers = transport template, `exact-parity` headers = exact template (`parity-exact/2`). (c) `transports::compiled_transport_tuples()` (`transports.rs:250-274`) relational invariant on the real compiled catalogue: no tuple has provider `phoenix-inference`, no duplicate tuples, every tuple's `(provider,api,baseUrl)` occurs in `compiled_models()`. Do **not** assert provider/model counts here — the count snapshot (32/152/110) belongs to the existing ai-types test (`models_generated.rs:4479-4491`) and will legitimately change |

### S6 — Generated-catalog JSON adapter (`models_from_generated_json`)

| | |
|---|---|
| Old path | Compiled transport templates it borrows wire details from: `compiled_models()` `transports.rs:236-247` (see S5) |
| New/current path | `models_from_generated_json` — `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs:123-207`: requires `canonical_id`+`provider` (`:132-134`), skips `enabled:false` (`:135-137`), template preference provider+id → provider → id (`:141-145`), negative/non-finite cost dropped (`:159-161`), vision from `vision` tag or template (`:162-168`), reasoning from template or `reasoning` tag (`:178-179`), defaults `context_window/max_output_tokens` to 1 when absent (`:192-199`), empty/all-dropped → `None` (`:125-127,206`) |
| Fixture | `generated-catalog.json` (RAW; shape mirrors the existing test at `transports.rs:337-369`) |
| Redaction | Synthetic ids/prices only |
| Acceptance assertion | Result is `Some` with exactly 1 model: id `parity/model-a`, provider `parity-prov`, name `Parity Model A`, api `openai-completions` (no-template fallback `:175`), `base_url == ""` (no template `:177`), reasoning `true` (tag), input `[Text, Image]` (vision tag), cost `(1, 2, 0.1, 1.25)`, context 128000, max_tokens 16384, `max_tokens_explicit == false`, headers/compat/thinking/featured `None`. Disabled, negative-cost, and missing-provider entries absent. Proposed empty-input case (`{"models":[]}` → `None`) can be inline JSON in the test, no extra file needed |

### S7 — Declarative provider overlay parse + merge (new) vs embedded configs (fallback)

| | |
|---|---|
| Old/fallback path | `embedded_provider_configs()` (pub(crate)) — `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:190-192`; embedded catalogue entries `fixed_provider_config_entries()` `:194-196` |
| New path | `parse_provider_overlay` `declarative.rs:210-232` (both full-config and TOML-record shapes documented `:198-209`), TOML fallback `provider_from_toml_record` `:234-297` (unknown wire → `ProviderEngine::OpenAI` `:249`, `timeout_ms/1000` `:274-277`, `auth_type:"none"` → `requires_auth:false` `:279-282`), `merge_provider_overlays` `:302-315` (replace-by-id in place, append new, order preserved), loader `fixed_provider_configs_with_overlay` `:322-343` (invalid/empty overlay → legacy base) |
| Fixture | `provider-overlay.json` (RAW string input; shape from the existing test helper at `declarative.rs:930-942`) |
| Redaction | `api_key_env` is an env-var **name** only, never a value (`declarative.rs:209`); fixture has no `env_vars`, so `resolve_config` (`:542-560`) touches no environment. Never add secret values or `env_vars` with real names to this fixture |
| Acceptance assertion | `parse_provider_overlay(file)` → 2 configs: [0] id `parity-prov`, engine `OpenAI`, `api_key_env == "PARITY_PROVIDER_API_KEY"`, `timeout_seconds == Some(120)`, `requires_auth == true`, `preserves_thinking == true` (`should_preserve_thinking_by_default` `:452-454`); [1] id `parity-local`, engine `OpenAI` (unknown-wire fallback), `timeout_seconds == Some(1)` (1500 ms integer division), `requires_auth == false`. Merge assertion without touching the embedded catalogue: parse a one-entry base overlay inline, merge this fixture over it, assert replaced-in-place vs appended ids and order. Old-vs-new equality here is at the `(id, engine, base_url)` level only — the shapes deliberately differ, so do not assert struct equality against `models_generated` entries |

### S8 — TLS client builder configuration (partially testable — see blocked)

| | |
|---|---|
| Old path | `phoenix_agent_ai::utils::tls::http_client_builder()` — re-export chain `phoenix-agent-ai/src/lib.rs:27` → `crates/plugins/agents/phoenix-ai-utils/src/utils_inner/tls.rs:42-49`: `reqwest::Client::builder().tls_certs_only(roots)` where roots = native certs (`tls.rs:6-15`) + optional `NODE_EXTRA_CA_CERTS` PEM bundle (`tls.rs:17-40`, `LazyLock`, read once per process). No timeouts on the builder; callers add their own (fetch adds per-request timeout + `Policy::none`). WebSocket sibling `websocket_connector()` `tls.rs:51-65` |
| New path | `ApiClient::{http_client_builder, http_client, client_builder}` — `crates/plugins/models/phoenix-model-providers/src/providers/api_client.rs:302-321`: connect timeout 30 s (`:20,304`), read timeout = argument (600 s default via `DEFAULT_PROVIDER_TIMEOUT_SECS` `:19,316`); `configure_tls` `:381-410` layers optional client identity (`Identity::from_pem/pkcs8`, `:96-123`) and **additive** `add_root_certificate` CA certs (`:391-394`) over reqwest defaults, and errors when TLS is configured but neither `rustls-tls` nor `native-tls` feature is compiled (`:399-410`). Used today by live websocket transport at `live_transport_websocket.rs:31-38` (+ `http1_only`, `Policy::none`) |
| Fixture | **None created** — no code consumes a JSON TLS fixture; see proposed tests below |
| Redaction | Never commit PEM keys/certs to fixtures (the synthetic test keys already embedded in `api_client.rs:647-711` tests must not be copied into fixture files). If a handshake test is added later, generate ephemeral certs at runtime via the existing `rcgen` dev-dependency (`phoenix-models/Cargo.toml:75`) |
| Acceptance assertion | Testable now from an integration test: (a) old builder `.build()` succeeds; (b) `ApiClient::http_client(None)` and `http_client(Some(&TlsConfig::default()))` succeed (public API at `api_client.rs:308-310`; `TlsConfig` at `:64-93`). Known **real divergences to record, not assert away**: old = `tls_certs_only(native+extra)`, no builder timeouts; new = reqwest default roots **plus** optional additive CAs/identity, connect 30 s / read 600 s on the `http_client` path. Root-store contents are not introspectable through reqwest's `ClientBuilder` (no getters), so handshake-level parity is blocked (below). Note `phoenix-models` always enables `rustls-tls` on `phoenix-model-providers` (`phoenix-models/Cargo.toml:19`), so the no-feature error branch is only reachable in unit tests inside `phoenix-model-providers` |

### S9 — Provider payload builders (OpenAI-compat / Anthropic / Google) — Tier-2, blocked

| | |
|---|---|
| Old paths | Anthropic `build_params` (pub(crate)) — `crates/plugins/agents/phoenix-ai-providers/src/providers/anthropic/params.rs:12-18`; OpenAI completions `build_params`/`build_headers` (pub(crate)) — `.../openai_completions/params.rs:14-21, 304`, `convert_messages` `convert.rs:27`; Google `convert_messages` (pub) — `.../google_shared.rs:148`; Bedrock `convert_messages` (pub) — `.../bedrock/convert.rs:163`. Old trait `Provider::stream(model, context, options)` — `crates/plugins/agents/phoenix-ai-providers/src/registry.rs:7-23` |
| New paths | Payload homes are pub in `crates/contracts/phoenix-provider-formats/src/formats/{openai.rs:1588,1611,1635; anthropic.rs:868,887; google.rs:709,718}`, re-exported via `phoenix-provider-types` (`crates/plugins/models/phoenix-model-providers/src/providers/mod.rs:15-18`); call sites `openai.rs:824`, `anthropic.rs:148`, `google.rs:158` in phoenix-model-providers, behind private wrappers `build_request_for_model`/`build_request` (`openai_compatible.rs:54-80, 154-171`). New trait `Provider::stream(model_config, system, messages, tools)` — `crates/contracts/phoenix-provider-contracts/src/base.rs:465-482`. Transport-level request assembly (URL join incl. `/api` dedup `api_client.rs:505-532`, auth header injection `api_client.rs:616-626`, model headers `:549-559`) sits behind private `send_request` (`api_client.rs:599-629`), exercised today only by in-crate tests (`api_client.rs:1052-1140`) |
| Fixture | **None created, deliberately.** A JSON input cannot be fed to both stacks: old builders are pub(crate) in another crate and take `Model`/`Context` (ai-types), new builders take `ModelConfig`/`Message`/`rmcp::Tool` (provider-types). A shared expected-payload fixture would have to invent compat resolutions (e.g. `max_tokens` vs `max_completion_tokens`, `openai_completions/params.rs:52-58`) that cannot be verified without running cargo |
| Redaction | Capture-based tests must use a synthetic sentinel token (existing in-crate tests use `"test-token"`, `api_client.rs:1119`) and replace `Authorization` values with `<redacted>` before comparing/logging; never send captured requests anywhere |
| Acceptance assertion | Deferred to the proposed Tier-2 tests below; no equality is claimed in this inventory |

## Visibility from a `phoenix-models` integration test (controller checklist)

Reachable today without Cargo changes:

- `phoenix_models::model_catalog::{fetch::CatalogFetcher, schema::parse_model_catalog, pinning::{PinnedTemplates, parse_provider_model_catalog, pin_catalog_models}, transports::{models_from_generated_json, load_runtime_models_from_path, compiled_models, compiled_transport_tuples}}` — all pub modules (`model_catalog/mod.rs:1-9`).
- `phoenix_models::ModelRegistry::estimate_cost` (`registry.rs:250`, re-export `lib.rs:56`).
- `phoenix_agent_ai::{canonical_cost, models::calculate_cost_values, types::{Model, Usage, zero_model_cost}}` (main dependency, `phoenix-models/Cargo.toml:28`; re-exports at `phoenix-agent-ai/src/lib.rs:16-18,58-60`).
- `phoenix_models::providers::{api_client::ApiClient, declarative::{parse_provider_overlay, merge_provider_overlays}}` (re-export `phoenix-models/src/lib.rs:19`; public items at `api_client.rs:308`, `declarative.rs:210,302`). Note examples under `phoenix-models/examples/` already use main dependencies, so integration tests following that pattern compile against them — verify on first run.

Not reachable — controller actions required:

1. **`phoenix_provider_contracts::*` is now a direct dependency of
   `phoenix-models`** (`crates/plugins/models/phoenix-models/Cargo.toml:35`,
   main dependencies). The dev-only dependency proposed at inventory time is
   superseded; "new path" cost calls no longer need the
   `phoenix_agent_ai::canonical_cost` re-export.
2. **`ApiClient::http_client_builder` is `pub(crate)`**
   (`api_client.rs:312`) and `client_builder`/`configure_tls`/`send_request`/
   `build_url` are private. Only `ApiClient::http_client` (built client)
   is public. Builder-level TLS assertions must live as unit tests inside
   `phoenix-model-providers`, or the controller widens visibility as part
   of Task 4.3 proper (out of scope for the fixture task).
3. **Old payload builders are pub(crate)** in `phoenix-ai-providers`
   (S9). Cross-crate comparisons need either in-crate `#[cfg(test)]`
   wrapper helpers in each stack (plan Task 4.1 step 3), or public-trait
   capture tests over wiremock. Do not widen old-stack visibility just
   for this fixture task without a plan decision.
4. **`embedded_provider_configs` is pub(crate)** (`declarative.rs:190`);
   S7 merge assertions should use parsed overlays as the base list
   instead of the embedded catalogue.

## Exact proposed tests for the controller (after cargo unlock) — since implemented

New file (implemented with 8 tests: `cost_breakdown_matches_between_stacks` :59,
`anthropic_cache_and_reported_cost_match_between_stacks` :183,
`registry_estimate_cost_matches_golden_vectors` :279,
`catalog_v1_parse_and_pinning_match_fixture` :327,
`generated_catalog_adapter_matches_fixture` :463,
`provider_overlay_parses_and_merges` :523, `tls_builders_construct_clients` :579,
`catalog_fetch_matches_loopback_cases` :653):
`crates/plugins/models/phoenix-models/tests/provider_parity.rs`
(plan Task 4.1). Shared skeleton (helpers are the controller's to write;
construction patterns are cited, not invented):

```rust
// Fixture loading: read from env!("CARGO_MANIFEST_DIR") +
// "/tests/fixtures/provider-parity/<file>" with std::fs + serde_json
// (serde_json and tokio are available: main dep Cargo.toml:53, dev-dep :77).
// Tolerance helper: fn assert_close(a: f64, b: f64, ctx: &str) // 1e-9 abs
```

1. `cost_breakdown_matches_between_stacks` (S1+S3)
   - For each `cases[]` in `cost-golden-vectors.json`: build old
     `Model`/`Usage`/`CostOverrides` following the literal pattern in
     `crates/plugins/agents/phoenix-ai-types/src/models.rs:68-120`
     (rates → `Model.cost`, tokens → `Usage{input,output,cache_read,cache_write}`),
     call `phoenix_agent_ai::models::calculate_cost_values`.
   - Call new `phoenix_provider_contracts::cost::calculate_cost_values(rates, tokens, overrides)`
     (after dev-dep item 1 above) and `CostMath::breakdown`.
   - Assert all three == `expected_breakdown` (exact vs legacy expression
     recomputed in-test as in `cost.rs:656-702`; 1e-9 vs fixture).
   - Anthropic/reported: same fixture arrays against
     `phoenix_provider_contracts::cost::{get_anthropic_cache_costs, get_anthropic_cache_write_cost, reported_cost}`;
     old side via `phoenix_agent_ai::{get_anthropic_cache_costs, ...}` re-exports (`phoenix-agent-ai/src/lib.rs:81-84`).
2. `registry_estimate_cost_matches_golden_vectors` (S2)
   - Build a one-model `ModelRegistry` (pattern: `registry.rs:316-330` tests)
     with `ModelConfig.pricing` set from fixture rates (cache rate →
     `cached_input_per_million`), `Usage` from `phoenix_core` per
     `registry.rs:257-258`, assert `expected_registry_estimate` (incl. the
     two `null` cases). Asserting `Some` vs `None` is part of the case.
3. `catalog_v1_parse_and_pinning_match_fixture` (S5)
   - Plain parse ids == `expected_plain_parse_ids`.
   - Build `PinnedTemplates` from `catalog-v1-pinning.templates.json`
     mirroring `pinning.rs:92-131`; `parse_provider_model_catalog` →
     ids+headers == `expected_pinned`.
   - Relational tuple invariant over `compiled_transport_tuples()`
     (no counts).
4. `generated_catalog_adapter_matches_fixture` (S6)
   - `models_from_generated_json(&serde_json::from_str(file))` → the single
     expected `Model` field-by-field per S6; plus inline
     `{"models":[]}` → `None` and inline single-entry with absent
     `context_window`/`max_output_tokens` → defaults of 1 (`transports.rs:192-199`).
5. `catalog_fetch_matches_loopback_cases` (S4)
   - Async test (`#[tokio::test]`, tokio dev-dep with macros at `Cargo.toml:77`):
     for each case, mount a wiremock server (dev-dep `Cargo.toml:73`) returning
     status/headers/body (`body_file` bytes read from the fixture dir;
     for the oversized case force `Content-Length: 128` with the 128-char body),
     call `CatalogFetcher::with_limits(Duration::from_millis(timeout_ms), max_bytes)`
     `.fetch_with(&url, etag.as_deref(), &extra_headers)`.
   - Assert outcome/message/status, received headers, and request count
     (`server.received_requests()`), per S4. Clear `HTTP_PROXY`/`HTTPS_PROXY`
     for the test process if set (fetcher has no `no_proxy()`).
6. `provider_overlay_parses_and_merges` (S7)
   - `parse_provider_overlay(&fs::read_to_string("provider-overlay.json"))`
     → field assertions per S7 (engine via `ProviderEngine` equality as in
     `declarative.rs:958`).
   - Merge: base = parse of a small inline overlay (one `parity-prov` entry
     with a different base_url), merged = `merge_provider_overlays(base, parsed)`;
     assert len 2, first entry replaced in place (original position), no embedded catalogue involved.
7. `tls_builders_construct_clients` (S8, build-succeeds only)
   - `phoenix_agent_ai::utils::tls::http_client_builder().build().is_ok()`
   - `ApiClient::http_client(None).is_ok()` and
     `ApiClient::http_client(Some(&TlsConfig::default())).is_ok()`
   - `CatalogFetcher::new()` construction (existing `fetch.rs:160-165` already pins limits).
   - No root-store/timeout introspection, no network.
8. Tier-2 (separate follow-up, not in the first `provider_parity.rs`):
   `provider_payloads_match_over_wiremock` — for a minimal OpenAI-compatible
   chat (system + one user message, no tools, streaming on): drive the old
   public trait (`phoenix-ai-providers/src/registry.rs:7-23` via
   `phoenix_agent_ai::registry::ProviderRegistry` or the concrete provider)
   and the new `phoenix_models::providers::openai::OpenAiProvider` against
   two wiremock servers with sentinel auth (`"test-token"`), capture request
   JSON, redact `Authorization`, and compare the canonical subset
   `{model, messages[].role/content, stream, max_tokens|max_completion_tokens}`.
   Record (do not assert away) any key differences in this document before
   deciding canonical semantics. Anthropic equivalent via
   `formats::anthropic::create_request_for_model` (`anthropic.rs:887`) vs
   old `anthropic/params.rs:12` needs an in-crate test wrapper on the old
   side (blocked item 3) — propose adding `#[cfg(test)]` helpers inside
   each crate as part of Task 4.1 step 3, then comparing outputs in-crate
   rather than through a cross-crate integration test.

Run after implementation (record exact output in the Task 4.1 commit):

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-models -j 1 provider_parity
$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-model-providers -j 1 api_client
```

## Blocked / deferred items

1. **TLS handshake parity (roots, identity, feature-gate error)** —
   blocked by `pub(crate)` builder (`api_client.rs:312`), reqwest's
   non-introspectable `ClientBuilder`, and the old builder's
   process-global `LazyLock` roots + `NODE_EXTRA_CA_CERTS` env read
   (`tls.rs:6-40`: env must be set before first use in the process, so a
   handshake test needs its own test binary/process and a runtime-generated
   CA via `rcgen`). Build-succeeds coverage is proposed test 7; the
   no-feature error branch (`api_client.rs:399-410`) belongs in an
   in-crate unit test in `phoenix-model-providers`.
2. **Provider payload parity (S9)** — blocked by pub(crate) old builders,
   private new wrappers/`send_request`, and incompatible input graphs
   (old `Model`/`Context` vs new `ModelConfig`/`Message`/`rmcp::Tool`).
   Needs Task 4.1 step-3 wrappers or wiremock capture (proposed test 8) —
   deliberately no fixture file until the capture surface is chosen.
3. **Direct `phoenix_provider_contracts` import** — needs the dev-only
   Cargo change in checklist item 1; until then S1/S3 "new path" calls go
   through the identical re-export and prove less than intended.
4. **Catalog fetch over real HTTPS** — loopback HTTP cases (S4) pin
   headers/status/redirect behaviour but cannot exercise the S8 root-store
   divergence (`tls_certs_only` vs default+additive). Record as an open
   Task 4.3 decision: which root semantics the moved builder must keep.
5. **Timeout case for `CatalogFetcher`** — a delay-server case
   (server sleeps > `with_limits` timeout) is possible via wiremock's
   delay feature but is timing-sensitive; omitted from the fixture.
   Add only if the controller accepts the flake risk, mirroring the
   stall-server pattern at `api_client.rs:944-960`.

## Known differences recorded now (do not fixture away)

- D1 (TLS): root-store restriction model and builder timeouts differ
  between old and new builders (S8). Loopback parity ≠ TLS parity.
- D2 (cost paths): registry estimate intentionally excludes cache-write
  and splits fresh/cached input; breakdown includes cache-write on total
  input. The two paths are not expected to agree with each other — only
  old-vs-new within each path (S1 vs S2).
- D3 (float grouping): `CostMath::per_million` vs `phoenix_core::Pricing::estimate`
  group the multiplication differently (S2); use exact equality only
  against the same grouping's legacy expression, 1e-9 against fixtures.
- D4 (catalogue snapshots): provider/model counts in the compiled
  catalogue (32/152/110) are content snapshots owned by the ai-types
  test, not parity invariants (S5).
- D5 (payload compat): OpenAI-completions token-field naming and cache
  fields are compat-driven on both sides (`openai_completions/params.rs:29-58`
  old; formats options new) — any Tier-2 comparison must pin the compat
  inputs explicitly or expect recorded differences (S9).
