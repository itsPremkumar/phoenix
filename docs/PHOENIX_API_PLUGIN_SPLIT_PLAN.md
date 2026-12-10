# Phoenix-API Plugin Split Plan — from one 118k-line crate to a kernel + family plugins

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Goal: turn `phoenix-api` (118k lines, one compile unit, one long build) into a
**thin kernel + eight family-plugin crates** that compile in parallel, link
separately, and register through the same plugin-host seam every other
Phoenix capability uses. **Every route moves verbatim — zero features lost.**

---

## Part 1 — Measured current state

| Region | Lines | Files | Notes |
|---|---|---|---|
| `lib.rs` | 10,263 | 1 | AppState (≈40 fields), agent-turn execution, plugin wiring, frontend mount |
| `workforce.rs` | 3,736 | 1 | Bot/swarm HTTP surface |
| `routes/parity` | 33,172 | 32 | Legacy Alpha-parity compatibility surface |
| `routes/company` | 18,029 | 10 | Company OS, apex, workforce |
| `routes/integrations` | 11,708 | 18 | Commands, channels, browser, cron, voice |
| `routes/collaboration` | 10,833 | 15 | Groups, subagents, teams, council |
| `routes/execution` | 8,745 | 16 | Projects, workflows, operations |
| `routes/cognitive` | 8,267 | 11 | Memory, planning, proactive |
| `routes/core` | 5,710 | 9 | Auth, threads, models, sessions, usage |
| `routes/evolution` | 2,984 | 8 | Learning, skills, recipes |
| `routes/governance` | 2,061 | 12 | Audit, estop, invariants |

**Structural findings:**
1. The plugin-per-family pattern **already exists inside the crate** — each
   family has a `PhoenixPlugin` struct (`CollaborationApiPlugin`,
   `CognitiveApiPlugin`, `GovernanceApiPlugin`…) registered through the plugin
   host. The split promotes them into real crates.
2. The blocker is `AppState` — 40+ fields, defined in `lib.rs`, referenced by
   every handler through `crate::AppState`. Family crates cannot depend on
   phoenix-api (circular dependency). **The kernel crate breaks it.**
3. `routes/parity` (33k lines) is the compatibility shim for the legacy Alpha
   Gateway — it is self-contained (json in/out, no agent-runner coupling) and
   is the safest first extraction.

## Part 2 — Target architecture

```
phoenix-api-kernel        (NEW, ~3k lines)
  AppState + accessors, auth types, ownership helpers, response contract
  (success/failure/approval_required), http_security, frontend mount.
  Depends on: phoenix-storage-surrealdb, phoenix-config, phoenix-core,
  phoenix-security, phoenix-models, phoenix-agent (AgentRunner), phoenix-plugins.

phoenix-api-fleet         (NEW)  ← workforce.rs + bot roster/kill-switch routes
phoenix-api-company       (NEW)  ← routes/company (apex, workforce, companies, blueprints)
phoenix-api-parity        (NEW)  ← routes/parity (the 33k-line compatibility surface)
phoenix-api-collaboration (NEW)  ← routes/collaboration (+ live hub)
phoenix-api-cognitive     (NEW)  ← routes/cognitive
phoenix-api-execution     (NEW)  ← routes/execution + workspace_fs
phoenix-api-integrations  (NEW)  ← routes/integrations (commands, fleet handlers, channels)
phoenix-api-governance    (NEW)  ← routes/governance + evolution
phoenix-api-core-routes   (NEW)  ← routes/core (auth, threads, models, sessions)

phoenix-api               (SLIM ~8k lines)
  Kernel construction (the 40-field AppState build), family plugin
  registration, plugin-host mount, frontend serving, security headers.
  Depends on: kernel + the eight family crates + plugin sdk.
```

Each family crate exposes:
```rust
pub struct FamilyApiPlugin { … }                    // PhoenixPlugin impl
impl PhoenixPlugin for FamilyApiPlugin {
    async fn activate(&self, ctx) { ctx.register_required_route("/api", router(state)) }
}
```
…using the same `register_required_route` seam the work plugins already use,
so the plugin host owns mounting, auth and health for every family.

## Part 3 — The kernel split (the one hard part)

### K1 — AppState moves to the kernel crate verbatim
All 40+ fields, every accessor, and the two impl blocks move unchanged. The
family crates `use phoenix_api_kernel::AppState;` — handlers compile
unmodified because the type is the same name via re-export
(`phoenix-api` re-exports `pub use phoenix_api_kernel::AppState;`).

### K2 — The two truly global pieces stay in the kernel
- The **agent-turn executor** (`lib.rs` prompt-command path, ~2k lines): the
  prompt commands (`/plan`, `/review`, `/research`…) run real agent turns.
  This moves to the kernel as `kernel::execute_agent_turn(...)` — every
  family that needs it calls the kernel, never the reverse.
- **Ownership** (`memory_owner_for_principal`) and the response contract
  (`success`/`failure`/`approval_required`).

### K3 — What the assembler keeps
- The AppState **construction** (the 300-line store→repositories→services
  fold) — only phoenix-api knows the full composition graph.
- Plugin registration order (kernel routes first, family plugins after).
- Frontend static serving, security headers, CORS.

## Part 4 — Migration waves (each wave compiles + tests green before the next)

| Wave | Move | Lines | Risk | Gate |
|---|---|---|---|---|
| **W0** | Create `phoenix-api-kernel`; move AppState + accessors + auth + ownership + response contract; phoenix-api re-exports | ~13k | **Highest** — every import path shifts; mitigated by `pub use` re-exports so handlers change nothing | `cargo check -p phoenix-api` + full test suite |
| **W1** | `phoenix-api-parity` — move `routes/parity` verbatim (32 files). Self-contained; only AppState import | ~33k | Low | parity route contract test (`tests/unit/rust-route-contract.mjs`) |
| **W2** | `phoenix-api-company` — move `routes/company` (10 files) | ~18k | Low | company E2E walkthrough |
| **W3** | `phoenix-api-integrations` — move `routes/integrations` incl. the fleet command module + always_on | ~12k | Low | `/api/commands` catalog test |
| **W4** | `phoenix-api-collaboration` + `phoenix-api-cognitive` — 26 files | ~19k | Low | groups/polls/rooms walkthrough |
| **W5** | `phoenix-api-execution` + `phoenix-api-governance` + `phoenix-api-evolution` | ~14k | Low | projects/workflows walkthrough |
| **W6** | `phoenix-api-fleet` — move `workforce.rs` (the 60-handler bot surface) | ~4k | Medium — bot routes touch every subsystem | fleet E2E |
| **W7** | `phoenix-api-core-routes` — auth/threads/models/sessions (last: highest coupling to the kernel) | ~6k | Medium | auth + threads E2E |
| **W8** | Slim phoenix-api to the assembler; delete moved code | −80k | — | full build + E2E |

**Why W0 first**: the kernel is the only structural change; every later wave
is a verbatim file move plus a one-line module declaration. If W0 passes the
full test suite with zero behavior change, every later wave is mechanical.

## Part 5 — The payoff

| Metric | Today | After W8 |
|---|---|---|
| phoenix-api compile | ~7 h (one unit, swap death) | **~20–30 min** (thin assembler) |
| Touch one family → rebuild | whole crate recompiles | only that family crate recompiles |
| Parallel compile | impossible (one crate) | 8 family crates build concurrently |
| Binary/link size | one giant rlib | split rlibs, lld links them in parallel |
| New contributor onboarding | 118k-line crate | ~15k-line family crate |
| Plugin gating | compile-time only | a family can be disabled by not registering its plugin |

## Part 6 — Safety rules

1. **Verbatim moves** — files move with `git mv`; the only edits are import
   paths (`crate::AppState` → `phoenix_api_kernel::AppState`) and module
   declarations. No logic edits inside a wave.
2. **One wave per commit** — compile + full test suite green before the next
   wave starts; a red wave is reverted, not debugged in place.
3. **No route changes** — paths, payloads, status codes and the Alpha
   response contract are frozen for the duration of the split.
4. **Arch gates updated once** (after W0) to teach them the kernel crate is
   the storage-touching exception — then re-verified per wave.
5. **The frontend never notices** — same origin, same paths, same payloads.
