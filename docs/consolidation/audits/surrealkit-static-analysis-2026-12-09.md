# SurrealKit static-analysis gate

Date: 2026-12-09. Scope: read-only static analysis of Phoenix's SurrealDB schema
with SurrealKit. No database is contacted, no schema is synced or rolled out.

## What was added

- `powershell/qa/gates/check-surrealkit.ps1` - runs `surrealkit check` in the
  schema project (`crates/platform/storage/phoenix-storage-schema`) and exits 1
  when:
  - `surrealkit` is not installed (actionable install message),
  - the installed binary has no `check` command,
  - `surrealkit.toml` is missing, unreadable or empty,
  - the config declares a `[target.*]` or a seed/rollout/snapshot/setup section,
  - the schema filter matches zero `.surql` files,
  - `check` reports any finding.
- `crates/platform/storage/phoenix-storage-schema/surrealkit.toml` - the minimal
  project config: one `[schema.phoenix]` module pointing at `migrations`, plus
  `[analyze] warnings_as_errors = true`. It has **no** `[target.*]`, no seed or
  rollout settings and no metadata-table setup.
- `tests/qa-gates/gate_self_test.ps1` - negative controls with stubbed
  executables: a failing `check` exits 1, a clean `check` exits 0, and an empty
  schema directory exits 1.

SurrealKit is used strictly as an analyzer. `sync`, `rollout`, `rollout
baseline`, `seed`, `setup` and `apply` are never invoked: Phoenix's migration
runner (`crates/platform/storage/phoenix-storage-schema/src/migrations.rs`) is
the only schema authority.

## Running it

```powershell
# Requires a SurrealKit build that provides `check` (see below).
powershell -NoProfile -File powershell/qa/gates/check-surrealkit.ps1

# Explicit binary:
powershell -NoProfile -File powershell/qa/gates/check-surrealkit.ps1 -SurrealKitExe C:\tools\surrealkit.exe
```

## Blocker: `surrealkit check` no longer exists in released builds

The project skill (`.agents/skills/surrealkit/SKILL.md`) documents `check`,
`generate` and `watch`, written against a `1.0.0-beta.3` build. That command is
gone from every released artifact:

| Version | Windows release asset | `check` in `--help` |
|---|---|---|
| 1.0.0-beta.2 | yes | no |
| 1.0.0-beta.5 | yes | no |
| 1.0.0-beta.7 | yes | no |
| 1.0.0-rc.2 (current) | yes | no (`compile` instead) |

`1.0.0-beta.3` has no GitHub release and is not published on crates.io, so no
prebuilt or `cargo binstall` artifact with `check` exists. The current release
ships `surrealkit compile`, which applies the schema to a throwaway embedded
engine. It cannot process this repository's migration corpus:

- `0001_base.surql` is rejected by the 4.0 parser (missing `;`), exactly the
  file the `surreal validate` allowlist already records as applied/legacy.
- `0027_audit_unification.surql` is rejected for its legacy `GROUP BY` idiom.
- Compiling the remaining files alone fails on tables defined by the excluded
  files.

Those migrations are checksum-verified and append-only, so they must not be
edited to satisfy a newer parser.

Consequently the gate is implemented and self-tested, but it intentionally
exits 1 today, and it is **not wired into CI**: a blocking step pinned to
`1.0.0-rc.2` would fail every run. Wiring it needs a check-capable SurrealKit
release (or a reviewed decision to replace `check` with a `compile`-based gate
that can accept the legacy migrations). When such a pinned release exists,
install it in `.github/workflows/hardcode-check.yml` and add:

```yaml
      - name: SurrealKit static analysis (blocking)
        shell: pwsh
        run: ./powershell/qa/gates/check-surrealkit.ps1
```
