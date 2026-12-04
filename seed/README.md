# seed — database-only starter data

This folder is the **only** place starter/demo data lives. Application code
(Rust and TypeScript) contains no seed records and no seed references: no
`ensure_seed_*` functions, no inline templates, no demo arrays, no seed routes.

Seeding happens **inside SurrealDB**. The database launcher applies the
`.surql` files in this folder on startup; the application only reads whatever
the database contains.

## Files

| File | Contents |
|---|---|
| `001_skills.surql` | 16 bundled skills (`skill_doc`) |
| `002_prompt_templates.surql` | 4 starter prompts (`prompt_template`) |
| `003_souls.surql` | operator soul and user documents (`soul_doc`) |
| `004_groups.surql` | seed groups and members (`phoenix_group`, `member`) |
| `005_projects.surql` | 2 seed projects and crew (`phoenix_project`, `phoenix_project_crew`) |
| `006_kanban_cards.surql` | 4 starter kanban cards (`task`) |
| `007_company.surql` | starter company (`phoenix_company_document`) |
| `templates/blueprints.rs` | company blueprint definitions (loaded by `phoenix-company-workspace`) |
| `templates/project-templates.json` | project-template catalog (generated into the frontend) |
| `008_config.surql` | blueprints, archetypes and free-model catalogs (the active seed; older standalone JSON copies were removed) |
| `frontend-demo/demo-data.ts` | sample entities for the gated Overview preview |
| `import.ps1` | applies every `.surql` in filename order to the running DB |

Every statement is an `UPSERT` by its stable record id or natural key, so
applying the files again is safe and operator edits to other records are
preserved. Skills, prompts, projects, groups, group members, and company
documents use the same natural keys as their storage repositories. This lets
the seeds update records created by earlier Phoenix versions without
colliding with generated record ids or writing to obsolete table layouts.

## Applying the seed

The importer waits for the configured SurrealDB `/health` endpoint before it
starts the first import, and retries an individual seed only when SurrealDB
reports a transient connection failure. Seed writes are idempotent UPSERTs;
the completion marker is written only after every file succeeds. The timeout
comes from `service.store.startup_seconds`
in `phoenix.toml`, then `config/defaults/service.toml`; set
`PHOENIX_SURREAL_STARTUP_TIMEOUT_SECONDS` to override it for one invocation.
Use `-WaitOnly` to check database readiness without importing or changing seed
data.

Run after starting the database (the readiness wait is automatic):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File seed/import.ps1
```

The production database launcher calls the same script. To start with empty
registries, skip the import entirely — there is no application-side seed flag.

## Reference data still compiled into the binary

These are build-time reference catalogs, not starter records, so they stay in
their crates (`phoenix-provider-types`, `phoenix-config`):

- `canonical_models.json` (+ precompressed `.zst`)
- `provider_metadata.json`, `canonical_mapping_report.json`
- `model_catalog.yaml`

Schema DDL (`DEFINE TABLE`, `DEFINE INDEX`, `DEFINE BUCKET`) likewise stays in
the storage crates: it is migration logic, not data. Credentials and local
overrides stay in gitignored `phoenix.toml` / `store.pass`.

## Files ignored by the compiler (never built into Phoenix)

These files have no `include_str!`, `include_dir!`, `include!`, or frontend
`import` pointing at them. Cargo produces no crate target from them and they
are not part of any build; `cargo build`, `cargo check`, and `cargo test` all
leave them untouched.

- `00*.surql` — applied at runtime by `import.ps1`, never compiled
- `import.ps1`, `scripts/seed-completion-demo.ps1` — operator scripts
- `mcp-tutorials/*.md` — documentation only
- `brain-templates/runtime/*.md` — reference copies, no consumer
- `brain-templates/shim/*`, `brain-templates/skills/*` — formerly read only by the
  experimental `phoenix-brain-agent` crate (removed from the tree); no current consumer

The remaining files in this folder (bundled skills, collaboration/context
templates, blueprints, archetype catalogs, frontend demo data and catalogs)
are embedded into the binary at compile time and are intentionally not in this
ignore list.
