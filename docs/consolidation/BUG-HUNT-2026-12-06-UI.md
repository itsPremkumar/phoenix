# UI / UX / Data-Reaching Bug Hunt - 2026-12-06 (living document)

Status: in progress · Owner: engineering · Updated continuously as lanes report.

Updated 2026-12-07: 16 landings recorded, 8 open ladder items.

## Scope
Every UI surface and data path: views that fail to render, details missing from the
UI, endpoints that error, database CRUD gaps, and Rust warnings. Fixes are proven
with a failing test first and committed per task; nothing is marked fixed without
command evidence.

## Method
1. Open every registered view (sweeps) or exercise its data path (API probes).
2. Record per view: rendered? data reached? console errors? failed requests? broken controls?
3. Root-cause in source; reproduce with a failing test; fix; re-run suite + typecheck;
   commit `fix(ui|api|storage): <root cause>`.
4. Backend-caused breakage is reported with the endpoint and exact error, not guessed.

## Lane registry (running)
| Lane | Coverage | Deliverable |
|---|---|---|
| UI sweep 1 | Bots roster + bot detail settings, Projects, Companies, Board, Messages, Chat, War Room, Usage, Settings + sample views | `docs/consolidation/BROWSER-FEATURE-SWEEP.md` |
| UI sweep 2 | Every remaining registered view (41-view registry) | `BROWSER-FEATURE-SWEEP-VIEWS.md` (separate file to avoid write races) |
| Overload fix | Memory pressure, crash loop / global kill switch, `crew`/`conversations` unreadable | fix commits + report |
| Model picker | Empty model list despite 8,875 configured models | fix commits + report |
| Clippy | All Rust warnings | per-crate cleanup commits |
| CRUD coverage | Per-entity C/R/U/D across API, repository and UI | `docs/consolidation/audits/crud-coverage-2026-12-06.md` |

## Live feature matrix (Phase 0 evidence)
See `docs/consolidation/LIVE-FEATURE-MATRIX.md` (commit 4bec4f24): 45 probed features,
35 works / 6 partial / 3 broken / 1 blocked. Ladder bugs so far:
- BUG-01 (S2) chat SSE never delivered a terminal event on failure - FIXED (`c689e3c2`, tests queued)
- BUG-02 (S2) default model provider call fails (OpenRouter transport) - open, see Open ladder
- BUG-03 (S2) `/api/companies` 503 on RFC3339 timestamps - FIXED (`090af199`, tests queued)
- BUG-04 (S1) API unresponsive -> supervisor restart - mitigation in source (watcher/stream fixes + supervisor probe/streak follow-up), deploy pending, see Open ladder
- BUG-05/06/07 (S3) empty `/api/models/providers`, autopilot 503, memory-budget/embedder degradation - open; model boot bridge (`20c820fb`) and embedder honesty (`effc9b2e`) landed in source, see Open ladder
- BUG-08/09/10 (S4) slow startup, boot config drift, unverified tool calling - open, low severity, see Open ladder

## Open ladder
Still-open bugs from the matrix with current status and the exact next
investigation. BUG-01 (`c689e3c2`) and BUG-03 (`090af199`) are fixed and stay in
the matrix section above.

- **BUG-02 (S2) provider transport** - Open. The default OpenRouter chat call
  fails with `error sending request for url`; a 401/403 would return an HTTP
  response, so this is DNS/TLS/proxy/egress, not auth. Nothing recorded here
  touched the provider transport (the pricing cache `c3f319b1` is adjacent only).
  Next: from the service account run `curl.exe -s -i --max-time 8
  https://openrouter.ai/api/v1/chat/completions` plus one live stream probe with
  a benign prompt; capture `server.log` and the run record error, and
  discriminate `is_connect` / `is_timeout` / TLS / proxy in the reqwest error
  source chain at the provider adapter boundary.
- **BUG-04 (S1) unresponsive under load** - Mitigation in source, deploy
  pending: watcher/stream termination fixes, bounded health-signal status,
  collaboration termination watchdog, supervisor probe-timeout margin and
  failure-window streak decay. The API still went unresponsive during the
  matrix probe. Next: deploy the current source, then run a load probe
  (concurrent chat streams + slow API reads) and sample tokio-console/task dump
  during the stall; discriminate a blocking stream path from event-loop
  starvation, and verify the collab watcher restarts instead of parking.
- **BUG-05 (S3) empty `/api/models/providers`** - Open: returns `[]` while
  `/api/models` serves an openrouter-backed model. The boot bridge that carries
  every enabled authority model into boot config landed (`20c820fb`, tests
  queued). Next: re-probe the route after deploying it; if still empty, trace
  provider-registry population in the model catalog plugin and pin a test that
  a configured openrouter provider appears in the list.
- **BUG-06 (S3) autopilot 503 when disabled** - Open: autonomy is off in the
  operator config and the status route answers 503 instead of a disabled
  payload. Next: settle the contract (expected 200 with an `enabled:false`
  payload), change the handler at
  `phoenix-api-cognitive/src/cognitive/autopilot.rs:50-59`, add a
  disabled-state test, and keep 503 only for a real failure.
- **BUG-07 (S3) memory-budget/embedder degradation** - Open: memory retrieval
  exceeds the 1500 ms turn budget and HashingEmbedder is used because no
  embedding model is configured. Honest warning + null embedder on disabled
  fallback landed (`effc9b2e`, tests queued). Next: configure a real embedding
  model (local or remote), measure retrieval latency against the budget, decide
  explicitly whether to raise the budget or keep degrading, and verify the
  embedder selection is logged rather than silently hashed.
- **BUG-08 (S4) slow startup** - Open: ~2.5-3 min to ready, 5-7 s first
  responses after restart, one 8 s `/api/live` timeout. Next: read the startup
  phase timings and split router build (48-64 s under store load vs ~7 s
  baseline) from store connection wait; optimize only the dominant phase.
- **BUG-09 (S4) boot config drift** - Open: legacy eval/judge pointers do not
  resolve and `default_model` overrides the legacy default, silently repaired
  at boot. Next: audit the operator profile's legacy pointers, then either
  update the operator config or turn the silent repair into a validation error;
  keep the boot log line either way.
- **BUG-10 (S4) unverified tool calling** - Open: the default model has no
  verified tool-calling capability. Next: confirm the provider capability
  metadata for `openrouter/nvidia/nemotron-3.5-lightning:free`, record the
  operator confirmation in model config (or enable strict mode), and prove a
  tool-call round-trip.

## Known environment causes (not product bugs)
- Host memory pressure (~248 MB free of 5.9 GB) during long Rust builds slows or fails
  sections; the isolated test store and `-j 1` rules mitigate.
- Free catalog empty: the keyless router has no providers configured.

## Fix log
(appended per lane report: date - root cause - files - tests - commit)

Entries group related commits; test status is quoted from the commit or the
progress ledger and is not upgraded here.

- 2026-12-06 UI sweep - Scheduled tasks are described from the fields the route
  sends; the Mods mappers unwrap the fleet/holds/audit data envelope; Workforce
  guards optional war-room and lineage lists the Gateway does not report. View-
  sweep suites per lane. `9ac35298`, `35e37bac`, `43883f9a`
- 2026-12-06 Crew/conversations envelopes - Project conversations accept both
  envelope shapes; the project inspector receives the full crew envelope (Rust
  tests queued). `23d71cbf`, `69018fde`
- 2026-12-06 Swarm lifecycle - Planning-swarm start/recovery fixes with honest
  board states; planning-goal activation on swarm start and recovery discard
  (Rust tests queued). `15b65661`, `d7bbbac0`
- 2026-12-06 Model picker boot bridge - Every enabled authority model is bridged
  into the boot config (tests queued). `20c820fb`
- 2026-12-06 Audit log UI + CRUD matrix - The audit trail is surfaced in the
  system view; the CRUD coverage matrix covers the 16 main entities.
  `870f51b1`, `db1d9a9d`
- 2026-12-06 Pricing cache - Pricing parse cache is keyed by path, length and
  mtime (tests unrun at checkpoint). `c3f319b1`
- 2026-12-06 Embedder honesty - Honest local-embedder warning and a null
  embedder on disabled fallback (tests queued). `effc9b2e`
- 2026-12-06 Themes - Theme catalogs load from disk with an embedded fallback
  (8 tests green via the rustc harness). `69808a14`
- 2026-12-06 Packaging - Staged runtime config aligns with reader paths and
  documented env names; an existing production packaging doc ships; secrets and
  dev data stay out of the Docker build context.
  `70be6944`, `3573421c`, `2e4392e5`
- 2026-12-06 QA/manifest - Endpoint manifest generated from source; evals read
  the complete manifest; stale QA ledgers and the status roll-up regenerated.
  `b7fa8018`, `5f3ac65d`, `10a95fe3`
- 2026-12-06 SurrealQL gate - SurrealQL files are validated with an explicit
  legacy allowlist. `10562d80`
- 2026-12-06 Script safety - Hidden failures are surfaced in PowerShell
  runtime/entrypoints and in build/shared/qa; static scan for hidden failures
  with an allowlist. `90208247`, `a566bcf9`, `496c82d7`
- 2026-12-06 Strict compiler policy/config/ratchet/unsafe triage - Integrity
  rules and the lint/ratchet matrix are documented; ratchet, Clippy policy and
  frontend strictness are configured; suppressions removed across ratchet
  slices 2-4; unsafe triage (17 safe rewrites, documented FFI boundaries,
  `forbid(unsafe_code)` in tui crates); the debouncer test premise is corrected.
  Slices are wip with tests queued. `1720e9d4`, `3bf28cc5`, `5c32e60d`,
  `426f4973`, `cb918b01`, `aca99805`, `99780092`, `d67dbf16`, `ebb77156`
- 2026-12-06 Runtime config foundations - Checkpoint series from
  snapshot/coordinator/precedence/watcher through the serve boot helper, plus
  the operator watch target resolved from the config locator (tests unrun at
  checkpoint time). `261f1d14` through `8e18d1ae`, `43824712`
- 2026-12-06 Speech - `phoenix-speech` foundation: types, registry, command TTS,
  voice mode (42 tests unrun at checkpoint). `1864d8fc`
- 2026-12-06 Roadmap/production program - Agent feature roadmap from the Hermes
  comparison, full-project optimization plan, production readiness program,
  runtime configuration master execution plan.
  `f57aaa9e`, `81859d41`, `c121512a`, `ebe75970`

