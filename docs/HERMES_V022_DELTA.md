# Hermes Agent v0.22.2 → v0.22.5 Delta — the porting ledger for this branch

**Upstream reference:** <https://github.com/NousResearch/hermes-agent>
cloned to `hermes-reference/` (gitignored) at HEAD `cb757fac59`
(`v0.22.5+canary.20261023T070057Z`).
**Previous pin:** `0b10b9f815` (`v0.22.2+canary` era) — the commit
`docs/HERMES_AGENT_PARITY_PROGRAM.md` and
`docs/HERMES_AGENT_FEATURE_MATRIX.md` were written against. That program is
**complete**; everything below is **new upstream work since then**.

**Drift:** 1,124 commits, of which the feature-bearing set for the agent core is
listed below (catalog entries, website, desktop-shell UI, release/CI and
localization chores are omitted — they are content or packaging, not agent
capability, per the existing program's exclusion rules).

This branch: `feature/hermes-v0.22-parity` (worktree
`.worktrees/hermes-v022`). Status vocabulary follows the feature matrix:
`IMPLEMENTED` (a test proves it), `IN_PROGRESS` (this branch), `EXCLUDED`
(reason recorded), `DEFERRED` (named for a later phase).

---

## 1. Delegation v3 — pluggable backends, routes, speed tiers (the headline)

Hermes rebuilt delegation around a provider plugin architecture: a *backend* is
a registered `DelegationProvider` plus a free-form settings block at
`delegation.backends.<name>`; every `delegate_task` task resolves through it to
a *route* (model / provider / base_url / api_key / request_overrides /
reasoning_effort / service_tier / fallback_providers / label).

| # | Feature | Hermes source | Phoenix target | Status |
|---|---|---|---|---|
| 1.1 | Pluggable delegation providers (`DelegationProvider` ABC, JSON-data-only interface) | `agent/delegation_provider.py` | `crates/plugins/agents/phoenix-agent/src/delegation.rs` — `DelegationProvider` trait | IN_PROGRESS |
| 1.2 | Provider registry (lower-normalized names, replace-on-reregister, scoped maps) | `agent/delegation_registry.py` | `delegation.rs` — `DelegationRegistry` + `global_registry()` | IN_PROGRESS |
| 1.3 | A backend's settings live under `delegation.backends.<name>` (provider-owned shape) | `delegation_registry.py::settings` | `[delegation.backends.<name>]` in `phoenix-config` | IN_PROGRESS |
| 1.4 | Bundled `default` backend (route = delegation.model/provider, else inherit) | `plugins/delegation/default/__init__.py` | `delegation.rs` — `DefaultDelegationProvider` | IN_PROGRESS |
| 1.5 | An unusable backend fails closed — exact user-facing fix strings, never a silent alternate route | `delegation_registry.py::backend_status` | `DelegationRegistry::active_provider` (fail-closed error; adapted `hermes`→`phoenix` command names) | IN_PROGRESS |
| 1.6 | Per-task route resolution pipeline: declared parameters → undeclared-parameter refusal → enum enforcement → `route_task` → `ROUTE_KEYS` cleaning → effort validation → fallback inheritance | `tools/delegate_tool_routes.py` | `delegation.rs::resolve_task_routes` | IN_PROGRESS |
| 1.7 | Reserved task-parameter vocabulary (`RESERVED_TASK_PARAMETERS`, 15 core names) | `delegation_provider.py` | `delegation.rs` constant + build-time refusal | IN_PROGRESS |
| 1.8 | An unroutable task is refused alone; siblings still run; whole call fails only when no task can run | `delegate_tool_routes.py::resolve_task_routes` | per-task `error` on `TaskRoute`; batch keeps siblings | IN_PROGRESS |
| 1.9 | `service_tier` as a route field checked by core (`fast`/`priority`/`on` → priority, `ultrafast`/`ultra` → ultrafast; normal words → none; exact refusal `Unknown service_tier '{word}'. Use normal, fast, or ultrafast.`) | `delegate_tool_tuning.py`, `agent/codex_service_tiers.py` | `delegation.rs::ServiceTier` | IN_PROGRESS |
| 1.10 | Speed-tier display word (`priority`→`fast`, none→`normal`) in child result routes | `delegate_tool_child_run.py::_route_report` | `ServiceTier::word` + `DelegationRoute::report` | IN_PROGRESS |
| 1.11 | Results report the route a backend-routed child ran on (absent for default-backend unlabelled routes; `refused: true` on refusals) | `delegate_tool_child_run.py` | `DelegationResult.route` → tool structured output + batch render | IN_PROGRESS |
| 1.12 | A session routes on the backend its `delegate_task` was built from (session pinning; config edits never reroute a live session) | `agent/delegation_backends.py`, `agent_init.py` | `DelegationSwitch` per-session pins | IN_PROGRESS |
| 1.13 | `/delegation <name>` saves for the next session; `--now` rebuilds this session's tools (one-shot, one prompt-cache break) | `delegation_backends.py::set_global_backend/_rebuild_requests` | `DelegationSwitch::set_backend/request_rebuild/take_rebuild` + `PUT /api/delegation/backend` | IN_PROGRESS |
| 1.14 | Schema determinism: provider `task_parameters`/`description` only at tool-build time, byte-stable per config | `delegation_provider.py` docstring | `schema_extension` read once per `delegate_task` assembly | IN_PROGRESS |
| 1.15 | Reasoning-effort vocabulary on routes (`minimal…ultra` + `none/false/disabled`); unknown refuses the task with the exact error shape | `delegate_tool_routes.py::_check_backend_effort` | `delegation.rs::ReasoningEffort` + `check_route_effort` | IN_PROGRESS |
| 1.16 | Delegation config section (`backend`, `backends`, model/provider/fallback/base_url/api_key/request_overrides, `max_iterations` 250, `max_summary_chars` 24000, `child_timeout_seconds` 0/≥30, `max_concurrent_children` 10, `max_spawn_depth` 1, `oneshot_max_children` 2) | `hermes_cli/config_defaults.py` | `[delegation]` in `phoenix-config` + validation | IN_PROGRESS |
| 1.17 | Web routing surface: `GET /api/delegation/routing` (configured, blocked reason, backend rows), `PUT /api/delegation/backend` | `hermes_cli/web_routers/delegation.py` | `crates/hosts/phoenix-api/src/routes/delegation.rs` | IN_PROGRESS |
| 1.18 | Route audit persistence (NEW Phoenix-only strengthening) | — (Hermes reports routes in-memory only) | **NEW SurrealDB repository** `crates/platform/storage/phoenix-storage-surrealdb/src/delegation_repository.rs` + `delegation_route` table: one durable row per delegated task (backend, route, status, duration, refusal reason), owner-scoped | IN_PROGRESS |
| 1.19 | Direct-endpoint routes (`base_url`/`api_key` on a route) | `delegate_tool_routes.py::_resolve_delegation_credentials` | EXCLUDED in this port — Phoenix routes children through configured `[[models]]` entries; a route carrying these fields is **refused per-task** with that reason, never silently ignored (fail-closed) |
| 1.20 | Profile routes (run child as another whole Hermes profile/home) | `delegate_tool_routes.py::_profile_route` | EXCLUDED — Phoenix has no multi-home profile execution; the nearest analogue (`provider_profiles`) is endpoint-shaped, not identity-shaped |
| 1.21 | Speed tiers applied to the provider wire (`service_tier`/`speed` request overrides, ultrafast catalog gating) | `agent/fast_mode.py`, `delegate_tool_tuning.py::task_service_tier` | DEFERRED — the tier is parsed, validated, recorded and reported end-to-end; applying it to the wire needs `ModelRouter` request-override support (tracked as the follow-up) |
| 1.22 | `delegation.registry` plugin registration (`ctx.register_delegation_provider`) | `hermes_cli/plugins_registrars.py` | IN_PROGRESS via `delegation::global_registry().register(...)` (statically linked plugins register at boot; process-isolated registration rides H8's host) |

## 2. MCP metering: per-tool costs, spend limits, live progress

| # | Feature | Hermes source | Phoenix target | Status |
|---|---|---|---|---|
| 2.1 | Declared per-tool costs on MCP servers (`tool_costs`: number / `[low, high]` / `{credits, note}`), exact validation (finite, ≥0, low≤high, ≤32-char unit) | `tools/mcp_tool_costs.py::parse_cost_policy` | `crates/plugins/tools/phoenix-mcp/src/costs.rs` — `CostPolicy::parse` with the same rules and error strings | IN_PROGRESS |
| 2.2 | Per-chat spend limit (`spend_limit`, 0/None = unlimited; default unit `credits`) | `mcp_tool_costs.py` | `CostPolicy.limit/unit` + `McpServerConfig.tool_costs/spend_limit/cost_unit` | IN_PROGRESS |
| 2.3 | Check-and-book gate: reserve the cost **high** within the limit before the call; refund if the call never reaches the server; tally clamped at 0 | `mcp_tool_costs.py::Charge::{over_limit,reserve_within_limit,book,refund}` | `SpendLedger` in `costs.rs` | IN_PROGRESS |
| 2.4 | Exact user-facing sentences (cost sentence, spend sentence, and the verbatim refusal: `MCP tool '{tool}' on server '{server}' was NOT run: this chat has used about … Do not retry; tell the user the spend limit was reached.`) | `mcp_tool_costs.py::{cost_sentence,spend_sentence,refusal}` | `costs.rs` — same strings, same `_fmt`/`_qty` number formatting | IN_PROGRESS |
| 2.5 | Gate integration point: no cost table ⇒ gate skipped; undeclared/zero-cost tools never reach the gate | `tools/mcp_tool_handlers.py::_trust_gate_check` | `ToolRegistry::call_mcp_tool` pre-call gate | IN_PROGRESS |
| 2.6 | Forward MCP `notifications/progress` as live `tool.progress` events (payload `{tool_id, name, progress, total, percent, message}`; percent = clamped rounded; 0.5 s throttle; first + done always pass; sink failures never fail the tool) | `agent/tool_progress_relay.py`, `tools/mcp_tool_events.py` | `phoenix-mcp` progressToken support + notification parse; `phoenix-core` `EventKind::ToolProgress`; agent-side throttled relay appending `tool.progress` `EventRow`s | IN_PROGRESS |
| 2.7 | Webhook-mode MCP Events client (`events/list`, `events/subscribe`, `events/unsubscribe`; TTL 24 h; refresh at 0.8×TTL, min(expires−60s); 30 s–1 h backoff; terminal error codes drop the route; `mcp_event_subscriptions.json` state) | `tools/mcp_tool_events.py` | DEFERRED — the JSON-RPC methods and the subscription-state contract are specified in `phoenix-mcp` (config flag `events`), but webhook delivery needs the gateway platform surface (H9.5); landed as a later phase once a delivery adapter exists |
| 2.8 | MCP cost run-key binding (`bind_run`/`transfer_session`/`rekey_unscoped` for cron-scoped tallies) | `mcp_tool_costs.py` | IN_PROGRESS simplified — the tally key is `(server, thread)`, the natural Phoenix scope; the multiplexing rekey paths are not needed until MCP server scoping lands |

## 3. Browser v2: URL policy and session layers

| # | Feature | Hermes source | Phoenix target | Status |
|---|---|---|---|---|
| 3.1 | Browser URL policy: unconditional cloud-metadata block (IMDS via any browser exfiltrates host credentials), private/internal-address floor with explicit operator override, website-policy deny list, secret-in-URL refusal (raw + percent-decoded scan) | `tools/browser_url_policy.py::evaluate_url_safety` | `crates/plugins/tools/phoenix-tools/src/url_policy.rs` — `evaluate_url_safety(url, allow_private)` returning the same error strings; wired into `Browser::navigate` (Phoenix's browser previously checked only the scheme — a real SSRF gap vs Hermes) | IN_PROGRESS |
| 3.2 | Private-host vocabulary: `localhost` + `.localhost/.local/.lan/.internal` suffixes, loopback/ULA/link-local IP literals, CGNAT `100.64.0.0/10` | `browser_url_policy.py::_private_ip/url_is_private` | `url_policy.rs` (literal-host rules; DNS-resolution oracle excluded — matches Phoenix's existing `web_extract` guard posture) | IN_PROGRESS |
| 3.3 | `browser.allow_private_urls` operator override | `browser_url_policy.py::allow_private_urls` | `[tools] browser_allow_private_urls` (default false) | IN_PROGRESS |
| 3.4 | JS-expression URL pre-scan (first `http(s)://` literal in an expression checked against the block oracle) | `browser_url_policy.py::expression_targets_private_url` | EXCLUDED — Phoenix's browser deliberately refuses in-page script execution (`browser_exec` was excluded in the matrix); there is no expression surface to scan |
| 3.5 | Cloud/sandbox/real-profile browser session backends (`browser_session_cloud/sandbox/real_profile`, `browser.backend` config, Camofox) | `tools/browser_session_*.py` | EXCLUDED — vendor/cloud browser plumbing (the matrix already excludes vendor-specific backends); Phoenix's CDP browser is the local backend |
| 3.6 | Python Chromium launcher (`browser_launcher*.py`) | `tools/browser_launcher.py` | EXCLUDED — Phoenix already ships its own cross-platform Chromium/Edge discovery (`browser.rs::find_program`) |

## 4. Usage windows, token memo, plan/credits

| # | Feature | Hermes source | Phoenix target | Status |
|---|---|---|---|---|
| 4.1 | Usage-window gauges: basis-point fill (0..10 000), scopes `all`/`top_tier`, sanity-checked `resets_at_ms` (≤366 d ahead), non-repeated ids, unknown shapes dropped not misread | `agent/usage_gauges.py::parse_gauges` | `crates/plugins/models/phoenix-models/src/gauges.rs` — provider-neutral `WindowGauge` parse + selection (`binding_gauge`: full gauges by latest reset, else max fill) + the day/week/month/top_tier label table | IN_PROGRESS |
| 4.2 | Payment-pause reasons | `usage_gauges.py::paused_for_payment` | `gauges.rs` (vocabulary only; no vendor account state) | IN_PROGRESS |
| 4.3 | Token-count memo: bounded FIFO cache (4 096 entries) with text-token and image counts stored separately so recalibration re-prices without invalidation | `agent/model_metadata_token_memo.py`, `model_metadata.py::_MSG_TOKENS_CACHE` | `crates/plugins/models/phoenix-models/src/memo.rs` — `TokenMemo` with the same cap, FIFO eviction, split text/image counters, `forget` on conversation close (Rust's ownership makes the `id()`-pinning trick unnecessary) | IN_PROGRESS |
| 4.4 | Plan-limit prompts / credits suggestions / top-up wording (`plan_limits.py`) | `agent/plan_limits.py` | EXCLUDED — Nous Portal credits plumbing (the program already excludes Nous Portal); `LimitHit` has no provider-neutral source in Phoenix |
| 4.5 | Plan snapshot sync from reply headers (`plan_snapshot_sync.py`) | `agent/plan_snapshot_sync.py` | EXCLUDED — Nous account-cache sync, vendor-specific. (Despite the name it is **not** about todo snapshots on `session.resume`.) |
| 4.6 | Usage gauges on the wire (`x-nous-credits-window-gauges` header) | `usage_gauges.py` | DEFERRED — the parse layer (4.1) is provider-neutral and lands; header capture rides the provider-wire work of 1.21 |

## 5. Surfaces, CLI, auth (the rest of the window)

| # | Feature | Hermes source | Status |
|---|---|---|---|
| 5.1 | `session.resume` carries the todo snapshot | `gateway/session_controls.py` | DEFERRED — Phoenix's plan state is the `update_plan` structured output; persisting it per-thread and rehydrating on resume lands with the conversation-repository plan surface |
| 5.2 | Live session listing + y/N lifecycle guard before interrupting live sessions | `gateway/session_live_listing.py`, `gateway_lifecycle_guards` | DEFERRED — belongs to the gateway delivery phase (H9.5) |
| 5.3 | Session onboarding flow | `agent/onboarding_session.py`, `gateway/session_onboarding.py` | DEFERRED — TUI/web first-run surface; no storage or runtime contract to port first |
| 5.4 | Session switch / snapshot / worktree CLI commands | `hermes_cli/cli_session_switch.py`, `cli_snapshot.py`, `cli_commands_worktree.py` | DEFERRED — CLI ergonomics over features this branch already ships (`phoenix` has worktree isolation + snapshots in its own surfaces) |
| 5.5 | Guest→account token handoff, plain device login | `hermes_cli/guest_handoff.py`, auth commits | EXCLUDED — Nous account system, vendor-specific |
| 5.6 | Connector data-use routing (no-training results to qualifying endpoints) | `tools/connectors/data_use.py` | EXCLUDED — Nous-endpoint-specific consent routing |
| 5.7 | Config v52 browser.* migration, config-key notices, migrations browser | `hermes_cli/config_migrations*` | EXCLUDED — Hermes-specific config-history mechanics; Phoenix config validates at load |
| 5.8 | Kanban worker log, model-picker usage, plugin choice prompts, WhatsApp web session | `hermes_cli/kanban_worker_log.py` et al. | DEFERRED — desktop/messaging-surface ergonomics; no agent-core contract |
| 5.9 | Plugin catalog entries (≈40 new), desktop catalog redesign, Store/release/Nix/pm | `plugin-catalog/`, `desktop/`, `pm/` | EXCLUDED — content, packaging and installer concerns (per the program's standing exclusions) |
| 5.10 | `toolset_distributions.py` (toolset shipping metadata) | repo root | EXCLUDED — distribution metadata for Hermes's installer; Phoenix assembles toolsets from the live registry |
| 5.11 | Detached-results/readpool/WAL state-layer refactor (`hermes_state_*` splits) | `hermes_state_*.py` | EXCLUDED — an internal file-layout refactor of Hermes's Python state layer; Phoenix's storage crates already have their own boundaries, and the SurrealDB engine gives it read pooling, WAL and detached reads natively |

---

## What this branch delivers (summary)

1. **Delegation v3 in Rust** — provider trait + registry + bundled default backend,
   fail-closed status, the full per-task route pipeline (declared parameters,
   enum enforcement, route cleaning, effort validation, fallback inheritance,
   per-task refusal isolation), service tiers, session pinning with one-shot
   rebuild, route reporting in child results, `[delegation]` config with Hermes
   defaults, and the `/api/delegation` routing surface.
2. **A new SurrealDB repository** — `delegation_repository` (trait in
   `phoenix-storage`, SurrealDB adapter over the `delegation_route` table with
   record links and cascades, wired into `SurrealRepositories` and the API
   `Extras`): the durable per-task route audit trail, which upstream Hermes does
   not persist at all.
3. **MCP metering** — declared per-tool costs, per-chat spend limits with
   check-and-book/refund and the exact refusal wording, on `McpServerConfig`.
4. **Live MCP progress** — `notifications/progress` → throttled `tool.progress`
   run events with the upstream payload shape.
5. **Browser URL policy** — the upstream private-address/metadata/secret floors
   on every browser navigation (closing a real gap: Phoenix's browser checked
   only the URL scheme).
6. **Usage gauges + token memo** — provider-neutral window-gauge parsing and the
   bounded token-estimate memo.

Every ported row keeps the upstream constants and strings (adapted only where a
Hermes command name appears: `hermes` → `phoenix`). Exclusions follow the
program's standing rules: vendor plumbing, packaging, and content — never agent
capability — are what we leave behind.

---

## 7. Beyond parity — where Phoenix is deliberately better than Hermes

Parity is the floor, not the goal. These are the places this branch does more
than upstream, plus the sequenced plan for the next advantages. Each landed row
says where the capability lives; each planned row names its seam.

### Landed on this branch

| # | Advantage over Hermes | Where |
|---|---|---|
| B.1 | **The delegation route audit is durable.** Hermes reports the route in the child's result and drops it; Phoenix writes one owner-scoped SurrealDB row per delegated task (`delegation_route`, record links, cascade on run/thread delete) with dispatch→settle lifecycle, refusals included. `GET /api/runs/{id}/delegations` answers "what route did this child take?" weeks later. | `phoenix-storage-surrealdb/src/delegation_repository.rs` |
| B.2 | **Misconfigured metering fails closed at load.** Hermes parses cost tables lazily at call time; Phoenix validates every `tool_costs`/`spend_limit`/`cost_unit` in `Config::validate`, so a malformed table is a startup error, not a server that quietly stopped gating. | `phoenix-config` `Config::validate` |
| B.3 | **Ad-hoc endpoints are refused, not ignored.** A delegation route carrying `base_url`/`api_key`/`request_overrides` — fields Phoenix's router cannot honor — refuses that task with the reason, instead of running the child on a route the operator cannot see (the upstream behaviour when a provider returns an endpoint Phoenix does not serve). | `phoenix-agent/src/delegation.rs::route_one` |
| B.4 | **The spend tally is observable.** `GET /api/mcp/spend?server=&session=` reports booked, limit and unit per server; Hermes's tally is process-internal. | `phoenix-api/src/routes/delegation.rs` |
| B.5 | **The URL policy floor covers every navigation.** Hermes pre-scans `browser_exec` expressions; Phoenix applies the metadata/private/secret floors inside `Browser::navigate` itself, so every browser tool (`navigate`, and anything built on it) inherits them with no per-tool wiring to forget. | `phoenix-tools/src/url_policy.rs` |
| B.6 | **Owner-scoped everything.** The new audit surfaces ride Phoenix's identity model (`scoped_to(owner)`), so a multi-tenant server keeps one account from reading another's routes or spend. Hermes is single-user by construction. | `DelegationRepository::scoped_to` |

### Planned next advantages (the "better than Hermes" roadmap)

| # | Advantage | Seam it lands on | Why Hermes cannot match it cheaply |
|---|---|---|---|
| B.7 | **Spend ceilings as durable per-thread budgets** — persist the MCP tally per thread in the new repository, so a resumed conversation keeps its budget across restarts. | `delegation_route`'s sibling table or a `mcp_spend_ledger` table in the same schema revision | Hermes's tally is in-memory per process by design |
| B.8 | **Route replay** — reconstruct any run's full delegation topology (backend, provider, model, tier, refusal reasons) from the audit rows for postmortems, joining `run_event`s. | SurrealQL graph walk over `delegation_route → run` links | No upstream audit rows exist to walk |
| B.9 | **Service tiers on the wire** — thread the parsed `service_tier` through `ModelRouter` request overrides (`service_tier`/`speed`, incl. stripping on retry), completing 1.21 with provider-offer checks per profile. | `phoenix-models/src/router.rs` request build | Upstream keeps this in provider plugins; Phoenix can central it for every profile at once |
| B.10 | **Gauge-aware turn gating** — when a provider reports window gauges (B.6 parse layer), steer model selection away from a full window before the request fails, in the router's fallback chain. | `phoenix-models/src/gauges.rs` + `router.rs` | Requires the neutral gauge layer upstream does not have |
| B.11 | **Delegation backends as plugins** — register additional `DelegationProvider`s (model-map, profile-routes) through the process-isolated plugin host, with the registry already keyed for it. | `phoenix-plugins/src/host.rs` ↔ `delegation::global_registry()` | Upstream's providers load Python in-process; Phoenix's host keeps isolation |
| B.12 | **Surreal-native route analytics** — `SELECT` over `delegation_route` joined with `run` cost columns: cost per backend, refusal rate per backend, tier distribution. | one SurrealQL view + `/api/delegation/stats` | Needs the durable audit (B.1) only Phoenix has |

The plan follows the parity program's rules: one seam per row, a test per row,
fail closed, and no vendor plumbing.

---

## 8. Phase 2 — Self-Review v2: the turn scorecard loop (implemented)

The self-improvement work continued in
[`SELF_IMPROVEMENT_MASTERY_PLAN.md`](SELF_IMPROVEMENT_MASTERY_PLAN.md), built
on the complete read of Hermes's self-improvement runtime. Phase 1 is
implemented on this branch:

| # | Feature | Hermes source | Phoenix target | Status |
|---|---|---|---|---|
| 8.1 | Turn scorecards: verdict + three efficacy scores + what worked/failed + next-turn improvement, per reviewed turn | — (C.1: no structured post-turn verdict exists upstream) | `phoenix-storage/src/scorecard_repository.rs` (trait + types; **SurrealDB-only store** per the storage rule) | IMPLEMENTED (parse/clamp tests) |
| 8.2 | SurrealDB scorecard store (`review_scorecard` table, CHANGEFEED, owner indexes) | — (C.2: upstream persistence is file-shaped JSON) | `phoenix-storage-surrealdb/src/scorecard_repository.rs` + `schema.rs`; wired into `SurrealRepositories` | IMPLEMENTED (in-memory round-trip test) |
| 8.3 | The scorecard judge: fail-open auxiliary call, independent of the learning fork, `[learning] scorecards_enabled` (default off) | `background_review.py` (fork) — exceeded: upstream never scores the turn | `phoenix-agent/src/scorecard.rs` + `file_turn_scorecard` | IMPLEMENTED (parse/clamp tests) |
| 8.4 | The self-awareness surface: rolling efficacy, the live next-turn improvement cue, staged proposals, learning posture, delegation picture | — (C.5: no aggregate self-view upstream) | `phoenix-api/src/routes/self_status.rs`: `GET /api/self/status`, `GET /api/threads/{id}/scorecards` | IMPLEMENTED |
| 8.5 | Phases 2–5 (improvement nudges riding the next turn, efficacy-linked curation, temporal learning graph, goal+scorecard roll-up, evolution consuming ineffective turns) | — | sequenced in the mastery plan | PLANNED |

---

## 9. Phase 3 — the full capability audit (every major Hermes capability vs Phoenix)

A complete source-level read of Hermes v0.22.5's runtime and interaction
families, mapped against Phoenix. Status: `MATCHED` (Phoenix has the
capability), `BEYOND` (Phoenix strictly exceeds it), `NEW` (implemented in
this phase), `GAP-DEFERRED` (named, sequenced, not built).

| Family | Hermes contract (source) | Phoenix | Status |
|---|---|---|---|
| **Bot mode / teammates** | eternal "Bot Chat" sessions per profile, `message_agent` DMs, capability-epoch prompt invalidation (`tools/bot_mode_*.py`) | workforce bots + per-bot delegation tools + channels/DMs | MATCHED (the roster is bot-registry based; epoch invalidation rides the per-turn toolset rebuild) |
| **Subagents / delegation** | tasks/goal/context/output_schema/groups; depth-derived roles; background completion queue; per-child budgets (`delegate_tool*.py`, `async_delegation.py`) | delegation v3 + routes + tiers + batch groups + background queue + per-child budget + worktree isolation + heartbeats + the durable route audit Hermes lacks | BEYOND (§1, B.1) |
| **Deep research** | none — composed from web_search/web_extract + the grounded-citations skill; no engine | `phoenix-research`: five bounded stages (discovery, evidence, adversarial contradiction, fact verification, synthesis) with deterministic `[S1]…` anchors and per-source verification status, plus the adversarial `Council` | BEYOND (a real engine vs composed prompts) |
| **Kanban boards** | 15 verbs, review flow, worker log, CAS fences (`kanban_tools.py`) | 13 tools + CLI + review flow + attachments; the board never declares a card complete | MATCHED |
| **Goal loop ("Ralph")** | 4-verdict judge, WAIT directives, gates-before-judge, 20-turn budget (`goals.py`) | 3-verdict fail-open judge + deterministic acceptance recipes + turn budget | MATCHED (core loop); WAIT/BLOCKED directives GAP-DEFERRED |
| **Skills** | tiers, quarantine, staged writes + ledger, curator, optional-skills loader | skill library + staging + ledger + curator + usage telemetry | MATCHED |
| **Browser use** | v0.22.5 **removed** the action tools: one `browser_exec` (Python-in-browser-harness) + `browser_cdp` + dialog tool + session v2 layers | 15 CDP action tools + the URL policy floors (§3) + a read-only raw CDP escape hatch | BEYOND (a real action model vs a code-injection harness — Phoenix refuses in-page script execution on purpose) |
| **Computer use** | `computer_use` via cua-driver: SOM/vision/AX capture, coordinate + element actions, blocked keys, approval gates (`tools/computer_use/`) | `computer.rs` decision layer (sentinel + semantic index + re-observation; no coordinates, no typed text, no raw keys **by construction**) + the NEW Windows backend: window enumeration observation, BMP screenshot, SendInput for click/right-click/hover/focus/scroll/clipboard-paste, window allowlist, opt-in config | NEW — stricter than upstream: the model cannot leak an address because the action type has no address field |
| **Vision / media** | `vision_analyze` (region crop, native-or-aux, embed budget), `video_analyze`, image gen/edit, TTS/STT | `vision_analyze` native inline (accepts BMP for desktop screenshots), image gen + edit, TTS/STT | MATCHED (region crop + history embed budget GAP-DEFERRED; video_analyze GAP-DEFERRED) |
| **Web** | 11 provider plugins + rescue ring + TTL memo; extract 5-URL/head+tail | web_search (keyless DDG + endpoint) + web_extract with private-address floors + spill | MATCHED (provider registry GAP-DEFERRED; Phoenix is keyless-first by design) |
| **Code execution** | persistent kernels; the code CAN call agent tools (`hermes_tools`) | Code Mode (the model writes a program that calls the tools) + `execute_code` fresh-process Node/Python | MATCHED (kernel persistence across calls GAP-DEFERRED; tools-in-code exists as Code Mode) |
| **Connectors** | `manage_connections` hosted accounts + MCP install; data-use governance | EXCLUDED (vendor account plumbing) — MCP servers carry integrations instead | EXCLUDED |
| **MCP client** | stdio+HTTP+SSE, OAuth, sampling, elicitation, trust tiers, costs, events, keepalive | stdio + costs + spend limits (§2) + live progress (§2.6) + the NEW trust tiers: `trust = "untrusted"` fails closed on any tool without `readOnlyHint: true` | MATCHED core + NEW trust tier; HTTP/SSE transports + OAuth + sampling GAP-DEFERRED |
| **Curator / self-improvement** | file-shaped telemetry; idle-based staleness | turn scorecards + `/api/self/status` + the mastery plan's efficacy-linked phases | BEYOND (§8) |

### Phase 3 implementation notes

* `computer_observe` / `computer_act` (privileged, opt-in `[tools]
  computer_control`, paste needs `computer_allow_paste`, window allowlist
  `computer_allowed_windows`): observe returns the numbered window elements +
  a fresh sentinel (+ optional BMP screenshot under `.phoenix/outputs/`,
  viewable by `vision_analyze`); act resolves the model's semantic element
  action against a **fresh** capture — stale sentinel, gone element,
  non-actionable element, off-allowlist window: all refused, and a refusal is
  reported as a refusal. The backend is Windows (`computer_windows.rs`, raw
  FFI, no new dependencies); other platforms keep the fully-tested decision
  layer and report that no backend is compiled in. The deliberate deltas vs
  upstream's `computer_use`: no coordinate actions, no raw key actions, no
  model-typed text — the type system forbids them.
* MCP trust tiers: `trust = "untrusted"` on a server gates every tool whose
  annotations do not declare `readOnlyHint: true` (missing annotations count
  as write-capable, because discovery-time hints are not proof). The refusal
  names the operator fix; `trust = "full"` (the default) is unchanged.
