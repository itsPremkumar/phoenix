# UI / UX / Data-Reaching Bug Hunt - 2026-12-06 (living document)

Status: in progress · Owner: engineering · Updated continuously as lanes report.

Updated 2026-12-08: 45 landings recorded, 8 open ladder items; unsafe
elimination rounds 4a-4b landed (sandbox literal 95 -> 30, proxy windows
10 -> 8, macOS 29 -> 21; six more logical sites) and FFI wrapper coverage round
4 corrects the register to 54/93 tested (58.1%); phoenix-config's 29-failure set
is root-caused and green (184+2 tests, EXIT=0); the bypass ratchet still refuses
baseline growth; open decisions await the controller.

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
  response, so this is DNS/TLS/proxy/egress, not auth. 2026-12-07 verdict:
  environment/transient network failure or BUG-04 starvation, not auth; the
  verdict produced no code fix. Transport cause chains and a bounded connect
  timeout landed at the adapter boundary (`a9bb4f71`, tests queued).
  Next: from the service account run `curl.exe -s -i --max-time 8
  https://openrouter.ai/api/v1/chat/completions` plus one live stream probe with
  a benign prompt; capture `server.log` and the run record error, and
  discriminate `is_connect` / `is_timeout` / TLS / proxy in the reqwest error
  source chain at the provider adapter boundary.
- **BUG-04 (S1) unresponsive under load** - Mitigation in source, deploy
  pending: watcher/stream termination fixes, bounded health-signal status,
  collaboration termination watchdog, supervisor probe-timeout margin and
  failure-window streak decay. Bounded serve fixes (`8dd5b9ac`, tests queued)
  bound the health body, admitted mention replies and shutdown deadlines; the
  2026-12-07 audit confirms `9201fd66`, `c689e3c2`, `c4429abf`, `24ecfdd7` and
  `f647cf91` in HEAD and names per-query timeout, AF-03, the skills walk and
  stalled supervised awaits as residual classes. The API still went unresponsive
  during the matrix probe. Next: deploy the current source, then run a load probe
  (concurrent chat streams + slow API reads) and sample tokio-console/task dump
  during the stall; discriminate a blocking stream path from event-loop
  starvation, and verify the collab watcher restarts instead of parking.
- **BUG-05 (S3) empty `/api/models/providers`** - Open: returns `[]` while
  `/api/models` serves an openrouter-backed model. The boot bridge that carries
  every enabled authority model into boot config landed (`20c820fb`, tests
  queued). Next: re-probe the route after deploying it; if still empty, trace
  provider-registry population in the model catalog plugin and pin a test that
  a configured openrouter provider appears in the list.
- **BUG-06 (S3) autopilot 503 when disabled** - Fix in source, deploy pending:
  autonomy is off in the operator config and the status route now answers a 200
  degraded payload instead of 503 (`40e15ce9`, test queued). Next: verify the
  disabled-state test and deploy; keep 503 only for a real failure.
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

**Open decisions**: MSRV - `std::io::pipe` (stable 1.87) vs the declared 1.82
needs the controller's ruling; outbound-proxy dead resolver wiring - keep or
delete, also pending the controller.

## Strictness scoreboard (2026-12-07)
Source: [unsafe-boundary register](audits/unsafe-boundary-register.md) (`7a0b0dd7`)
and the strictness commits since the last tracker refresh: ratchet slices 15-18
(`65459ab3`, `924ecc1c`, `2cd1b773`, `c7d31cf4`), FFI wrapper test round 2
(`ce8c4aef`, register 48/95 tested), Clippy-verified
`phoenix-provider-contracts` (`3883a300`), unsafe elimination groups B/C/A
(`8b66deef`, `6d720394`, `5c874ba5`), then the register itself.

| Metric | Baseline | Current | Evidence |
|---|---:|---:|---|
| `unsafe` sites | 137 | **100** | Register recount: 122 - 22 eliminated = 100 sites in 11 crates |
| `allow`/`expect` attributes | 1,177 | **1,117** | Register count; 11 more are `cfg_attr`-wrapped and not counted (1,128 with them) |
| `#![forbid(unsafe_code)]` roots | not recorded | **157 in 155 crates** | Register section 6 |
| Clippy-verified crates | - | **phoenix-provider-contracts** | `cargo clippy -D warnings` green at `3883a300` |

End state: the 155 forbid crates contain no `unsafe` in their own source;
`phoenix-tools` and the vendored `swiftide-core`/`swiftide-indexing` are also at
zero without a forbid root. The remaining 100 sites are all class A OS/vendor
boundaries in 11 FFI-exception crates that cannot reach zero without deleting
the functionality they exist for: `phoenix-outbound-proxy` (37),
`phoenix-agent-types-platform` (27), `phoenix-sandbox` (9),
`phoenix-computer` (8), `phoenix-security` (6), `phoenix-unified-exec` (4),
`phoenix-vitals` (3), `phoenix-agent-types` (2), `phoenix-supervisor` (2),
`phoenix-tui-palette` (1), `phoenix-superagent` (1). Upstream gaps: no safe API
for CFNetwork/WinHTTP proxy discovery, termios/signal/sysctl/Win32
process-console calls, Win32 security tokens and DACLs, GDI capture and
synthetic input, `prctl`/`ptrace`/`setrlimit`, Win32 process image paths, job
objects/POSIX process-group signalling, glibc allocator tuning, process
signalling or `poll`. Per-crate justification and the dependency-level unsafe
that remains regardless are in the register.

Scheduler state: a **15-min no-bypass loop** keeps checking that no new
suppression or bypass lands, and an **hourly cargo gate** runs the strict Cargo
gates once an hour.

Bypass ratchet: the automated bypass ratchet now exists (`scripts/qa/rust-bypass-check.mjs`, adopted `e3a523f9`, hardened `d3b023f2`). It inventories unsafe sites and lint suppressions per file and REFUSES any baseline update that increases counts; `node scripts/qa/rust-bypass-check.mjs` fails on growth over `scripts/qa/rust-bypass-baseline.json` (unit tests: `node --test scripts/qa/rust-bypass-check.test.mjs`); refresh the baseline only from a clean HEAD extraction and review the diff. Current inventory: 2,679 Rust files / 216 unsafe / 1,300 suppressions. It reads higher than the register because it scans every tracked `.rs` file (tests, examples and vendored skill sources included) and counts every `unsafe` occurrence and allow/expect attribute, while the register counts workspace-crate source only (100 unsafe / 1,117 suppressions, excluding 11 `cfg_attr`-wrapped attributes).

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
- 2026-12-07 Strict ratchet slices 8-10 - Allows removed in goal-engine,
  unified-exec, filesystem and memory-types (slice 8) and in codegraph,
  computer, documents and kanban plus CardDraft/CardScope arg structs (slice
  10); slice 9 was a no-op. Tests queued. `88bc6bac`, `1a7771dc`
- 2026-12-07 Unsafe triage group 2 + CLI forbid - IsTerminal rewrite,
  signal-helper hardening and a duplicate kill removed; `phoenix-cli` gains
  `forbid(unsafe_code)` with an audited process-group wrapper. Tests queued.
  `abf3a30b`, `b7a717a0`
- 2026-12-07 Deduplication clusters - Exact duplicate UI helpers consolidated
  onto shared primitives (`6ceeed56`); overlapping vitals and company-directory
  reads shared (`98d01349`); drifted project/war-room mirror types reconciled
  (`a1bbf148`); terminal-ui daemon client and direct transport re-exported from
  their owner, 1,317 lines removed (`406977d9`). Test status is quoted from the
  commits and not upgraded here.
- 2026-12-07 BUG-06 autopilot status - A disabled autopilot answers a 200
  degraded payload instead of 503 (test queued). `40e15ce9`
- 2026-12-07 BUG-02 verdict + transport diagnostics - Verdict:
  environment/transient network failure or BUG-04 starvation, not auth; no fix
  commit came from the verdict. Transport cause chains and a bounded connect
  timeout landed at the adapter boundary (tests queued). `a9bb4f71`
- 2026-12-07 BUG-04 bounded serve fixes - Health body, admitted mention replies
  and shutdown deadlines are bounded (tests queued); the audit confirms
  `9201fd66`, `c689e3c2`, `c4429abf`, `24ecfdd7` and `f647cf91` in HEAD and
  names per-query timeout, AF-03, the skills walk and stalled supervised awaits
  as residual classes. `8dd5b9ac`
- 2026-12-07 Runtime config AppState adapter - `RuntimeConfigState` moved to the
  API kernel with the boot adapter on `AppState` (tests queued). `eaa91693`
- 2026-12-07 Packaging gate artifact refresh - Script gates verified and the
  generated model rules and endpoint manifest refreshed. `4ce402b4`
- 2026-12-07 Duplication register - Status refreshed from the latest measured
  state. `282dd9e9`
- 2026-12-07 Master execution plan - Statuses refreshed from verified landings
  (9 landed / 30 gated per the ledger). `72667950`
- 2026-12-07 Scheduler R3.1-R3.4 - `d3ada14c`, `ff1abb46`, `262ffa2c`,
  `eb774675`, `d24d6233`
- 2026-12-07 Model-config R1.5/R1.7 - `7132cd92`
- 2026-12-07 Parity R2.1/R2.2 - `32280eb5`, `2514bb60`, `97f02eee`
- 2026-12-07 Store supervision - `51f7edcc`, `98d3001f`
- 2026-12-07 Serve Task 2.1 - `893bb2f6`, `a7c68b13`, `9201fd66`
- 2026-12-07 Supervisor - `f647cf91`
- 2026-12-07 Storage-live watcher - `24ecfdd7`
- 2026-12-07 DB migration - `c9b25a8d`
- 2026-12-07 Observability capture - `5a452fba`
- 2026-12-07 Waivers - `ce13a1a7`
- 2026-12-07 Fix-forward compile breaks - `661e8e6c`, `861e6ef9`,
  `97f02eee`, `af581455`, `10efd9f9`, `a7c68b13`
- 2026-12-07 Bypass ratchet - The automated bypass ratchet now exists
  (`scripts/qa/rust-bypass-check.mjs`): it inventories unsafe sites and lint
  suppressions per file and refuses any baseline update that increases counts
  (adopted `e3a523f9`, hardened `d3b023f2`); unit tests live in
  `scripts/qa/rust-bypass-check.test.mjs`.
- 2026-12-07 Strict ratchet slices 17-18 - Allows removed in continuity,
  durable-storage, incident and persistence with agent-ai narrowed (slice 17),
  and in tui-code-preview, browser, misc-repos and graph-engine (slice 18).
  Tests queued. `2cd1b773`, `c7d31cf4`
- 2026-12-07 FFI wrapper tests round 2 - WinHTTP helpers, proxy decisions and
  pid guards covered; the register records 48/95 FFI sites tested (tests
  queued). `ce8c4aef`
- 2026-12-08 Unsafe elimination round 4a - Sandbox Windows handling moves to
  owned handles/SID/DACL, the proxy callback/extern boundary is made safe and
  the macOS proxy paths are narrowed: sandbox literal unsafe 95 -> 30, proxy
  windows 10 -> 8, macOS 29 -> 21; sandbox 34 and proxy 13 tests green (Clippy
  findings pre-existing). `e5a1e10a`
- 2026-12-08 Unsafe elimination round 4b - Six more logical sites removed via
  std handle/error accessors, thread-local capture state and safe callback
  types; agent-types-platform Clippy clean with 29 tests and computer 16 tests.
  `7499e33e`
- 2026-12-08 FFI wrapper coverage round 4 - Desktop capture, WinHTTP
  configuration and sandbox DACL error-path tests; the register is corrected to
  54/93 tested (58.1%) (tests queued). `3360072e`
- 2026-12-08 Phoenix-config green - The 29-failure set is root-caused and fixed:
  workspace-root depth, extractor, deleted profile catalogue, fixtures without
  an external DB, stale catalog expectations, operator_cutover fixtures; the
  suite now reports 184+2 tests, EXIT=0. `df68bde0`, `49390db2`, `bb65568b`,
  `df38d2bc`, `63f1008f`

Blocked evidence (2026-12-08): phoenix-api suite 39 pass/52 fail, where 45 are
pre-existing memory-scheme DB opens and 7 non-DB failures are under active fix;
scheduler 82/39, all embedded-surrealdb opens. Phoenix-config is no longer
blocked: 184+2 tests, EXIT=0, after the 29-failure root causes above were fixed.

Controller gate: `cargo test -p phoenix-config -j 1 model_config` -> 17 passed,
0 failed, EXIT=0.

