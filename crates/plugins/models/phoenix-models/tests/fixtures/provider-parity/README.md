# Provider parity fixtures

Synthetic, non-secret inputs for the provider-parity tests
(`crates/plugins/models/phoenix-models/tests/provider_parity.rs`). See
`docs/consolidation/provider-parity.md` for the full inventory, the
old/new code path for every surface, and the exact proposed tests.

Rules for every file here:

- Synthetic only: `.example` domains (plus loopback `127.0.0.1:9` discard
  cases), `parity-*` provider/model ids, and
  round rates copied from existing in-repo test examples. No real
  endpoints, prices, API keys, tokens, or PEM material are added.
- `api_key_env` values are environment-variable *names*, never values.
- A file marked RAW is fed verbatim to one production parser. A file
  marked CASES is a test-driver description (request/response or vectors
  plus expected outcomes); only the test helper interprets the wrapper.

| File | Kind | Consumer | Notes |
|---|---|---|---|
| `catalog-v1-pinning.json` | RAW catalog payload | `parse_model_catalog` / `parse_provider_model_catalog` | 5 entries: 2 kept+pinned, 1 unknown transport, 1 `phoenix-inference`, 1 headers-carrying (dropped at parse). |
| `catalog-v1-pinning.templates.json` | CASES (helper input) | test helper builds `PinnedTemplates::from_models(...)` | Not parser input. Expected pinned ids/headers and plain-parse ids. |
| `cost-golden-vectors.json` | CASES with expected values | old `calculate_cost_values`, new `CostMath`/`calculate_cost_values`, `ModelRegistry::estimate_cost`, anthropic-cache and reported-cost helpers | Values copied from existing `phoenix-provider-contracts/src/cost.rs` tests; compare with 1e-9 tolerance. |
| `catalog-fetch-cases.json` | CASES (loopback server script) | `CatalogFetcher::with_limits` + `fetch_with` | `body_file` is served verbatim from this directory. Expected request headers/outcomes per case. |
| `generated-catalog.json` | RAW generated-shape payload | `models_from_generated_json` | 1 kept entry; disabled, negative-cost, and missing-provider entries are dropped by the adapter. |
| `provider-overlay.json` | RAW overlay JSON (string) | `parse_provider_overlay` | TOML-record shape documented at `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs:198-209`; second entry exercises unknown-wire fallback and `auth_type: "none"`. |

If a proposed test fails against these fixtures, record the difference in
`docs/consolidation/provider-parity.md` — never delete or edit a fixture
to make it pass (plan Task 4.1 step 4).
