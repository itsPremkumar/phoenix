# Plugin format migrations

Canonical rule: a
consolidated feature stays a plugin. Its ID, router, health check, tool names,
service keys and activation semantics survive; a deleted version becomes a thin
compatibility re-export. No plugin surface is removed silently.

`powershell/qa/gates/qa-plugin-format.ps1` (shim: `scripts/qa/qa-plugin-format.ps1`)
snapshots the plugin surface into `qa/plugin-format-ledger.json` and compares
it to the previous ledger.
Every removed item must have a row in the register below, otherwise the gate
fails. The row must name the replacement or alias and the removal stage.

## Schema

| Column | Required | Meaning |
|---|---|---|
| Removed item | yes | Exact plugin ID, route path, tool name, service key or health endpoint that left the source snapshot |
| Kind | yes | `plugin_id`, `route`, `tool`, `service` or `health_endpoint` |
| Replacement / alias | yes | Canonical ID, alias route or re-export that preserves the wire/API surface |
| Stage | yes | Removal stage (`S1`..`S5`, see `docs/ARCHITECTURE.md` §9) |
| Evidence | yes | Equivalence test, smoke result or route ledger reference |

Add one row per removed item. Use `->` in the Removed item cell to record an
old-to-new rename; the gate matches the left-hand side against the ledger.

## Migration register

| Removed item | Kind | Replacement / alias | Stage | Evidence |
|---|---|---|---|---|

_No migrations are registered yet. The table is intentionally empty._

## Wave 1 additive surface — `phoenix.config.models` (no removals)

The empty register above records removals only. Nothing was removed or renamed by
this change; the rows below use the same schema to register the **new** canonical
model-config plugin surface added in Wave 1. They are additive documentation and do
not change the plugin-surface ledger gate.

| Removed item | Kind | Replacement / alias | Stage | Evidence |
|---|---|---|---|---|
| `phoenix.config.models` | `plugin_id` | new canonical plugin (no removal) | S1 | `docs/ARCHITECTURE.md` §8 (plugin seam); registered additively in `qa/plugin-format-ledger.json` (`plugin_id` items for `phoenix.config.models` and `phoenix.model-config`) |
| `/api/config/models` | `route` | new GET route owned by `phoenix.config.models` | S1 | `docs/ARCHITECTURE.md` §8 route contract; no alias needed, old routes remain |
| `/api/config/models/reload` | `route` | new POST route owned by `phoenix.config.models` (supports `dry_run`) | S1 | `docs/ARCHITECTURE.md` §8 route contract; no alias needed, old routes remain |
| `phoenix.model-config` | `service` | new typed `ServiceKey<ModelConfigHandle>` | S1 | `docs/ARCHITECTURE.md` §8; registered via `context.register_service_key` (`model_config_plugin.rs:241`), gated by `services.read`; ledger carries it as a `plugin_id` item |

Ledger note (2026-12-10): the routes above are not ledger-scanned items
(Wave-2 note below); they are live via the host-mounted `canonical_router`
merged in `crates/hosts/phoenix-cli/src/server/serve.rs`.

Operator.toml migration note: `default_model`, `eval_model`, `judge_model`, budgets,
retries and per-profile caps are profile selections and move to
`<phoenix-home>/operator.toml` (tracked template
`config/operator/models.example.toml`). Model identity, limits, price and aliases stay
in `config/models.toml`; provider id, single base URL, single `api_key_env` name and
wire protocol stay in `config/providers.toml`. This note is additive: no live operator
config is modified and no plugin surface is deleted.

## Wave-2 model-config representation change (2026-11-29)

The Wave-2 rewiring of `phoenix.config.models` (real axum router contribution,
typed service key, host-mounted canonical aliases) moved the plugin's surface
out of the ledger scanner's string-form patterns. No wire surface changed: the
canonical GET/POST paths are still mounted by the CLI host, the namespace is
still contributed at activation, and the service is still registered under the
same name. The rows below document that representation change; equivalence is
pinned by the contract tests in `crates/hosts/phoenix-host-composition/src/model_config_plugin.rs`
(`routes_service_and_health_contract_do_not_drift`,
`activate_registers_the_service_once_with_a_real_router`,
`canonical_router_aliases_the_operator_paths`).

| Removed item | Kind | Replacement / alias | Stage | Evidence |
|---|---|---|---|---|
| /api/config/models | route | still live: host-mounted canonical alias via `canonical_router` (phoenix-cli serve.rs) | S2 | contract test `canonical_router_aliases_the_operator_paths`; serve.rs merge site |
| /api/config/models/reload | route | still live: host-mounted canonical alias via `canonical_router` (phoenix-cli serve.rs) | S2 | contract test `canonical_router_aliases_the_operator_paths`; serve.rs merge site |
| /api/plugins/phoenix.config.models/v1 | route | still live: `register_route(ROUTE_NAMESPACE, router(...))` axum Router contribution at activation | S2 | contract test `activate_registers_the_service_once_with_a_real_router` asserts namespace + downcastable router |
| phoenix.model-config | service | still live: `register_service_key(&MODEL_CONFIG_SERVICE, ...)` typed key, same name and handle type | S2 | contract test `activate_registers_the_service_once_with_a_real_router` asserts the key registered exactly once; `routes_service_and_health_contract_do_not_drift` pins the name |

## Mirror retirement notes (W3 / M1-M5)

A mirror under `tests/cfg` is retired only through the M1-M5 triage emitted by
`powershell/qa/gates/qa-mirror-manifest.ps1` (shim: `scripts/qa/qa-mirror-manifest.ps1`)
into `qa/mirror-manifest.json` (field
`decisions`; the former byte-identical `mirror-triage.json` was removed). That
file carries a `staged_plan` with `status: PLAN_ONLY` and `deletions_executed: 0`.
Mirror rows are additive documentation: they do not change the plugin-surface
ledger gate, whose `Kind` values stay `plugin_id`, `route`, `tool`, `service` or
`health_endpoint`.

### Mirror-note schema

| Column | Required | Meaning |
|---|---|---|
| Mirror | yes | Exact `tests/cfg/...` path from `mirror-manifest.json` |
| Triage class | yes | `M1` duplicate, `M2` unique/source-exists, `M3` unique/stale-source, `M4` zero tests, `M5` drift-allowlisted fixture |
| Replacement / coverage pointer | yes | Wired `[[test]]` target, source-inline test or canonical test that now covers the case |
| Stage | yes | Triage class plus migration stage, for example `M3/S3` |
| Evidence | yes | `mirror-manifest.json` `decisions` entry; for M4 the symbol-usage command output; for all classes a CI run of the wired target |
| Allowlist update | yes for M5 | Exact `powershell/qa/gates/check-endpoint-drift.ps1` allowlist entry kept/removed in the same PR (shim: `scripts/check-endpoint-drift.ps1`); `n/a` for M1-M4 |

Rules for retirement rows:

1. **M1** - delete only when every test name from the mirror exists in a wired
   target; name that target in Replacement.
2. **M2** - add the exact `[[test]]` entry from `staged_plan.m2_test_targets`
   first, regenerate from the recorded header source, then re-run triage until
   the mirror is M1.
3. **M3** - port unique tests into source-inline tests, or retire the mirror and
   point to the canonical coverage.
4. **M4** - run `staged_plan.m4_symbol_check_commands`; delete only when there
   are zero call sites outside the mirror.
5. **M5** - keep the endpoint-drift allowlist entry; if the fixture is retired
   in the same PR, update `powershell/qa/gates/check-endpoint-drift.ps1` in that PR and
   record the new coverage pointer here.

### Mirror retirement register

| Mirror | Triage class | Replacement / coverage pointer | Stage | Evidence | Allowlist update |
|---|---|---|---|---|---|

_No mirror is retired in this change: the triage output is a staged plan, not a
deletion list._

## PA-14 reachability follow-up (2026-11-28)

No plugin ID, route, tool name, service key or health endpoint was removed or
renamed by this change. The migration register above therefore stays empty.

The host now declares the public keys it resolves in
`crates/hosts/phoenix-host-composition/src/plugin_surface.rs`. These are the
already-published keys of plugins the composition mounts (audit recorder, bot
mode and subagent registries, decisions cache, filesystem tool plugin, goals
route, stateful-agent service, Phoenix Link, session-format service, subagent
run store and event sink). `report_composed_surface` emits their mounted state once after
`mount_composition`, so a plugin without an HTTP route still has an observable
startup surface. Three tests in the host-composition crate
(`canonical_surface_keys_match_the_plugin_manifests` :1750,
`every_composed_plugin_public_key_is_declared_once` :1804,
`dynamic_registration_sites_are_resolved_or_waived` :1832) assert that the
declared keys still equal the plugin crates' constants, that every key the
reachability checker reported as unconsumed is declared, and that every
dynamic registration site is resolved or waived.

Two dispositions remain report-only by design in
`powershell/qa/gates/qa-plugin-reachability.ps1` (shim: `scripts/qa/qa-plugin-reachability.ps1`):

* **Unresolved registration sites** are recorded in
  `qa/registration-waivers.json` with dynamic-factory evidence, a
  runtime smoke command and an expiry. A complete, unexpired waiver is an
  accepted governance decision (`83fd297d`): the site stays visible in the
  report — the unresolved count does not fall — and stops blocking the gate;
  expired, malformed or absent waivers keep blocking. The sites are loops over
  caller-supplied `Arc<dyn PhoenixPlugin>` values, registry packages, dynamic
  family bundles and two generic registration helpers; none has a concrete
  type for a static scan to attribute. The `phoenix-cli` site is outside the
  host-composition change scope.

* **`phoenix.session.format`** was unwired and dormant (the analysis document
  was removed in `0a03b302` as a superseded point-in-time report and is
  preserved in git history; Tier 1). No delete-gate packet exists in
  `qa/delete-gate/` today (only `README.md`); no deletion was performed and no
  KEEP/DELETE decision is recorded there — open a packet in `qa/delete-gate/`
  (evidence + generated JSON via `powershell/qa/gates/qa-delete-gate.ps1`)
  before claiming either. Because the
  plugin is retained, its versioned session
  envelope is now an explicit opt-in mount in `build_tooling_with`: it is
  registered only when an operator adds an enabled `phoenix.session.format`
  entry under `[plugins]`, so the default composition is unchanged. Its ID,
  service key and capabilities are byte-identical.
