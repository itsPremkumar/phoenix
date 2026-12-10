# Phoenix Production-Ready Plan — SDD execution (2026-11-28)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Plan ID:** phoenix-production-ready
**Spec:** `config/spec/model-config-invariants.json` + `docs/ARCHITECTURE.md`
**Audits:** `docs/reviews/01-audit-config.md`, `02-audit-rust.md`, `03-audit-surfaces.md`, `04-audit-delivery.md`
**Method:** Superpowers `subagent-driven-development` + `test-driven-development` + `verification-before-completion`, with Trail of Bits `fp-check` refutation before accepting findings.

## Global constraints
- No feature, public API, config key, env name, CLI command, route, plugin, gate, or test is removed.
- Live gitignored config (`phoenix.toml`, `llm.yaml`, `.phoenix-agent-run.toml`, `.env`, `.endpoints.env`) is read-only; patches are proposed in `docs/PROPOSED_OPERATOR_PATCHES.md`.
- No gate is weakened; additions only. Deletions require `qa-delete-gate.ps1` signed evidence.
- Every task: TDD (watch test fail → minimal fix → watch pass) where a test can be written; otherwise document why and use a reproducible script.
- Every task: `git diff --check`, gate sweep, commit + push on `main`.
- Never print secret values.

## Task 1 — Validator CLI fidelity
`validate --json` hardcodes `schema_version`, drops fields, ignores `--file`. Make it call the real validator on all typed authority files; keep legacy output untouched. Add failing tests first.

## Task 2 — Rust authority parseability
Rust `ProviderEntry`/`ProvidersConfig` use `deny_unknown_fields` but tracked `providers.toml` uses `extra_env` and `[shared_env]`. Add typed fields so `model_config::load()` parses the real authority. Add failing parse test.

## Task 3 — Loader size cap
`model_config/loader.rs` caps config reads at 1 MiB but `config/models.toml` is ~4.35 MB. Raise to a safe explicit cap with a test at the boundary; keep fail-closed on oversize.

## Task 4 — FK alias resolution
`config/operator/models.example.toml:45` references `provider = "ollama"`; Rust FK check does not consult aliases. Resolve aliases in FK validation. Add failing test.

## Task 5 — Cross-engine invariant parity
JS I8 misses `context_window_cap`; I10 skips on missing ledger; I5 scan scope gaps; some codes map to different engines than the spec registry. Align both interpreters to the spec without dropping codes. Add parity tests.

## Task 6 — Security findings (fp-check first)
Independently refute then fix (if confirmed): Gemini credential in URL query string; UTF-8 byte-slice panic in capture; poisoned-mutex panics in catalog cache; non-finite reported-cost math. Each with a failing regression test.

## Task 7 — Voice + packaging contract
Voice boundary must fail closed (no empty model/voice sent upstream); installer must ship `voice_models.json`; packaged runtime authorities must be in build fingerprints. Add failing tests.

## Task 8 — Delivery hygiene
Env-template parity gate; wire shared `fs-walk`/`digest`/`qa-source-scan` helpers; fix pre-existing failing `production-build.test.mjs` / `package-production.test.mjs` path assumptions. Add failing tests first.

## Task 9 — Operator decisions (blocked on operator, add gates only)
2 pricing case-collision keys and 9 `NEEDS_ENDPOINT` disabled providers: add advisory docs and an opt-in enforcement path; do not choose rates or invent URLs.

## Task 10 — Release readiness
Root LICENSE/README/SECURITY/CONTRIBUTING; CI `Dockerfile.production` path (file lives under `deploy/`); semver tag strategy; trusted publishing evidence. Preserve all docs; add minimal files, do not delete.

## Exit criteria
All gates green including `node --test`, `cargo check -p phoenix-cli --keep-going`, binary built, `phoenix exec` smoke test passes, no unrefuted high/critical findings, tree clean and pushed.
