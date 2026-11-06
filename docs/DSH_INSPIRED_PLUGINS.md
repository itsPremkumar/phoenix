# DSH-inspired plugin pack

Fifteen linked Rust plugins on branch `feat/dsh-inspired-plugins` (worktree
`.worktrees/dsh-plugins`), porting the DeepSeek Harness durability, seam and
control-plane designs into Phoenix's plugin kernel.

Every crate is additive: the only existing files touched are the workspace
member list and `[workspace.dependencies]` (one entry, for the shared session
format contract). Each plugin implements `PhoenixPlugin`, declares a stable id,
requests only the grants it uses, registers through `PluginContext`, and ships
unit tests.

## Tier 1 - durability and replay

| Crate | Plugin id | What it owns |
|---|---|---|
| `crates/plugins/memory/phoenix-session-format` | `phoenix.session.format` | Versioned session document (v0..v2), adjacent `v0->v1` and `v1->v2` migrations, generation file names, refusal of future generations and of downgrade writes |
| `crates/plugins/memory/phoenix-session-projection` | `phoenix.session.projection` | Pure fold units, consistent-cut snapshots, change feed, out-of-order refusal; built-in todo, turn-outline and tool-ledger units |
| `crates/plugins/memory/phoenix-session-query` | `phoenix.session.query` | Append-only index, filtered paged search, call/result traces, JSONL export, per-family stats, `session_search` and `session_trace` tools |
| `crates/plugins/governance/phoenix-session-policy` | `phoenix.policy.checkpoint` | Turn-boundary checkpoint cadence: write-triggered and periodic rules with a retention cap |

## Tier 2 - control plane

| Crate | Plugin id | What it owns |
|---|---|---|
| `crates/plugins/scheduling/phoenix-jobs` | `phoenix.jobs` | Kind-agnostic job registry, closed lifecycle, bounded retained output, `job_list`, `job_output`, `job_kill` |
| `crates/plugins/delegation/phoenix-subagent-control` | `phoenix.subagent.control` | Roster, parent/child scoping, message queue and drain, interruption; `list_agents`, `send_message`, `interrupt_agent` |
| `crates/plugins/governance/phoenix-settings` | `phoenix.settings` | Schema-declared config fields, defaults -> base -> user resolution, revision-guarded writes, masked secret fields |
| `crates/plugins/governance/phoenix-credentials` | `phoenix.credentials` | `CredentialRef` parsing that rejects pasted secrets, scheme resolver store, redacted `SecretValue` and `CredentialInfo` |

## Tier 3 - safety and policy

| Crate | Plugin id | What it owns |
|---|---|---|
| `crates/plugins/governance/phoenix-session-policy` | `phoenix.policy.sandbox` | Per-session file-effect and execution policy, confined argv, root-bounded writes, fail-closed refusals |
| same | `phoenix.policy.presets` | Preset options over grant sets, selection state, derived custom state |
| `crates/plugins/governance/phoenix-guard` | `phoenix.guard` | Repeated-tool reminder and per-tool timeout ceiling |
| `crates/plugins/governance/phoenix-questions` | `phoenix.interaction.questions` | `ask_user_question` with an answer broker; times out and fails closed |

## Tier 4 - tool surface

| Crate | Plugin id | What it owns |
|---|---|---|
| `crates/plugins/tools/phoenix-spill` | `phoenix.spill` | Spill storage seam and the local provider (session-hashed private directory, exclusive create) |
| same | `phoenix.spill.policy` | Inline-vs-spill consumer that degrades to inline on storage failure |
| `crates/plugins/tools/phoenix-todo` | `phoenix.todo` | `todo_write` whole-list replacement, host-derived scope |
| `crates/plugins/tools/phoenix-lsp` | `phoenix.lsp` | Provider-neutral `lsp` tool with `LSP_UNAVAILABLE` when no provider is selected |
| `crates/plugins/work/phoenix-deliverables` | `phoenix.deliverables` | `present` tool, canonicalized delivery log, four-file cap |
| `crates/plugins/memory/phoenix-session-insight` | `phoenix.session.insight` | Token meter, turn/step/tool counters, latest-wins titles with user pinning |

## Design notes carried over from DSH

- **Seams, not helpers.** Spill and LSP are trait seams with providers; consumers
  resolve a handle through the service registry and never import a provider.
- **Committed generations are immutable.** The format crate reads old generations
  in memory and refuses to write anything but the current one.
- **Consistent cuts.** Projections advance every unit to one sequence and refuse
  out-of-order input instead of returning a shorter answer.
- **Fail closed.** Missing provider, missing service, unreadable policy, stale
  revision, unanswered question: each is a refusal with an actionable message.
- **No secret bytes in configuration.** A pasted secret fails reference parsing;
  `SecretValue` is redacted in Debug and not serializable.
- **Bounded everything.** Job output, tool output, page sizes, file counts, name
  segments and string fields all have caps.

## Verified

- `cargo test` across the 15 crates: **107 tests pass**, 0 failures.
- `cargo check --all-targets` for the same set: clean.
- `cargo clippy --all-targets`: no warnings from these crates.

## Not done

- Host composition wiring. Each plugin needs one `add_builtin_plugin(...)` line in
  `crates/hosts/phoenix-host-composition`; compile-checked crate wiring was
  deliberately left untouched because that file is central and unbuilt here.
- Durable mirror events. `todo/write`, `deliverables/presented` and job
  settlement records are modelled in `phoenix-session-format` but are not yet
  appended by `phoenix-events`.
- Client surfaces for questions, deliveries, settings and job output.
- `docs/CRATE_CATALOG.md` regeneration: `node scripts/generate-crate-catalog.mjs`
  fails here with `spawnSync cargo EPERM` (the sandbox blocks the child process).
- Frontend slots, PTC runtimes beyond JS, LiveShare, external hook protocol and
  agent teams were scoped out of this pass.
