# Bot-mode ownership

A bot is a durable agent persona row plus a set of resources keyed by its
durable bot id. Two mechanisms keep one bot's resources away from another:

1. **Owner scoping at storage.** Bot repositories are constructed with an
   `owner_id`; `scoped_to(owner)` returns a repository whose queries filter on
   that owner (`SurrealBotRepository` in
   `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs`).
2. **Per-bot specialization at the turn.** The host turns one `BotRow` into one
   `AgentRunner` via `specialize_for_bot`, which applies that bot's model,
   skill allowlist, toolsets, budget and memory scope
   (`crates/plugins/agents/phoenix-agent/src/lib.rs`).

This page is written from source; each row names the owner key the code uses and
where it lives.

## Ownership contract

| Resource | Owner key in code | Isolation rule | Code |
|---|---|---|---|
| Profile and lifecycle | `bot` row id, unique `(owner_id, name)` | Bot repositories are owner-scoped (`scoped_to`); API helpers resolve a bot id or name inside the caller's owner scope before reading per-bot resources | `bot_repository.rs` (`SurrealBotRepository { owner_id }`, `scoped_to`); `0004_core.surql` (`bot_owner_name` unique index); `company_workforce.rs` (`bot_for_owner`) |
| Profile history | `bot_profile_revision` / `bot_profile_proposal` rows carrying `bot_id` | Revision index is `(owner_id, bot_id, revision)`; proposals are listed per owner and bot | `0004_core.surql`; `bot_repository.rs` (revision and proposal methods) |
| Model | `bot.model`, plus `bot_model_config` keyed `(owner_id, bot_name)` | Resolution precedence is request → `bot.model_config` → `bot.model` → custom agent → default; no bot reads another's row | `crates/plugins/work/phoenix-bot/src/scope/models.rs` (`ResolvedBotModel::resolve`); `bot_config_repository.rs` |
| Selected skills | `bot.skills` | The selection becomes the runner's allowlist (`Option<Vec<String>>`); unrestricted only when the profile explicitly sets `skills_unrestricted` | `crates/plugins/work/phoenix-bot/src/runtime/mod.rs` (`allowed_skills`); `phoenix-agent/src/lib.rs` (`TaskIdentity.allowed_skills`) |
| Authored skills | Workspace root `<skills root>/bots/<bot-id>/` | One workspace per bot id; the shared catalogue walk reserves `bots/` and never descends into it, so an authored skill is discovered for exactly one bot | `crates/plugins/tools/phoenix-skills/src/workspace.rs` (`BotSkillWorkspace::resolve`, `bot_skills_base`); `phoenix-skills/src/lib.rs` (`discover_skills` passes `BOT_SKILLS_DIR` as the reserved dir) |
| Memory scope | `metadata.memory_scope` on the bot profile | `bot` (and `private`/`own`) expands to `bot:<bot-id>`; `project:<id>` and `shared:<name>` are applied verbatim; `workspace` only when named. Absent, blank or unrecognized falls back to the private bot scope, never the operator workspace scope | `crates/plugins/work/phoenix-bot/src/scope/memory.rs` (`BotMemoryScope`); `phoenix-agent/src/lib.rs` (`specialize_for_bot` sets `scoped_memory_scope`); `memory_scope()` feeds retrieval, preferences, beliefs and Letta context in the same file |
| MCP servers | `metadata.mcp_servers` on the bot profile | Declaration only: capabilities report it under `declared.mcp_servers` and explicitly do not treat it as a grant. The MCP registry itself is host configuration | `crates/plugins/work/phoenix-bot/src/domain/bot.rs` (`mcp_servers`); `bot_service.rs` (`get_capabilities`); `crates/hosts/phoenix-host-composition/src/lib.rs` (`mcp_servers`) |
| Sandbox policy | Host configuration, carried per turn | Not stored on the bot: the scoped turn carries the host `SandboxPolicy` as `process_policy`. Bot diagnostics compare a bot's toolsets with the host's sandbox mode instead | `crates/plugins/agents/phoenix-agent/src/scoped.rs` (`ScopedAgentTurnRequest::process_policy`); `phoenix-host-composition/src/lib.rs` (`sandbox_policy`, `sandbox_policy_with_proxy`); `crates/hosts/phoenix-api-company-workforce/src/workforce.rs` (sandbox findings) |
| Channel bindings | `BotChannelBinding { bot_id, channel, external_id }` | An external channel identity has at most one owning bot; binding another bot is refused and unbind is owner-checked. Inbound routing asks the table which bot owns the message | `crates/plugins/protocols/phoenix-channels/src/bindings.rs` (`BotBindings`); `manager.rs` (`route_inbound`, `should_answer_for_bot`) |
| Learning ledger | `BotLearningLedger.bots: BTreeMap<bot_id, BotLedger>` | Proposal and revision ids are local to the bot; every lookup happens inside one bot's ledger | `crates/plugins/learning/phoenix-learning/src/bot_ledger.rs` |
| Canonical thread | Thread id derived as UUIDv5 of `bot.canonical_thread.v1:<bot-id>`; the thread row carries `bot_id` | The id is derived, not minted, so restarts and concurrent first reads converge on one thread per bot; another bot derives another id | `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs` (`canonical_bot_thread_id`, `ensure_canonical_bot_thread`); `0004_core.surql` (`thread.bot_id`) |
| Routines | `bot_routine` keyed `(owner_id, bot_name)` | Every read, update and delete filters both owner and bot | `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/bot_config_repository.rs` (`bot_routine` queries); `company_workforce.rs` (routine routes) |
| Inbox and events | Durable bot id (`bot_inbox`, unread count, `bot_events`) | The route accepts an id or name but resolves the bot first, and the message store is keyed by the durable id | `crates/plugins/work/phoenix-bot/src/services/bot_service.rs` (`get_inbox`); `bot_repository.rs` (`bot_inbox_unread_count`, `bot_events`) |
| Settings | `bot_settings` keyed `(owner_id, bot_name)` or `bot_id` | Filtered by owner and bot; deleted with the bot | `bot_config_repository.rs` (settings queries); `bot_repository.rs` (bot delete cascade) |
| Capability scores | `capability_profile` / `capability_record` keyed `bot_name` | Unique index on `bot_name`; records are listed per bot or all | `0009_capability.surql`; `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/capability_repository.rs` |

## The bot turn path

1. The host resolves the `BotRow` inside the caller's owner scope and checks
   eligibility (state dispatchable, not paused, not archived) -
   `crates/plugins/work/phoenix-groupchat/src/bot_turns.rs`
   (`bot_turn_eligibility`).
2. `specialize_for_bot` applies the profile: soul/focus composition, model,
   skills allowlist, subagent allowlist, toolsets, budget, and the memory scope
   key - `phoenix-agent/src/lib.rs`.
3. The turn runs on the bot's thread (canonical thread for chat, deterministic
   room thread for group turns) - `serve.rs`
   (`run_claimed_group_bot_turn`).
4. The reply is admitted through the room admission keyed by
   `(group, message, bot)`, so a drifted key is refused rather than answered -
   `bot_turns.rs` (`validate_admission_key`).

## Isolation proof pattern

New per-bot resources should be proven with the same shape used across the
codebase: create two bots, write the resource through bot A, then read through
bot B and assert absence (and assert presence through A).

```rust
// Arrange: two bots with distinct identifiers.
let alpha = create_bot("alpha").await;
let beta = create_bot("beta").await;

// Act: write the resource as alpha, then read as beta.
write_as(&alpha, resource).await;
let leaked = read_as(&beta, resource).await;

// Assert: beta sees nothing, alpha still sees its own.
assert!(leaked.is_empty(), "bot B must not see bot A's resource");
assert_eq!(read_as(&alpha, resource).await, resource);
```

Existing proofs to copy from:

- Memory scope: `a_codeword_written_in_one_bot_scope_is_invisible_to_another_and_recalled_by_its_owner`
  and `every_declared_memory_scope_variant_is_applied_to_the_turn` in
  `phoenix-agent/src/scoped.rs`.
- Authored skills: `a_bot_workspace_never_sees_another_bots_authored_skill` in
  `phoenix-skills/src/workspace.rs`.
- Channel bindings: `an_identity_has_exactly_one_owner` and
  `unbinding_is_scoped_to_the_owner` in `phoenix-channels/src/bindings.rs`.
- Canonical thread: `a_bots_canonical_thread_id_is_stable_and_bot_specific` in
  `company_workforce.rs`.
- Learning ledger: `bot_b_cannot_see_bot_as_proposal` and
  `promotion_uses_only_the_evaluated_bots_proposal` in `bot_ledger.rs`.

## What is not bot-owned today

- **MCP grants.** A bot may declare `mcp_servers`, but the code exposes that as
  a declaration, not an enforced per-bot grant; MCP servers are configured at
  the host level.
- **Sandbox policy.** It is a host/turn policy, not a bot field. A bot's
  toolsets are checked against the host mode, not against a stored bot policy.
- **Learning ledger persistence.** `BotLearningLedger` is an in-memory,
  per-bot component exported by `phoenix-learning`; no durable store for it is
  wired in this checkout.

## Related documentation

- [`MULTI_AGENT.md`](MULTI_AGENT.md)
- [`MEMORY_SYSTEM.md`](MEMORY_SYSTEM.md)
- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
- [`TOOL_EXECUTION.md`](TOOL_EXECUTION.md)
- [`../user/BOTS_AND_PERSONAS.md`](../user/BOTS_AND_PERSONAS.md)
