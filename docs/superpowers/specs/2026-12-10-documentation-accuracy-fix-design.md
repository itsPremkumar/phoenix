# Documentation Accuracy Fix — Design

**Date:** 2026-12-10
**Status:** Approved scope (user-selected, 2026-12-10): living docs fully corrected
against current code; dated/historical docs get a point-in-time banner only.

## Intent

Every project Markdown document must not mislead a reader about what the
current code does. Stale paths, commands, ports, versions, crate names, CLI
surfaces, and feature claims are defects. Historical point-in-time records
(audits, plans, reviews, session ledgers) are evidence of what was true or
intended when written; rewriting them to match today's code would falsify
that record, so they are labelled instead of rewritten.

## Scope

Tracked project Markdown: 181 files (`git ls-files -- '*.md'` excluding
vendored/generated trees below).

### Excluded entirely (not project documentation)

- `frontend/node_modules/**` (868 files, generated)
- `.agents/skills/**` (435 files, vendored upstream; `skills-lock.json` owns them)
- `.superpowers/sdd/**` (142 files, agent scratch), `.tmp/**`, `.zcode/plans/**`
  is treated as historical (below)
- `crates/plugins/memory/phoenix-graph-engine/vendor/**` (vendored prompts)
- `seed/skills/**`, `seed/brain-templates/**`, `seed/prompt-templates/**`
  (48 files of runtime data shipped to user brains, not repo documentation;
  `seed/README.md` which describes them *is* in scope)

### Living documents — full audit and correction against code

Root: `README.md`, `CONTRIBUTING.md`, `SECURITY.md`, `AGENTS.md`
(factual claims only — counts, paths, gates; its rules are not rewritten),
`PHOENIX_BOTTLENECKS.md` (only if still presented as current; otherwise banner).

Canonical docs: `docs/ARCHITECTURE.md`, `docs/CONFIGURATION.md`,
`docs/PLUGIN_MIGRATIONS.md`, `docs/RUST_DEVELOPER_TOOLING.md`,
`docs/REPO_HYGIENE.md`, `docs/plan-json-spec.md`,
`docs/PROFESSIONAL_MODEL_CONFIG_ARCHITECTURE.md`,
`docs/implementation/PRODUCTION_PACKAGING.md`,
`docs/observability/event-schema.md`, `docs/observability/level-matrix.md`.

Consolidation living registers: `docs/consolidation/README.md`,
`docs/consolidation/LIVE-FEATURE-MATRIX.md`,
`docs/consolidation/DUPLICATION-REGISTER.md`,
`docs/consolidation/audits/unsafe-boundary-register.md`,
`docs/consolidation/model-config-baseline.md`,
`docs/consolidation/provider-parity.md`,
`docs/consolidation/legacy-model-loader-callers.md`,
`docs/consolidation/scheduling-decision.md`.

Sub-READMEs: `powershell/README.md`, `scripts/README.md`,
`qa/delete-gate/README.md`, `seed/README.md`, `seed/mcp-tutorials/*.md`,
`tests/agent-evals/README.md`, `tests/agent-evals/features-coverage.md`,
`tests/agent-evals/tools-providers-coverage.md`,
`tests/agent-evals/adversarial/README.md`,
`tests/integration/phoenix-models/fixtures/README.md`,
`crates/plugins/models/phoenix-models/tests/fixtures/provider-parity/README.md`.

Generated: `docs/STATUS.md` is **never hand-edited** (README contract);
it is regenerated with `node scripts/inventory/production-inventory.mjs`
and checked for drift instead.

### Historical documents — banner only, plus broken relative links

All other tracked `docs/**` files: dated audits/reports/plans
(`docs/*_REPORT.md`, `docs/*_PLAN.md`, `docs/consolidation/audits/*`,
`docs/consolidation/bug-hunt-*`, `docs/reviews/*`), `docs/superpowers/plans/*`,
`docs/superpowers/specs/*`, research notes, `docs/SESSION_LEDGER_2026-11-17.md`,
`PHOENIX_BOTTLENECKS.md` if reclassified. Banner text:

> **Point-in-time document (dated <file date or "written earlier").** This is a
> historical snapshot and may not match current code. For current behaviour see
> `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.

No factual rewriting. Relative links that point to non-existent files are
fixed or de-linked only where they would otherwise 404.

## Method

1. **Machine-verifiable claims first.** A checker script extracts from living
   docs: relative Markdown links, backticked repo paths, shell commands
   (`cargo …`, `phoenix …`, `node scripts/…`, `powershell/…`), ports, and
   version pins. Each is verified against the tree: `Cargo.toml` workspace
   members, `config/versions.json`, `config/endpoints.json`,
   `phoenix.toml.example`, `.env.example`, `frontend/package.json` scripts,
   `.github/workflows/*`, and the `phoenix-cli` command definitions.
2. **Semantic audit per cluster.** Subagents read-only audit doc clusters
   (root+setup; architecture; configuration/model-config; plugins/MCP/tools/
   observability; frontend/tests/qa) against code and return a findings table
   (file, claim, code evidence, proposed correction). The main agent applies
   edits — one source of truth per fact, linking to the canonical doc instead
   of duplicating values.
3. **Generated doc regeneration.** Run the STATUS generator; commit its output
   only if it changes, and report the diff.
4. **Banners.** Scripted insertion after the first `# ` heading (or at top if
   none), idempotent (skipped if banner marker present), then `git diff`
   spot-check.

## Constraints (from AGENTS.md)

- `phoenix.toml`, `.env`, `operator.toml` are read-only: propose, never edit.
- No embedded-SurrealDB claims may be introduced; SurrealDB is external-only.
- Documentation fixes must not change code behaviour; if code and doc disagree
  on intent (not just fact), flag it in the final report instead of guessing.
- `docs/index.json` drives generated stubs — if it references moved docs,
  fix the index and regenerate rather than hand-editing stubs.

## Verification

- Link/path checker passes on all living docs (zero broken relative links).
- Every command/path/version/port cited in living docs exists as cited.
- `git diff --stat` review: historical files show banner-only diffs.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -j 1` is *not*
  required for `.md`-only changes, but any doc-comment (`///`) edits in `.rs`
  files trigger it. Prefer `.md`-only fixes.
- Report exact commands and counts; a checker matching zero files is a failure.

## Non-goals

- Rewriting vendored upstream skills, node_modules, or seed runtime data.
- Deleting/archiving historical docs (separate, reviewed decision).
- Changing code to match docs, or docs to match undocumented intent.
- mdBook introduction (no `book.toml` exists; out of scope).

## Risks

- `docs/ARCHITECTURE.md` is ~212 KB: audit is section-scoped via subagents;
  sections that are pure design rationale with no verifiable claim are left
  alone unless they name non-existent code/paths.
- Prior audits in `docs/consolidation/audits/docs-accuracy-audit.md` may
  already catalogue issues — reuse, do not redo blindly; verify each item
  against today's tree.
