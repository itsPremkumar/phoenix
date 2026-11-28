> **CURRENT AUTHORITY (2026-11-28):** `config/models.toml` + `config/providers.toml` (generated `config/generated/`); `llm.yaml` is import-only. See `docs/STATUS.md` for current status.

# Configuration guide — where to change things

> This document describes the **current** configuration layout. The historical
> audit/plan documents were removed after the work was completed; their content
> remains available in git history.

## Override order

```
built-in fallback  →  config file  →  PHOENIX_* env var  →  CLI flag
```

A value in a config file wins over the code fallback. An environment variable
wins over the config file. A CLI flag wins over everything.

## Where to change a value

| I want to change… | Edit this |
|---|---|
| A port or the local host | `config/endpoints.json` (single source of truth). Regenerate `.endpoints.env` with `scripts/generate-endpoint-env.ps1`. |
| A port for one process only | Env var: `PHOENIX_PORT`, `PHOENIX_DEV_UI_PORT`, `SURREAL_PORT`, `OLLAMA_PORT`, `LM_STUDIO_PORT`, `VLLM_PORT` / `PHOENIX_VLLM_PORT`, `PEER_HINTS_PORT`, `OTLP_PORT`. |
| A Cargo target directory | `PHOENIX_TARGET_DIR` env var (scripts fall back to `%TEMP%\phoenix-target`). |
| Pinned tool versions | `config/versions.json`. |
| An API key / password | **Never** in source. Use `env:NAME` or `file:PATH` in `phoenix.toml` / `llm.yaml`. Local template: `config/secrets.example.env`. |
| The local owner ID / session cookie | `config/owner.json`. The seed importer (`seed/import.ps1`) substitutes its values into `seed/*.surql` at import time, so the seeds stay portable. |
| Provider quota/pricing claims shown in the UI | `config/catalogs/quota-claims.json`. The frontend reads it from `GET /api/models/providers/quota-claims`; no strings are baked into the page code. |
| A storage key, invite scheme, or SSE payload key | `config/protocol.json`, then regenerate `frontend/src/lib/generated/protocol.ts`. **These are wire/storage contracts — changing a value strands existing data. Prefer adding a new key.** |
| A schema for a config file | `config/schemas/user-theme.schema.json` (the active schema). |
| A provider/model catalog | `config/catalogs/models.yaml` and `config/catalogs/profiles.toml` (with embedded blobs as fallback), or `config/catalogs/providers/*.json` for individual providers. |
| A default timeout/budget/limit | `config/defaults/*.toml` (199 values), then `phoenix.toml` / `llm.yaml`; built-in Rust literals are last-resort fallbacks. |
| A database table definition | `config/migrations/*.surql` — the single source of truth. The runtime runner tracks versions/checksums in `schema_version`. |

## Shared PowerShell helpers

All build/dev/service scripts dot-source `scripts/config.ps1`:

```powershell
. (Join-Path $PSScriptRoot "config.ps1")
$health = Get-PhoenixHealthUrl          # http://<host>:<phoenix port>/api/health
$surreal = Get-SurrealUrl               # ws://<host>:<surreal port>
$env:CARGO_TARGET_DIR = $script:TargetDir
```

This removes repeated `8181`, `8000`, `4.0.1`, and machine-specific paths from
25+ scripts.

## Validation / checks

```powershell
# Port + secret + machine-path drift (report-only)
powershell -ExecutionPolicy Bypass -File scripts/check-endpoint-drift.ps1 -ReportOnly

# Config schema check (when the CLI command lands)
phoenix config validate --profile local

# Frontend contract tests
cd frontend; node --test tests/unit/*.test.mjs
```

## Known remaining hardcodes (see the plan)

* `crates/platform/storage/phoenix-storage-schema/src/schema/mod.rs` — ~3,600 lines of DDL (Phase 4).
* Port literals in `crates/platform/storage/phoenix-surreal-engine/src/config.rs`,
  `crates/hosts/phoenix-api-parity-peer/`, and two catalog JSON files — flagged by
  the drift check; some are intentional fallbacks/tests, others belong to work in progress.
* Redaction prefix lists still exist in 4 crates (Phase 5).
* `frontend/src-tauri/tauri.conf.json` still carries `http://127.0.0.1:8181` for dev;
  generate it from `endpoints.json` (Phase 1 follow-up).
