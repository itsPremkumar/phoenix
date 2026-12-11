# Centralization Batches 1-5 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Finish centralizing the remaining duplicated facts through batch 5 of the 2026-12-10 analysis, leaving the large code-architecture refactors (batch 6) untouched.

**Architecture:** Every fact gets one authority already established in the repo: `config/versions.json` (versions), `config/endpoints.json` (host/ports), `config/repo.json` (identity), `config/owner.json` (scope), `config/models.toml` + `config/providers.toml` (model/provider facts), `config/defaults/*.toml` (service defaults), and `scripts/version/sync-version.mjs` (derived manifests). Consumers either read the authority at runtime or are drift-tested against it; no new authority is introduced.

**Tech Stack:** Rust/Cargo, Node ESM, PowerShell, TypeScript/Vite, C#, Docker, GitHub Actions.

**Spec:** The batch list approved by the user on 2026-12-10 (batches 1-5 only).

## Global Constraints

- No lint suppression, no `unsafe`, no skipped or weakened tests, no `continue-on-error`.
- Do not edit operator config (`phoenix.toml`, `.env`, `llm.yaml`, `.endpoints.env`).
- Do not touch the concurrent session's files (`README.md`, `ProjectsSection.tsx`, `llms*.txt`, `docs/design/`).
- Batch 6 is explicitly out of scope: no provider-stack merge, storage facade, model-config validator merge, or frontend refactor.
- Rust gates use `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`; when the target lock is held, use a private target dir for a narrow crate check and report it.
- Policy decisions (for example the single local default model) are reported, not silently chosen.

---

## Batch 1 - versions and toolchain mirrors

- [ ] Remove `engines.bun` from `frontend/package.json`; `setup.sh` reads `config/versions.json` instead.
- [ ] `frontend/Dockerfile`: `ARG BUN_VERSION` with no default, `FROM oven/bun:${BUN_VERSION}-alpine`.
- [ ] `deploy/Dockerfile.production`: `ARG BUN_VERSION` / `ARG RUST_VERSION` with no defaults.
- [ ] Every caller passes both args from `config/versions.json`: CI container job, `container-engine.ps1`, compose.
- [ ] `check-endpoint-drift.ps1`: drop the now-unneeded Dockerfile version allowances.
- [ ] `versions.rs::toolchain_pins_agree`: also assert the `surrealdb` workspace dependency pin and the Node fallback against `config/versions.json`.
- [ ] MSRV floor stays separate; no merge with the toolchain pin.

## Batch 2 - endpoints, identity and paths

- [ ] Tauri `runtime_host()` reads `config/endpoints.json:host`; the constant is last resort only.
- [ ] Desktop C# app host/ports come from `PHOENIX_HOST` / `PHOENIX_PORT` / generated env, not `const 8181/3000`.
- [ ] Ollama provider uses `ports::ollama_base_url()` instead of `localhost:11434`.
- [ ] `install.sh` bootstrap defaults get a drift test against `config/endpoints.json` (or read the shipped endpoints file).
- [ ] Vite `strictPort: true`.
- [ ] Downloader repo slug reads `config/repo.json` when available, keeps a documented fallback.
- [ ] Desktop browser paths resolve from `ProgramFiles` env / `PHOENIX_BROWSER`; downloader checkout path from env/CLI.
- [ ] Peer-hints example stops presenting a real-looking LAN address.
- [ ] Docker `EXPOSE` / compose healthcheck derive from the endpoint and service defaults.

## Batch 3 - defaults and budgets

- [ ] Packaging resolves the binary through `CARGO_TARGET_DIR` / `PHOENIX_TARGET_DIR`, with a test.
- [ ] One startup-budget source (`service.startup_grace_seconds`): sidecar, Tauri, C# wait loop, dev-web.
- [ ] Rust fallback literals, `config/defaults/*.toml` and `phoenix.toml` example stop repeating defaults.

## Batch 4 - model and provider facts

- [ ] `legacy_provider_preset` delegates to `config/providers.toml` (or is deleted), equality-tested.
- [ ] `KNOWN_PROVIDERS` in `onboard.rs` derives from the runtime authority; only wizard metadata stays local.
- [ ] One local default model across Ollama, config and the operator template.
- [ ] `models_generated.rs` is generated from `config/generated/model-catalog.json` with a check mode.

## Batch 5 - gate hygiene

- [ ] `check-endpoint-drift.ps1` is green: exact reviewed allowances for the SurrealQL allowlist reasons and the loopback comparison, real config-derived values in `Phoenix.Surreal.Tests.ps1`, and the corrected `scripts/packaging/production-build.test.mjs` allowlist path.
- [ ] Re-run the gate and record the exit code.
