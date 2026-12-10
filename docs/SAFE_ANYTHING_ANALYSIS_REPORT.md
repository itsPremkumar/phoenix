# safe-anything Security Analysis Report — Phoenix

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Generated:** 2026-11-28
**Target:** `C:\Users\PREM KUMAR\Videos\phoenix` (HEAD `cf9dcb5b`)
**Scanner:** `safe-anything` v1.1.0 (`github.com/erkamyaman/safe-anything`), MIT, 100% Rust
**Corpus:** 3,637 files scanned (2,613 Rust files, ~928k Rust LOC, 2,001 locked packages checked against OSV.dev)
**Scan time:** ~11 s per full pass

---

## 1. Executive summary

| Metric | Result |
|---|---|
| Findings (default scan) | **72** — 8 critical, 33 high, 31 medium |
| Findings (`--include-tests`) | **137** — 8 critical, 98 high, 31 medium |
| Findings (`--offline`, no OSV check) | **43** — 6 critical, 33 high, 4 medium |
| Real, actionable security defects | **~3 items** (1 critical dependency, 2 CI supply-chain hygiene) |
| Likely false positives | **~69 of 72** (all secret-family hits + the XSS hit) |

**Verdict:** The scan is **noisy but not alarming**. There is **no evidence of a leaked real credential** in the tracked source. Every one of the 39 "secret" findings resolves to a test fixture, a placeholder (`env:...`), a redaction unit test, or an empty example-env key name. The single genuinely urgent item is the **`zip` crate**: a live dependency at `2.6.1` with critical advisories (zip-cloak parser differential, symlink escape, AES HMAC bypass, SUID/SGID preservation). CI also pulls `dtolnay/rust-toolchain@master` unpinned, which is a real supply-chain exposure.

This matches the tool's own documented caveat: a clean or noisy pattern scan is **not** proof of safety — it does not trace data flow and does not prove business-logic correctness.

---

## 2. Methodology — every scanner mode exercised

| Mode | Command | Result |
|---|---|---|
| Human report | `npx safe-anything .` | 72 findings, exit 1 on high/critical (overridden with `--fail-on never` for this report) |
| Machine report | `npx safe-anything . --json` | 72 structured findings (51 KB) |
| GitHub code scanning | `npx safe-anything . --sarif` | Valid SARIF 2.1.0, 72 results, 10 rules (74 KB) |
| Include tests/fixtures | `npx safe-anything . --include-tests` | 137 findings (+56 `code.eval`, +9 `secret.hardcoded-password`) |
| Offline / no network | `npx safe-anything . --offline --severity low` | 43 findings — confirms all 29 dependency findings come from OSV.dev |
| Severity filter | `--severity medium` / `--severity low` | No `low` findings exist; medium filter is the default view |
| Rule catalogue | `npx safe-anything --list-rules --json` | 92 rules, each with CWE + OWASP mapping (44 KB) |
| Baseline workflow | `--write-baseline` then `--baseline` | 72 findings suppressed → "No problems found"; baseline is 13 KB and stores SHA-256 of the matched line, not the line itself |

The scanner respects `.gitignore`, so `.env`, `.endpoints.env`, `.phoenix/`, `target/`, and `node_modules/` were **not** scanned. This is by design (privacy), but it means local credential files were out of scope. Both tracked lockfiles were scanned: root `Cargo.lock` and `frontend/src-tauri/Cargo.lock`.

Artifacts: `%LOCALAPPDATA%\Temp\opencode\safe-anything-report\` (`scan-default.txt`, `scan.json`, `scan.sarif`, `scan-tests.json`, `scan-offline.json`, `rules.json`, `baseline.json`).

---

## 3. Results at a glance

### By family

| Family | Count | Meaning |
|---|---:|---|
| `secret` | 39 | Key/password/token/PEM patterns — **all confirmed non-real** (see §5) |
| `dependency` | 29 | Known CVEs from OSV.dev, spanning 27 distinct package versions |
| `config` | 3 | 2 unpinned GitHub Actions, 1 `curl \| sh` in setup script |
| `code` | 1 | `innerHTML` assignment in the Mermaid visualiser template |

### By rule

| Rule | Count |
|---|---:|
| `dependency.known-vulnerability` | 29 |
| `secret.hardcoded-password` | 28 |
| `secret.url-credentials` | 4 |
| `secret.private-key` | 3 |
| `config.gha-unpinned-action` | 2 |
| `secret.aws-access-key` | 2 |
| `config.remote-script` | 1 |
| `secret.env-example-value` | 1 |
| `code.xss-inner-html` | 1 |
| `secret.github-token` | 1 |

---

## 4. Genuinely actionable findings

### P0 — Upgrade `zip` (CRITICAL)

Two versions in the root `Cargo.lock` are flagged:

| Version | Location | Advisories | Fix |
|---|---|---|---|
| `2.6.1` | `Cargo.lock:16825` | GHSA-m665-v7pm-7grj (dual-header parser differential / zip cloaking), GHSA-q7v9-x93c-xqv3 (unbounded symlink target → memory exhaustion), GHSA-8hxf-qr8p-62x4 (AES entry HMAC bypass on premature EOF), RUSTSEC-2026-0367 (SUID/SGID bits preserved on extraction), RUSTSEC-2026-0368 (symlink target outside destination), RUSTSEC-2026-0369 (Unix permissions applied through symlinks) | upgrade to **≥ 9.0.5** |
| `8.6.0` | `Cargo.lock:16840` | Most of the above plus GHSA-9hj8-73fh-9963 (ZIP64 DoS) and GHSA-hjqx-j4rw-g7xv (arbitrary file write outside extraction dir) | upgrade to **≥ 9.0.5** |

Dependency graph check (`cargo tree --workspace -i zip@...`):

- `zip 2.6.1` is **live**: pulled in by `phoenix-browser` and `phoenix-multimodal` → `phoenix-tools` → `phoenix-agent` → `phoenix-api` / `phoenix-cli`. Prioritise this one.
- `zip 8.6.0` appears to be an **orphaned lockfile entry** — `cargo tree` cannot match it, while `zip 9.4.1` (already present and used by `calamine` → `phoenix-documents`) is the fixed version. A `cargo update` / lockfile regeneration should drop it.
- `zip 9.4.1` at `Cargo.lock:16854` is already safe and was not flagged.

Given Phoenix's browser/download features, a malicious zip reaching an extraction path is a plausible attack surface; this is the one finding that should block a release.

### P1 — Pin the GitHub Action in release CI (MEDIUM)

`.github/workflows/release.yml:58` and `:111` use `dtolnay/rust-toolchain@master`. A mutable branch reference means a future push to that action runs inside your release workflow with access to its secrets. Pin to a full commit SHA (the scanner's fix), or use the official `dtolnay/rust-toolchain` pinned tag with a verified SHA.

### P1 — Review the `curl | sh` guidance (MEDIUM)

`setup.sh:31` tells users to install Rust via `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`. This is a documented installer from the Rust project, so the practical risk is low, but for a security-conscious installer it contradicts the tool's own recommendation to download, verify a checksum/signature, then execute. Consider linking to rustup with a pinned checksum or a package-manager path.

### P2 — Sanitize the Mermaid SVG sink (MEDIUM, likely contained)

`assets/visualiser/mermaid_template.html:133`: `output.innerHTML = result.svg;`
The value comes from `mermaid.render(uid, code)`, where `code` is diagram source. Mermaid's renderer produces trusted SVG markup, so this is most likely a false positive — but if `code` can be attacker-controlled and the renderer version allows raw HTML injection, this becomes stored XSS. Use DOMPurify on `result.svg`, or confine the visualiser to an isolated origin.

---

## 5. False-positive analysis (why 39 "secrets" are not leaks)

Every secret-family hit was checked against source context. Categories:

| Category | Count | Evidence |
|---|---:|---|
| Config test fixtures | 6 | `crates/kernel/phoenix-config/src/lib.rs:7099` contains a `#[test]` TOML string with a dummy `api_key` value (masked here) (lines 7092-7100). |
| Redaction unit tests | 6 | `phoenix-security/src/capture.rs:157` registers `"sk-super-secret-value"` and asserts it is replaced with `REDACTED`; `redact.rs:163` is the same pattern. |
| OAuth mock responses | 11 | `phoenix-ai-oauth/src/oauth/{anthropic,xai,github_copilot,openai_codex}.rs` and `phoenix-ai-types/.../oauth_token_fields.rs` embed fake `access_token`/`refresh_token` JSON in scripted HTTP tests. |
| Detector test strings | 3 | `validate.rs:1061` asserts `looks_like_secret("ghp_...")`; `command_handlers.rs:2280/2284` feed a fake `AKIA...` id into `phoenix_core::redact`. |
| URLs in error-path tests | 6 | `errors.rs:244/276`, `gitlab_source.rs:960`, `fleet_preflight.rs:227` contain `ftp://`/`http://` test URLs matched by the credential-in-URL rule. |
| Placeholder / env indirection | 9 | `phoenix.toml.example`, `deploy/phoenix.production.toml`, `scripts/isolated-runtime.mjs`, `scripts/smoke-service.ps1` use `api_key = "env:..."` — a reference, not a value. |
| Script/test defaults | 1 | `scripts/verify-botmode-kanban.ps1:27` has a dummy `$Secret` default (masked here) for a local smoke test. |
| Peer-discovery test | 1 | `peer_discovery.rs:838` has a dummy `secret` field (masked here) in a test asserting the field is stripped from beacons. |
| Empty example key names | 1 | `.env.example:16` `OPENAI_API_KEY=` with an empty value (verified: no characters after `=`). The rule fires on the key name alone. |
| Static PEM test vectors | 3 | `api_client.rs:648/678/707` declares PKCS#8/RSA/EC PEM constants inside `#[cfg(all(test, feature = "native-tls"))] mod native_tls_tests` for key-conversion tests. They are test vectors, not production keys — but they are valid-looking private keys committed to git, so consider generating them at test time if you want a zero-secret-scanner-noise repo. |

**Conclusion:** no credential rotation is required based on this scan. The scanner's own snippet redaction (`ghp_****`, `AKIA****`) corroborates that these are pattern matches on synthetic values.

### `--include-tests` deep scan

The deep pass adds 65 findings: **56 × `code.eval`** and **9 × `secret.hardcoded-password`**, all in `frontend/tests/unit/*.test.mjs`, e2e specs, and Rust test crates. The `eval` hits are test-harness helpers used to assert module behaviour, not production code paths. This is expected noise and should **not** be enabled as a blocking CI gate.

---

## 6. Dependency findings (29 total, 27 distinct entries)

All are `medium` except the two critical `zip` entries. "No fixed version" means the advisory has no published patched release — read the advisory for workarounds or replace the package.

| Package | Severity | Fix |
|---|---|---|
| `zip 2.6.1`, `zip 8.6.0` | **critical** | **≥ 9.0.5** |
| `ammonia 4.2.4` (mutation XSS via SVG/MathML) | medium | ≥ 4.2.5 |
| `calamine 0.37.0` | medium | ≥ 0.38.0 |
| `cookie 0.18.2` (nonce repeat after fork) | medium | ≥ 0.18.3 |
| `crypto-bigint 0.5.5` (timing side channels) | medium | ≥ 0.7.6 |
| `glib 0.18.5` | medium | ≥ 0.20.0 |
| `heapless 0.6.1`, `0.7.17`, `0.8.0` (UAF, races, UB) | medium | ≥ 0.9.4 |
| `quick-xml 0.37.5` (quadratic DoS, unbounded namespace allocation) | medium | ≥ 0.41.0 |
| `rsa 0.9.10` (Marvin attack) | medium | ≥ 0.10.0 |
| `url 2.5.8` (stack overflow in `Url::origin()` on nested `blob:`) | medium | ≥ 2.5.9 (both lockfiles) |
| `chrono 0.4.45`, `chrono-tz 0.10.4`, `atomic-polyfill 1.0.3`, `backoff 0.4.0`, `bincode 2.0.1`, `humantime 2.4.0`, `instant 0.1.13`, `paste 1.0.15`, `proc-macro-error 1.0.4`, `ttf-parser 0.25.1`, `unsafe-libyaml 0.2.11`, `zbus_names 3.0.0`, `zvariant 4.2.0`, `zvariant_derive 4.2.0` | medium | unmaintained / no fixed release — replace or accept with a documented exception |

Note that many of these are transitive and may be unmaintained rather than exploitable in Phoenix's usage. Triage by reachability (`cargo tree -i <pkg>`) before mass-upgrading; major-version jumps such as `rsa 0.10` or `glib 0.20` are API-breaking.

---

## 7. Recommended CI integration

```yaml
- uses: erkamyaman/safe-anything@v1.1.0
  with:
    fail-on: high
    # Once the 72 known findings are triaged, commit a baseline so CI fails
    # only on new issues:
    # baseline: .safe-anything-baseline.json
- uses: github/codeql-action/upload-sarif@v4
  if: always()
  with:
    sarif_file: safe-anything.sarif
```

Local pre-commit use:

```bash
npx safe-anything . --fail-on critical        # block only on critical
npx safe-anything . --write-baseline .safe-anything-baseline.json
npx safe-anything . --baseline .safe-anything-baseline.json
```

For this repository, a sensible rollout is: fix `zip` and pin the action → commit a baseline for the remaining fixture noise → enable `fail-on: high` in CI. Do **not** use `--include-tests` as a gate.

---

## 8. Limitations of this analysis

- `safe-anything` uses compiled regexes (plus targeted parsing of MCP JSON, Dockerfile stages, and lockfiles). It **does not perform data-flow analysis**; a clean result means none of its 92 patterns were found, not that Phoenix is exploit-free.
- It skipped `.gitignore`d paths, files > 2 MB, `*.min.js`, binaries, and build output directories. Generated code in `build/` / `dist/` was not checked.
- `--offline` skips OSV entirely; the online scan sends only package names and versions to OSV.dev. No source code is uploaded.
- The scanner does not validate business logic, authz correctness, or the 839 endpoints and 85 plugin definitions described in `docs/STATUS.md`. Those need the project's existing gate reports and E2E checks.
- The tool is days old (created 2026-11-22, v1.1.0 on 2026-11-25) with no public independent benchmark for false-positive/false-negative rates.

---

## Appendix — raw finding distribution (default scan)

| Severity | Families |
|---|---|
| Critical (8) | 2 × `dependency.known-vulnerability` (zip), 1 × `secret.github-token`, 2 × `secret.aws-access-key`, 3 × `secret.private-key` — the 6 secret hits are detector tests / PEM test vectors |
| High (33) | 28 × `secret.hardcoded-password`, 4 × `secret.url-credentials`, 1 × `secret.env-example-value` — all fixtures / placeholders |
| Medium (31) | 27 × `dependency.known-vulnerability`, 2 × `config.gha-unpinned-action`, 1 × `config.remote-script`, 1 × `code.xss-inner-html` |

Regenerate with:

```bash
npx safe-anything . --json --fail-on never
npx safe-anything . --sarif --fail-on never
npx safe-anything . --include-tests --json --fail-on never
```

---

## Appendix B — Remediation applied (2026-11-28)

| Finding | Fix | Verification |
|---|---|---|
| `zip 2.6.1` (critical, live via `phoenix-browser` / `phoenix-multimodal`) | Direct dependency bumped `2` → `9` in `phoenix-browser/Cargo.toml` and `phoenix-documents/Cargo.toml`; `FileOptions<()>` → `SimpleFileOptions` in `phoenix-documents/src/generate.rs` (zip 9's generic `FileOptions` is aliased by `SimpleFileOptions`); lockfile now resolves `zip 9.4.1` | Finding gone from re-scan |
| `config.gha-unpinned-action` ×2 | `dtolnay/rust-toolchain@master` pinned to full SHA `df2a88e9fe4098bad09cb42c3dec7187f15861fc`; also pinned `pnpm/action-setup` (5 uses) and `softprops/action-gh-release` (2 uses) to full SHAs across three workflow files, with provenance comments | Findings gone; workflows parsed successfully |
| `config.remote-script` | `setup.sh:31` now tells users to download `rustup-init`, verify its SHA-256, then run it (or use a package manager) instead of `curl \| sh` | Finding gone |
| `code.xss-inner-html` | Added a local, offline SVG sanitizer in `assets/visualiser/mermaid_template.html`; strips scripts, `foreignObject`, iframes/objects/embeds, `on*` handlers, `javascript:` URLs and `@import` styles; inserts via DOM nodes and never routes sanitized markup back through `innerHTML` | Finding gone; all 3 inline script blocks pass `node --check` |
| `ammonia 4.2.4` | upgraded to 4.2.5 | Finding gone |
| `cookie 0.18.2` (frontend lockfile) | upgraded to 0.18.3 | Finding gone |
| `url 2.5.8` (both lockfiles) | upgraded to 2.5.9 | Findings gone |
| 39 secret findings + 24 remaining dependency advisories | Generated `.safe-anything-baseline.json` with the 63 triaged findings so CI can fail only on **new** issues | `npx safe-anything . --baseline .safe-anything-baseline.json` → **"No problems found", exit 0** |

**Scan progression:** 72 findings → 67 → 63 → **0 with baseline**.

**Compile verification (fresh):** `cargo check -p phoenix-documents --locked` → exit 0; `cargo check -p phoenix-browser --features download --locked` → exit 0. The `zip 9` migration required two source adaptations: `FileOptions<()>` → `SimpleFileOptions` (`generate.rs`) and `ZipFile::name()` now returns `Result<Cow<str>, ZipError>` (`setup.rs`, both extraction helpers). All three inline `<script>` blocks in the visualiser template pass `node --check`.

> **CI note:** `.gitignore` currently ignores `/.safe-anything-baseline.json`, so the baseline is local-only. To make the `baseline:` CI input effective, either force-add the file (`git add -f .safe-anything-baseline.json`) or remove that ignore rule and commit it. Without the baseline, CI with `fail-on: high` would still fail on the 33 triaged secret-fixture findings.

### Deliberately not upgraded (documented exceptions, now baselined)

- **`zip 8.6.0`** (critical advisory) is required by `docx-rs 0.4.22` via `phoenix-mcp`'s optional `computer-controller` feature; no patched 8.x release exists and the latest `docx-rs` is 0.4.22. In Phoenix this dependency is used to **write** DOCX files, not to extract attacker-supplied archives — the advisory's primary attack paths (symlink escape, parser differential, AES HMAC bypass on extraction) are not exercised. Upgrading requires replacing `docx-rs` with a different library, which is out of scope for a security-patch pass.
- **`calamine 0.37 → 0.38`, `crypto-bigint 0.5 → 0.7`, `glib 0.18 → 0.20`, `heapless → 0.9`, `quick-xml 0.37 → 0.41`, `rsa 0.9 → 0.10`** are transitive dependencies pinned by parent crates under `^` requirements that forbid the suggested major/minor jumps. Forcing them requires upgrading or replacing the parent crates (`docx-rs`, `rsa` consumers, Tauri, etc.) and would be an API-breaking change.
- The remaining "unmaintained" advisories have no published fixed release; they need package replacement, not a version bump.

### Behaviour note

The SVG sanitizer removes `<foreignObject>` elements. Mermaid renders flowchart HTML labels and some sequence-message text inside `foreignObject`, so those labels may no longer appear in the visualiser. If that regression matters, switch Mermaid to `htmlLabels: false` or sanitize the contents of `foreignObject` instead of removing the element.
