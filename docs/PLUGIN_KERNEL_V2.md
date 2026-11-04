# Phoenix plugin kernel v2: reversible effects, typed events, capability seams

**Date:** 2026-11-01
**Scope:** `crates/kernel/phoenix-plugin-sdk`, `crates/kernel/phoenix-plugins`
**Status:** implemented and tested (see [Verification](#verification)); the *absence* list in
[Not implemented](#not-implemented) is part of the contract.

This document describes the kernel primitives added to make "everything is a plugin" a
supportable claim rather than an aspiration. It records what was built, what it replaces, what it
deliberately does not do, and the migration path for the core subsystems that are still hard-wired.

---

## 1. Why the previous kernel was not enough

Before this change a plugin could register a service and a tool and implement `deactivate`. That
is sufficient for "plugins add capabilities". It is not sufficient for "the product is composed of
plugins", because three things were missing:

1. **Teardown depended on the plugin's own correctness.** `deactivate` was a promise. A plugin
   that panicked, forgot, or implemented it badly left services, listeners and background state
   behind. The host had no record of what a plugin had registered, so it could not reverse it.
2. **There was no interception seam.** A plugin could *add* a tool but could not observe or
   modify a turn, a tool call, or a model request. Extension stopped at the catalogue.
3. **"Swappable" was a config guess.** Services were resolved by name with duplicate rejection,
   but nothing recorded that a capability *has* one provider and *these* consumers, so a
   provider swap could only be validated at the call site, at runtime, by failing.

## 2. What DeepSeek Harness actually does

Primary source: [`deepseek-harness/docs/architecture.md`](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/architecture.md)
(read 2026-11-01). Its composition framework is Cordis, and the relevant sentences are:

> "plugins contribute services, typed events, and reversible effects to a shared context. Every
> part of the product is a plugin, including the model adapter, the tool registry, the session log,
> and the agent loop itself, so each is replaceable from configuration."

> "There is no privileged core to patch: you extend dsh by mounting a plugin beside the others,
> and registrations are effects that unwind when their plugin unloads."

> "A **seam** is a swappable capability with three roles: a **Service Definition** declaring the
> interface, a **Service Provider** implementing it, and a **Consumer** using it … one role alone
> is not a seam; adding a capability means designing all three."

Composition is layered configuration, not code:

> "Layers apply to an empty entry list in this order: each bundle in the profile's listed order,
> then the profile's `cordis.patch.yml`, then the home-level one, then any `--patch` overlay. A
> patch targets a row by id and replaces its whole config, or inserts new rows."

Event dispatch is deliberately not uniform:

> "`agent/pre-step`, `agent/request`, `llm/stream`, and the three `tools/*` events are waterfalls,
> whose listeners must call `next()` to delegate; `agent/turn-stopping` is serial and has no
> `next()`."

And it separates durable facts from live process-local frames: session events are "durable facts
appended to the log", agent events "carry a live `Agent`", capability events "attach policy and
adapters to a seam … without importing the loop".

Phoenix's kernel adopts the three Cordis primitives — **reversible effects, typed events with an
explicit delegation rule, and three-role seams** — and not its TypeScript implementation, its
package layout, or its compatibility surface.

## 3. What was built

### 3.1 Reversible effects (`phoenix_plugin_sdk::effects`)

A plugin records every registration with the disposer that reverses it:

```rust
let id = context.record_effect(
    EffectKind::EventListener,
    "turn-end listener",
    Some(Box::pin(async move { registry.remove(name); Ok(()) })),
)?;
```

`EffectJournal` guarantees:

| Property | Behaviour |
| --- | --- |
| Order | Reverse registration order (LIFO): later effects may depend on earlier ones. |
| Ownership | The host unwinds; the plugin's `deactivate` is not trusted to do it. |
| Attribution | Every effect carries plugin id, kind and label, so inventory and failures name an owner. |
| Bounds | `max_effects_per_plugin` and `max_effects_total`; exceeding either is a `ResourceLimit`. |
| Budget | The whole unwind shares one deadline (the remaining shutdown budget), so many slow disposers cannot extend shutdown. |
| Isolation | A disposer that panics, fails, or times out is reported per effect and does not abort the rest of the unwind. |
| Re-entrancy | Entries are removed *before* their disposers run, so a disposer that registers a replacement does not corrupt its own unwind. |

`forget_plugin` exists only for host death, where no future can be awaited; a normal unload must
never use it.

### 3.2 Typed events (`phoenix_plugin_sdk::events`)

```rust
impl PluginEvent for TurnDecision {
    const NAME: &'static str = "agent/pre-step";
    const DISPATCH: Dispatch = Dispatch::Waterfall;
}
```

| Dispatch | Semantics | On listener failure |
| --- | --- | --- |
| `Broadcast` | The fact reaches every listener. | Recorded; remaining listeners still run. |
| `Waterfall` | A decision is in flight; the chain continues only when a listener calls `forward.proceed()`. | Stops the chain and is reported; a failure is never treated as approval. |
| `Serial` | Ordered delivery, no delegation concept. | Recorded; remaining listeners still run. |

A waterfall listener that returns without delegating has **intercepted**, and `PublishOutcome`
names it (`intercepted_by`). `may_proceed()` is false when anything intercepted or failed, so the
host's own operation has one obvious gate. Delivery order is `(order, plugin id)` — deterministic
across runs. One publish shares one wall-clock budget.

**Relationship to the subsystems that already existed** — these are different mechanisms, and
conflating them would be a design error:

| Subsystem | Answers | Lifetime |
| --- | --- | --- |
| `phoenix-events` | What happened, in what order, who may see it | Durable log, cursors, audit |
| `phoenix-hooks` | What did an operator's allowlisted command decide | External process, fixed catalogue |
| `phoenix_plugin_sdk::events` (new) | Which in-process plugin may observe or intercept this step | Process-local, reversible |

This is the same split DeepSeek draws between durable session events and live `agent/*` frames.
The kernel bus is **not** a durable log and must not be used as one: anything that has to survive
a restart belongs in `phoenix-events` / the session store.

### 3.3 Capability seams (`phoenix_plugin_sdk::seams`)

Definitions are host-owned; plugins take roles.

```rust
host.kernel().seams.define(SeamDefinition::new("verifier", 1, "checks a finished turn"))?;
// in a plugin's activate():
kernel.seams.provide("verifier", context.plugin_id())?;
kernel.seams.consume("verifier", context.plugin_id())?;
```

| Rule | Why |
| --- | --- |
| A definition must exist before any role names it | A typo is not a new capability. |
| Exactly one provider per seam | A second provider is a conflict, not a precedence puzzle. |
| Re-providing from the same plugin is idempotent | A retried activation is harmless. |
| A consumer without a provider is reported (`dangling()`), never defaulted | A silently missing verifier is worse than a refused boot. |
| Contract version is checked | Changing a seam's shape is a version bump, not a silent break. |
| `release_plugin` removes both roles | Unmount cannot leave a phantom provider. |

## 4. Lifecycle guarantees

```
mount      preflight graph, grants, settings  → activate dependencies first
           on failure: unwind the failed plugin, then every activated plugin in reverse
unmount    deactivate → owned tasks/cleanups → kernel release → service/tool removal
           kernel release = effects (LIFO) → seam roles → event listeners
drop       scopes discarded, kernel bookkeeping forgotten (no future can be awaited)
```

The order is deliberate: `deactivate` runs *before* kernel release, so a plugin's own cleanup can
still see its registrations and dispose of them in its own idiom. Whatever it leaves, the kernel
then removes. A plugin that implements nothing still cannot leak a listener or a seam role.

`PluginHost::kernel()` exposes the same kernel the plugins were given, so status endpoints and
tests observe one source of truth instead of a parallel inventory.

## 5. Parity with DeepSeek Harness

| Cordis concept | Phoenix now | Status |
| --- | --- | --- |
| Reversible effects that unwind on unload | `EffectJournal`, host-invoked on unmount and rollback | **Implemented** |
| Typed events, broadcast/waterfall/serial | `EventBus` with explicit `Forward` delegation | **Implemented** |
| Waterfall `next()` delegation rule | `Forward::proceed()`; silence means interception | **Implemented** |
| Three-role capability seams | `SeamRegistry` (definition/provider/consumer) | **Implemented** |
| No privileged core; everything replaceable | Core crates still hard-wired; seams exist but unused by them | **Not yet** |
| Profiles, bundles, ordered patch layers | `PluginComposition` (profile/bundles/overlays, enable/disable/settings/order) | **Partial** |
| Patch "inserts new rows" | Not supported; patches cannot add a plugin | **Missing** |
| HMR (config-level reload) | Composition applied at boot only | **Missing** |
| Durable session log + live agent events split | `phoenix-events` (durable) vs kernel bus (live) | **Present, different origin** |

## 6. Not implemented

Stated plainly, because a plugin platform that overstates its boundary is worse than one with a
smaller boundary:

1. **No sandbox change.** Process plugins and declarative packages do not get the kernel, and
   their declared `permissions` are still metadata, not OS-enforced grants. The WASM runtime
   remains the researched direction; nothing here narrows a malicious plugin's authority.
2. **The kernel is in-process only.** A linked (Rust) plugin gets it. `StdioTransport` plugins and
   declarative HTTP packages do not, so a third-party plugin cannot contribute an event listener
   or a seam role yet.
3. **No hot reload.** Composition patches are validated and applied at boot. There is no
   watch-and-reapply loop, and no safe native unload (which is why process respawn or wasm
   instance replacement is the only credible path).
4. **No signature verification.** The catalog pins a tree by SHA-256, which makes an entry
   *reviewable*, not *authenticated*. There is no publisher key, no detached signature, no
   revocation.
5. **No UI contributions.** Plugins cannot declare a view, route or panel; the frontend surface
   list is still hand-wired.
6. **No kernel inventory on the API.** `/api/plugins` reports activation status only; effects,
   listeners and seams are visible in-process but not yet published.
7. **No core subsystem has been converted.** The seams in §7 are proposed, not done.

## 7. Migration matrix (proposed)

Each row is a capability that should become a seam. "Definition owner" stays host code; the
provider is what becomes swappable. Authorization and persistence ownership must not move with it.

| Seam | Definition owner | Today's provider | Consumers | Must not move |
| --- | --- | --- | --- | --- |
| `models.adapter` | `phoenix-models` (provider-independent LLM abstraction, adapters, routing, usage) | built-in adapters | `phoenix-agent`, `phoenix-brain`, `phoenix-orchestrator` | credential handling, usage accounting |
| `memory.backend` | `phoenix-memory` (records, hybrid retrieval, consolidation, budgeting) | SurrealDB-backed store | agent loop, API, extraction jobs | durability, tenant scoping |
| `storage.primary` | `phoenix-core` repository traits | `phoenix-storage-surrealdb` | every repository consumer | migrations, owner scoping |
| `scheduler.jobs` | `phoenix-scheduler` (durable jobs, at-most-once dispatch) | built-in loop | automations, proactive, cron | at-most-once guarantee |
| `sandbox.backend` | `phoenix-sandbox` policy | bwrap / Seatbelt / Windows helper | `phoenix-unified-exec`, tools | policy decision, denial classification |
| `skills.registry` | `phoenix-skills` (SKILL.md parsing, validation, install) | built-in installer | agent prompt assembly, CLI | validation rules |
| `subagent.provider` | `phoenix-subagents` (budgets, lifecycle, lineage) | built-in spawner | orchestrator, swarm | budget enforcement, lineage |
| `verifier` | completion gate | `phoenix-evals` harnesses (evaluation runs) | agent turn close, API | gate authority |

The first row is the reference migration: it is the seam DeepSeek names first ("the model adapter"),
it has a small typed interface, and its consumers are already behind a trait.

## 8. Writing a plugin against the kernel

```rust
#[async_trait]
impl PhoenixPlugin for MyPlugin {
    fn manifest(&self) -> PluginManifest { /* id, version, capabilities */ }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let kernel = context.require_kernel().map_err(|e| e.to_string())?;

        // Depend on a capability rather than on a concrete crate.
        kernel.seams.consume("verifier", context.plugin_id())
            .map_err(|e| e.to_string())?;

        // Observe a step. The host removes this listener on unmount.
        kernel.events.subscribe(Arc::new(MyListener { id: context.plugin_id().into() }))
            .map_err(|e| e.to_string())?;

        // Anything with an external side effect gets an explicit disposer.
        let handle = start_background_indexer();
        context.record_effect(
            EffectKind::Task,
            "indexer",
            Some(Box::pin(async move { handle.stop().await; Ok(()) })),
        ).map_err(|e| e.to_string())?;
        Ok(())
    }
    // deactivate may be omitted: the kernel still reverses the three registrations above.
}
```

## 9. Verification

```powershell
cargo test -p phoenix-plugin-sdk -p phoenix-plugins --offline
```

Covered by unit tests in the new modules and by `crates/kernel/phoenix-plugins/tests/kernel.rs`:

| Behaviour | Test |
| --- | --- |
| LIFO unwind | `effects::tests::effects_unwind_in_reverse_registration_order` |
| Per-plugin isolation | `effects::tests::unwinding_one_plugin_leaves_another_plugins_effects` |
| Panic isolation | `effects::tests::a_panicking_disposer_is_reported_and_does_not_stop_the_unwind` |
| Budget enforcement | `effects::tests::a_hanging_disposer_is_bounded_by_the_whole_unwind_budget` |
| Re-entrant registration | `effects::tests::an_effect_recorded_during_unwind_survives_the_unwind` |
| Waterfall delegation | `events::tests::a_waterfall_runs_every_listener_that_delegates` |
| Interception is explicit | `events::tests::a_waterfall_listener_that_does_not_delegate_intercepts_the_chain` |
| Failure ≠ approval | `events::tests::a_failed_waterfall_stage_stops_the_chain_and_is_not_treated_as_approval` |
| Broadcast survives a failure | `events::tests::a_broadcast_delivers_to_every_listener_despite_one_failing` |
| Listener removal on unmount | `events::tests::unmounting_a_plugin_removes_only_its_listeners` |
| Single-provider rule | `seams::tests::a_second_provider_is_a_conflict_and_the_same_provider_is_idempotent` |
| Dangling consumer reported | `seams::tests::a_consumer_without_a_provider_is_reported_not_defaulted` |
| Host unwinds without `deactivate` | `tests/kernel.rs::unmount_reverses_registrations_a_plugin_never_cleaned_up` |
| Rollback reverses activation | `tests/kernel.rs::a_failed_activation_rolls_back_the_kernel_of_earlier_plugins` |

## 10. Next steps, in order

1. Publish kernel inventory on `/api/plugins` (effects, listeners, seams, dangling seams), so an
   operator can see composition instead of trusting it.
2. Convert `models.adapter` to a seam end-to-end — the reference migration, and the one that
   proves "provider swap changes the product".
3. Composition parity: patches that *insert* a row, and the full layer order
   (bundles → profile → host → overlay) with the same durability as the existing preflight.
4. Config-level hot reload: watch composition, re-plan, and apply only enable/disable/settings
   changes. Never reload native code.
5. WASM runtime with a versioned WIT ABI, capability-gated host calls, fuel/memory/output budgets,
   and the conformance suite in `docs/PLUGIN_SYSTEM_RESEARCH.md` phase 6 — this, not the manifest,
   is what makes a third-party plugin safe.
6. Publisher signatures (detached, offline-verifiable) on top of the existing SHA-256 pin.
