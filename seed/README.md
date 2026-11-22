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
| `templates/*.json` | archetype and project-template catalogs |
| `catalogs/free-models.json` | frontend free-model fallback catalog |
| `frontend-demo/demo-data.ts` | sample entities for the gated Overview preview |
| `import.ps1` | applies every `.surql` in filename order to the running DB |

Every statement is an `UPSERT` with a stable record id, so applying the files
again is safe and operator edits to other records are preserved.

## Applying the seed

Run after the database is up:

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
