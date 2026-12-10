# seed — database-only starter data

This folder is the **only** place starter/demo data lives. Application code
(Rust and TypeScript) contains no seed records and no seed references: no
`ensure_seed_*` functions, no inline templates, no demo arrays, no seed routes.

Seeding happens **inside SurrealDB**, but nothing applies these files
automatically: `import.ps1` is a manual, dev/demo-only importer, and a
production install runs no seed step. The application only reads whatever the
database contains.

## Files

| File | Contents |
|---|---|
| `001_skills.surql` | 16 bundled skills (`skill_doc`) |
| `002_prompt_templates.surql` | 4 starter prompts (`prompt_template`) |
| `003_souls.surql` | operator soul and user documents (`soul_doc`) |
| `004_groups.surql` | seed groups and members (`phoenix_group` ×2, `phoenix_group_document` ×5 with `domain='member'`) |
| `005_projects.surql` | 2 seed projects and crew (`phoenix_project`, `phoenix_project_crew`) |
| `006_kanban_cards.surql` | 4 starter kanban cards (`task`) |
| `007_company.surql` | starter company (`phoenix_company_document`) |
| `templates/blueprints.rs` | company blueprint definitions (no current consumer) |
| `templates/project-templates.json` | project-template catalog (header-claimed source of `frontend/src/lib/generated/project-templates.ts`; no generator script in tree — regenerate manually and keep both in sync) |
| `008_config.surql` | runtime-config kv catalogs: blueprints, archetypes (×2), free-models, project-templates, compaction prompts (×2) |
| `frontend-demo/demo-data.ts` | sample entities (its header describes a gated Overview preview; no frontend importer currently wires it in) |
| `import.ps1` | applies every `.surql` in filename order to the running DB |

Every statement is an `UPSERT` by its stable record id or natural key, so
applying the files again is safe and operator edits to other records are
preserved. Skills, prompts, projects, groups, group members, and company
documents use the same natural keys as their storage repositories. This lets
the seeds update records created by earlier Phoenix versions without
colliding with generated record ids or writing to obsolete table layouts.

## Applying the seed (dev/demo only)

The importer does nothing unless you opt in for the run:

- pass `-Seed`, or
- set `PHOENIX_SEED_IMPORT=1` (`0`, `false`, `no` and `off` mean no).

Even then it imports only once: after every `.surql` file succeeds it writes a
completion marker under `%APPDATA%\phoenix` (`~/.config/phoenix` when APPDATA is
unset), and later runs exit immediately. Set `PHOENIX_SEED_FORCE=1` together
with the opt-in to re-apply (note: the script treats any set value as force
today, not only `1`). Never point this at a database whose data you care
about: the seed writes demo company/kanban/project rows and runtime `kv`
catalogs, and re-applying overwrites operator edits to bundled skills/prompts.

The importer waits for the configured SurrealDB `/health` endpoint before it
starts the first import, and retries an individual seed only when SurrealDB
reports a transient connection failure. Seed writes are idempotent UPSERTs;
the completion marker is written only after every file succeeds. The timeout
comes from `service.store.startup_seconds`
in `phoenix.toml`, then `config/defaults/service.toml`; set
`PHOENIX_SURREAL_STARTUP_TIMEOUT_SECONDS` to override it for one invocation.
Use `-WaitOnly` to check database readiness without importing or changing seed
data (it needs no opt-in).

Run after starting the database (the readiness wait is automatic):

```powershell
# opt in for this invocation
powershell -NoProfile -ExecutionPolicy Bypass -File seed/import.ps1 -Seed

# or via the environment
$env:PHOENIX_SEED_IMPORT = '1'
powershell -NoProfile -ExecutionPolicy Bypass -File seed/import.ps1
```

## Files ignored by the compiler (never built into Phoenix)

These files have no `include_str!`, `include_dir!`, `include!`, or frontend
`import` pointing at them. Cargo produces no crate target from them and they
are not part of any build; `cargo build`, `cargo check`, and `cargo test` all
leave them untouched.

- `00*.surql` — applied at runtime by `import.ps1`, never compiled
- `import.ps1`, `seed/scripts/seed-completion-demo.ps1` — operator scripts
- `mcp-tutorials/*.md` — documentation only; not read by the tutorial MCP
  server, which embeds the (currently empty) crate `tutorials/` directory
  (`phoenix-mcp/src/servers/tutorial/mod.rs:14`) when the `tutorial-server`
  feature is enabled
- `brain-templates/runtime/*.md` — reference copies, no consumer
- `brain-templates/shim/*`, `brain-templates/skills/*` — formerly read only by the
  experimental `phoenix-brain-agent` crate (removed from the tree); no current consumer

The remaining files in this folder (bundled skills, collaboration/context
templates, blueprint definitions, archetype catalogs, frontend demo data and
catalogs) are source data for the seed files or for frontend tooling; they are
not compiled into the Phoenix binary, and some have no current consumer.

Schema DDL (`DEFINE TABLE`, `DEFINE INDEX`, `DEFINE BUCKET`) stays in the
storage crates: it is migration logic, not data. Credentials and local overrides
stay in gitignored `phoenix.toml` / `store.pass`.
