# Seed data

Every bundled **sample / seed / demo** payload used to initialise Phoenix lives
in this folder. Nothing here is business data created by an operator — it is
the starter content the runtime copies into SurrealDB on a fresh install.

All of it is gated by `PHOENIX_DISABLE_DEMO_SEED` (set it to `1` to start with
empty registries).

## Layout

| Path | What it is | Consumed by |
|---|---|---|
| `skills/<name>/SKILL.md` | 16 bundled skills seeded into the skill store | `phoenix-skills/src/bundled.rs`, `phoenix-api/.../unification.rs` |
| `brain-templates/shim/*.md` | 9 operator profile templates (`SOUL.md`, `USER.md`, `AGENTS.md`, …) | `phoenix-brain-agent/src/shim/config/profile.rs` |
| `brain-templates/skills/<name>/SKILL.md` | 8 sample skills for the experimental brain agent | `phoenix-brain-agent/src/skills.rs` |
| `prompt-templates/collaboration/*.md` | `plan.md`, `default.md` collaboration prompts | `phoenix-collaboration-mode-templates`, `unification.rs` |
| `prompt-templates/context/*.md` | `compaction.md`, `compaction_summary.md` | `phoenix-context-management/src/templates.rs`, `unification.rs` |
| `mcp-tutorials/*.md` | Tutorial documents for the MCP tutorial server | documentation / tutorial server assets |
| `frontend-demo/demo-data.ts` | `SAMPLE_AGENTS`, `SAMPLE_BOTS`, `SAMPLE_PROJECTS`, … — only shown behind `?demo=1` or after all live reads fail | `OverviewSection.tsx` |
| `scripts/seed-completion-demo.ps1` | Operator script that seeds completion demo data | run manually |

Paths are referenced with `include_str!` / `include_dir!` relative to each
crate, so **do not move a file without updating its consumer** (the table
above lists them).

## Seed logic that is still code

The Rust code that *performs* the seeding remains inside the crates that own
the repositories; only the data it writes is stored here. When adding a new
seed payload, put the data in this folder and reference it from the owning
crate rather than inlining another string literal.

| Seed routine | Location | Data it writes |
|---|---|---|
| `ensure_seed_groups` | `phoenix-api/.../collaboration/groups.rs` | `merge-src` / `merge-dst` groups, members `phoenix`, `coder`, `reviewer`, sample messages |
| `list_projects` seed branch | `phoenix-api/.../execution/projects.rs` | `proj-core-os`, `proj-kanban-sync` projects and their crew |
| `seed_phase2_defaults` | `phoenix-api/.../core/unification.rs` | skills + prompt templates from `skills/` and `prompt-templates/` |
| `seed_templates` / `seed_souls_to_surreal` | `phoenix-memory/.../brain/mod.rs` | 9 brain files with markdown bodies still inline as Rust string constants |
| `seed_demo` | `phoenix-company-workspace/src/seed.rs` | 3 demo companies, kanban cards, a project, group messages and a council session |

## Build-time reference data (kept in crates on purpose)

These are not seed data — they are compiled reference catalogs consumed by
the provider layer. They stay where the build system expects them:

- `crates/contracts/phoenix-provider-types/src/canonical/data/canonical_models.json` (+ its checked-in `.zst`)
- `crates/kernel/phoenix-config/catalog/model_catalog.yaml`
