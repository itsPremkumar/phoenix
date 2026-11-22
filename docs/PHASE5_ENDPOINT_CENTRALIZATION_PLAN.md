# Phase 5 — Endpoint & Port Centralization Plan

> **Status:** Stages 0–2 and 4 implemented; drift guard enforced in CI. Stage 3 native/script surfaces are documented exceptions in `scripts/check-endpoint-drift.ps1` (provider catalogs, tests, excluded experimental crate, generated parity mirrors, native/static build config). The external `com.phoenix.store.cmd` launcher remains a manual step.
> **Prepared:** 2026-11-22
> **Scope:** All four product ports (`8181`, `3000`, `8000`, `11434`) and their derived host/base URLs across Rust, TypeScript, Tauri, C#, PowerShell, shell, Docker, and CI.
> **Companion audit:** `HARDCODE_AUDIT.md` §5a–5d, §10

---

## 1. Objectives and non-goals

### Objectives
1. Establish **one authoritative, versioned definition** of every product port and derived base URL.
2. Make every runtime layer **consume** that definition instead of embedding literals.
3. Preserve the existing **override chain** (env vars → local config → defaults) with no behavior change on the current machine.
4. Add an automated **drift guard** so new literals cannot be reintroduced.
5. Keep the change **incrementally deliverable** — each stage independently buildable and revertable.

### Non-goals
- Changing any actual port value or network topology.
- Touching provider-specific URLs (OpenRouter, Ollama model catalogs, web-search lists) — those are data catalogs, not topology.
- Removing the gitignored local `phoenix.toml`; it remains a *consumer* of defaults and a source of local overrides.
- Revisiting the seed/DB decoupling completed in earlier phases.

---

## 2. Success criteria (measurable)

| ID | Criterion | How measured |
|---|---|---|
| SC-1 | Single source of truth exists | `config/endpoints.json` is the only tracked file containing topology port literals outside the allowlist |
| SC-2 | No hardcoded topology ports in production code | `scripts/check-endpoint-drift.ps1` reports 0 violations |
| SC-3 | Behavior unchanged | App starts, connects to `ws://127.0.0.1:8000`, UI serves on `8181`, dev proxy works on `3000`, Ollama preset uses `11434` |
| SC-4 | Overrides still win | Setting `PHOENIX_API_URL` and `PHOENIX_PORT` changes the effective endpoint without code edits |
| SC-5 | All layers build | `cargo check -p phoenix-cli --bin phoenix`, `cargo test -p phoenix-config --lib`, `pnpm typecheck`, `pnpm build`, Docker build, `package-windows.ps1` dry run |
| SC-6 | Runtime probe clean | 154-endpoint probe returns 0 × 404 |

---

## 3. Current-state inventory (verified 2026-11-22)

| Layer | File | Literal occurrences | Role |
|---|---|---|---|
| Rust defaults | `crates/kernel/phoenix-config/src/lib.rs:4437` (`default_port`), `:821` (`default_service_store_bind`), `:3094/4279` (Ollama), `:3099/4282` (LM Studio) | 2–4 each | Compiled-in defaults |
| Rust consumer | `crates/hosts/phoenix-cli/src/server/tray.rs:27` (`DEFAULT_UI_URL`), `:444` | 3 | Tray "open UI" link |
| HTTP security | `phoenix-api/src/http_security.rs`, `phoenix-api-kernel/src/http_security.rs` | 4 each | CORS allowlist (`3000`) |
| API mirrors | `phoenix-api*/src/routes/parity/peer_delivery.rs` | 3 each | Peer delivery URLs |
| Voice | `phoenix-voice/src/lib.rs:53-55` | 1 | Voicebox on `8000` |
| Self-heal | `phoenix-agent/src/selfheal/gaslighting.rs` | 2 | Internal health URL |
| Frontend | `frontend/src/lib/phoenix/config.ts:11` (`DEFAULT_PHOENIX_BASE_URL`) | 1 | Runtime base URL |
| Frontend dev | `frontend/vite.config.ts:20` (proxy target), `:41` (dev port) | 2 | Dev server |
| Frontend UI | `SettingsSection.tsx:140,950,1046`, `RunInspectorSection.tsx`, `MessagesSection.tsx` | ~6 | Ollama/preset URLs, link building |
| Frontend tests | `frontend/tests/unit/phoenix/phoenix.test.mjs` | 2 | Expected URLs |
| Tauri | `tauri.conf.json:7,19`; `src-tauri/src/lib.rs:27-28,60,525` | 8 | `frontendDist`, window URL, runtime constants |
| Desktop C# | `apps/desktop/src/PhoenixApp.cs:19-20,118,173-234` | 2+ | UI URL and browser paths |
| Desktop scripts | `apps/desktop/launch-phoenix.ps1` | 4 | Launch URL / port check |
| Scripts | `setup.ps1`, `install*.ps1`, `deploy-production.ps1`, `dev-web.ps1`, `e2e-smoke.sh`, `ladder-run.sh`, `verify-botmode-kanban.ps1` | 1–3 each | Health checks, bind addresses |
| Seed scripts | `seed/scripts/seed-completion-demo.ps1:23` | 1 | Demo API URL |
| Deploy | `deploy/Dockerfile*`, `deploy/phoenix.production.toml`, `docker-compose.yml` | 1+ | `EXPOSE 8181`, bind |
| External | `%APPDATA%\phoenix\service\com.phoenix.store.cmd` | 1 | SurrealDB `8000` (outside repo — manual) |

**Total:** ~20 production files plus ~10 test/fixture files across 8 languages/runtimes.

---

## 4. Target architecture

### 4.1 Source of truth

Add a single tracked file:

```json
// config/endpoints.json
{
  "phoenix": 8181,
  "dev_ui": 3000,
  "surreal": 8000,
  "ollama": 11434,
  "lm_studio": 1234,
  "peer_hints": 8001,
  "otlp": 4318,
  "host": "127.0.0.1"
}
```

Design rules:
- **Numbers, not full URLs** — URLs are derived as `http://{host}:{phoenix}` so one field change propagates correctly.
- **Tracked and reviewed** — unlike `phoenix.toml`, this is product configuration, committed to git.
- **No `include_str!`** — Rust reads it at runtime through `phoenix-config`'s existing config-directory discovery (`PHOENIX_HOME` → `APPDATA` → `XDG` → `HOME`). If absent, built-in constants are used. This preserves the "no compile-time data" rule.

### 4.2 Precedence chain (highest wins)

```
1. Explicit process env        PHOENIX_PORT, PHOENIX_API_URL, SURREAL_PORT, OLLAMA_HOST ...
2. Local config overrides      phoenix.toml (gitignored, user-specific)
3. Shared defaults             config/endpoints.json (tracked)
4. Built-in constants          Rust fallback consts (last resort only)
```

The current chain already has 1 and 2; this plan inserts layer 3 and demotes today's compiled-in literals to layer 4.

### 4.3 Per-layer consumption design

| Layer | Mechanism | Notes |
|---|---|---|
| Rust (`phoenix-config`) | New `ports` module parsing `endpoints.json` at startup; `default_*()` functions delegate to it | Fallback consts preserve behavior if file missing |
| Rust consumers | Import `phoenix_config::ports::{phoenix_port, surreal_port, ui_url, ...}` | `tray.rs`, `http_security.rs`, `voice`, `peer_delivery` |
| Frontend | `frontend/src/lib/phoenix/endpoints.ts` imports the JSON via Vite (`import cfg from ../../config/endpoints.json`) and exports typed accessors | `config.ts` and UI components import from here |
| Vite dev | `vite.config.ts` reads the same JSON via Node `require`/`import` for proxy target and dev port | Keeps `PHOENIX_API_URL` override |
| Tauri | Generator writes `tauri.conf.json` values from the shared file during `beforeBuildCommand`; `src-tauri/src/lib.rs` reads a generated constants module | Avoids hand-syncing static JSON |
| C# / PowerShell / shell | `scripts/generate-endpoint-env.ps1` emits `.endpoints.env` (gitignored) consumed by launch scripts and C# config | Keeps single source for non-JS/native layers |
| Docker | `ARG PHOENIX_PORT` derived in CI from the shared file; `EXPOSE ${PHOENIX_PORT}` | No literal in Dockerfile after change |
| CI drift guard | `scripts/check-endpoint-drift.ps1` scans tracked files with an allowlist; runs in `production-verification.yml` | Prevents regression |

---

## 5. Migration stages

Each stage ends with a **gate**. If a gate fails, revert that stage before starting the next.

### Stage 0 — Foundation (no behavior change)
1. Add `config/endpoints.json` with current values.
2. Add `crates/kernel/phoenix-config/src/ports.rs` with typed accessors + fallback consts + unit tests.
3. Add `frontend/src/lib/phoenix/endpoints.ts` typed accessors.
4. Add `scripts/generate-endpoint-env.ps1` and `scripts/check-endpoint-drift.ps1` (initially in report-only mode).

**Gate:** `cargo test -p phoenix-config --lib` + `pnpm typecheck` + drift script reports current violations (baseline recorded).

### Stage 1 — Rust consumers
1. Repoint `default_port()`, `default_service_store_bind()`, Ollama/LM Studio preset URLs.
2. Repoint `tray.rs` `DEFAULT_UI_URL`, `http_security.rs` CORS lists, `phoenix-voice`, `peer_delivery`, `gaslighting.rs`.
3. Keep the literal values identical.

**Gate:** `cargo check -p phoenix-cli --bin phoenix`; `cargo test -p phoenix-config --lib`; app starts and UI opens from tray link.

### Stage 2 — Frontend
1. `config.ts` and `SettingsSection.tsx`, `RunInspectorSection.tsx`, `MessagesSection.tsx` import from `endpoints.ts`.
2. `vite.config.ts` proxy target and dev port read from the shared JSON.
3. Update frontend unit tests to import the shared values.

**Gate:** `pnpm typecheck` + `pnpm build`; `pnpm dev` proxy reaches the backend on 8181; `PHOENIX_API_URL` override still works.

### Stage 3 — Scripts, deploy, native
1. Scripts consume `.endpoints.env`; Dockerfiles use `ARG`; Tauri/C# get generated constants.
2. Wire generators into `beforeBuildCommand` and CI.

**Gate:** `package-windows.ps1` dry run; Docker build; launch scripts reach the UI.

### Stage 4 — Enforce the drift guard
1. Flip `check-endpoint-drift.ps1` from report-only to failing.
2. Add it to `.github/workflows/production-verification.yml`.

**Gate:** CI passes on a branch; deliberately reintroducing a literal fails the check.

### Stage 5 — External + cleanup
1. You update `com.phoenix.store.cmd` (port 8000) manually.
2. Remove now-redundant comments; update `HARDCODE_AUDIT.md` §5a to reflect completion.
3. Final 154-endpoint probe.

**Gate:** SC-1 through SC-6 all green.

---

## 6. Regression guard design

`check-endpoint-drift.ps1` rules:

- Scan tracked files only (`git ls-files`).
- Flag topology port literals (`8181|3000|8000|11434`) outside the **allowlist**:
  - `config/endpoints.json`
  - `crates/kernel/phoenix-config/src/ports.rs` (fallback consts)
  - `scripts/check-endpoint-drift.ps1` (the patterns themselves)
  - test fixtures that intentionally assert the current value (explicit, documented entries)
- Exit non-zero with file:line list on violation.
- Report-only mode during Stages 0–3 via `-ReportOnly` switch.

---

## 7. Risk register

| Risk | Severity | Mitigation |
|---|---|---|
| Vite proxy and backend default diverge | High | Both read the same JSON; Stage 2 gate smoke-tests the proxy |
| Tauri `frontendDist` URL changes without backend | High | Generator writes both from one file; Stage 3 gate builds Tauri against running backend |
| CORS allowlist drifts from dev port | Medium | `http_security.rs` consumes shared dev-port accessor; Stage 1 gate starts dev UI |
| Tests assert old literals | Medium | Updated in Stages 1–2; drift allowlist lists only intentional fixture entries |
| Runtime JSON file missing in packaged app | Medium | Fallback consts in `ports.rs`; packaged builds ship the JSON as a resource |
| Multi-language generator fails silently | Medium | Generator writes atomically and verifies output; CI gate runs it |
| External service launcher not updated | Low | Documented manual step; DB still starts, only import step affected |
| Behavior change from override precedence | Low | Stages keep values identical; Stage 0 records baseline |

---

## 8. Rollback procedure

Each stage is one commit. To roll back:
1. `git revert <stage-commit>` — restores previous literals.
2. Re-run that stage's gate.
3. Keep the drift guard in report-only mode until all stages are green or fully reverted.

Because stages are sequential and values are unchanged until Stage 5, a revert never produces a mixed-port runtime.

---

## 9. Test strategy

| Test type | Coverage |
|---|---|
| Unit | `ports.rs` parsing, fallback, env override precedence; `endpoints.ts` accessors |
| Integration | `phoenix-config` loads endpoints file from config dir; app binds to derived port |
| Frontend | Vitest unit tests for `endpoints.ts`; dev-proxy smoke test |
| Build | All four gates above |
| Runtime | 154-endpoint probe (SC-6); tray link opens correct UI; voice/peer links resolve |
| Regression | Drift guard deliberately violated in CI to prove it fails |

---

## 10. Open decisions (need your call before Stage 0)

1. **Shared file format** — JSON (proposed) vs TOML. JSON is natively importable by Vite; TOML is more idiomatic for Rust but needs a JS parser. Recommendation: **JSON**.
2. **File location** — `config/endpoints.json` (proposed) vs repo root. Recommendation: **`config/`**, consistent with existing `config/evolution/`.
3. **Scope** — full Phase 5 (all stages) vs scoped (Stages 0–2 only, leaving scripts/Tauri/C# documented but unchanged). Recommendation: **scoped first**, then decide on 3–5 after gates pass.
4. **Port values** — keep all current values unchanged (assumed). Confirm none should change as part of this work.

---

## 11. Effort estimate

| Stage | Estimate | Risk |
|---|---|---|
| 0 — Foundation | 1–2 h | Low |
| 1 — Rust | 2–3 h | Medium |
| 2 — Frontend | 1–2 h | Medium |
| 3 — Scripts/deploy/native | 3–5 h | High |
| 4 — Enforce guard | 0.5 h | Low |
| 5 — External + cleanup | 0.5 h | Low |
| **Total (full)** | **8–13 h** | — |
| **Total (scoped 0–2)** | **4–7 h** | — |

---

## 12. Recommendation

Execute **Stages 0–2 first** (foundation + Rust + frontend). That covers the two layers where drift is most likely and cheapest to fix, delivers SC-1–SC-4 and most of SC-5, and leaves the risky native/script layers untouched until the design has been validated in production. Then decide on Stages 3–5 based on real drift observed.
