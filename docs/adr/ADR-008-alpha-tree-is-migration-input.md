# ADR-008: Alpha's `.alpha/` tree is a migration input, not a target layout

- Status: accepted
- Date: 2026-10-19
- Scope: `crates/kernel/phoenix-config`, `crates/phoenix-storage`, the migration tooling

## Context

Alpha stores its data under `{project_root}/.alpha/`, resolved by `alpha/config/paths.py` — a
26 KB module with many legacy fallbacks. The observed tree has 44 subdirectories
(`action-ledger`, `apex`, `arena`, `bots`, `channels`, `companies`, `completion_store`,
`evidence`, `evolution`, `goals`, `governance`, `graph_store`, `groups`, `handoff-ledger`,
`integrations`, `kanban`, `learning`, `managed-subagents`, `memory`, `mission`, `models`,
`narrative`, `notifications`, `peer_network`, `projects`, `realtime_check`, `reasoning_bank`,
`reliability`, `reports`, `rsi`, `runtime`, `scheduler`, `script-bridge`, `sdlc`,
`sentinel-reports`, `skills`, `skills_view`, `subagents`, `subagent_probe`, `swarms`,
`threads`, `users`, `voice`, `workflow_store` and others), plus `.alpha_projects/<uuid>/` for
per-project data and several loose files (`.jwt_secret`, `identity.json`, `mod_holds.json`,
`free_llm_catalog.json`, `update_state.json`, `contrastive_memory.json`).

Roughly 200 live project directories exist in the reference installation. The layout is a
de-facto schema, maintained by path-resolution code rather than by a declaration.

## Decision

Phoenix does not reproduce the `.alpha/` directory layout.

- Phoenix's durable state is its SQLite schema plus the workspace.
- A one-shot importer (`phoenix migrate alpha --from <install>`) reads an Alpha installation
  and writes into Phoenix's schema: projects, threads, messages, goals, tasks, bots, swarms,
  memories and skills.
- The importer is explicit and auditable. It reports what it imported and what it could not,
  and it never guesses: an ambiguous mapping is left unmapped rather than assigned.

## Consequences

- Phoenix's on-disk footprint is one database file plus the workspace, which makes backup and
  restore a file copy.
- Alpha's per-domain directory conventions do not constrain Phoenix's design.
- The importer is a real deliverable with real failure modes, and it is scoped in the port
  plan's hardening phase rather than being an afterthought.
- Anything in `.alpha/` that the importer does not understand is reported, not ignored
  silently.
