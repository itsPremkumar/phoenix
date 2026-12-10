# Rust optimization toolchain run - 2026-12-07

> **Point-in-time document (2026-12-07).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Context: subagent run on Windows (win32, PowerShell) in
`C:\Users\PREM KUMAR\Videos\phoenix`. Active toolchain
`1.99.1-x86_64-pc-windows-msvc`; `nightly-x86_64-pc-windows-msvc` is also
installed. Cargo commands use `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`, one at a
time, and only while the shared `C:\phx-t` build lock is free (the other
session's builds are queued behind, never overlapped).

The working tree was dirty throughout with another session's in-flight changes
(including `Cargo.lock`, `.cargo/config.toml`, `Cargo.toml` and dozens of
`crates/` files). This run modified no file outside
`docs/consolidation/audits/`.

## 1. Tool presence

| Tool | Probe | Result |
|---|---|---|
| cargo-nextest | `where.exe cargo-nextest` | **PRESENT** - `C:\Users\PREM KUMAR\.cargo\bin\cargo-nextest.exe` |
| sccache | `where.exe sccache` | **PRESENT** - `C:\Users\PREM KUMAR\.cargo\bin\sccache.exe` (0.19.0) |
| cargo-geiger | `where.exe cargo-geiger` | **ABSENT** |
| cargo-machete | `where.exe cargo-machete` | **ABSENT** |
| cargo-udeps | `where.exe cargo-udeps` | **ABSENT** |
| cargo-deny | `where.exe cargo-deny` | **PRESENT** - `C:\Users\PREM KUMAR\.cargo\bin\cargo-deny.exe` |
| cargo-audit | `where.exe cargo-audit` | **PRESENT** - `C:\Users\PREM KUMAR\.cargo\bin\cargo-audit.exe` |
| Cranelift backend | `rustup component list --installed --toolchain nightly` | **ABSENT** - nightly toolchain exists, but `rustc-codegen-cranelift-preview` is not installed |
| cargo-binstall | `where.exe cargo-binstall` | ABSENT (no prebuilt-installer helper on the host) |
| winget | `where.exe winget` | ABSENT |

## 2. Runs

### 2.1 `cargo audit` - exit 1

Two real vulnerabilities (verbatim from the output):

```text
Crate:     serde_json
Version:   1.0.154
Title:     Deserializing RawValue from Map skips JSON validation
Date:      2026-12-06
ID:        RUSTSEC-2026-0649
URL:       https://rustsec.org/advisories/RUSTSEC-2026-0649
Solution:  Upgrade to >=1.0.157 (patched)

Crate:     serde_json
Version:   1.0.154
Title:     Parsing Value from untrusted input can overflow stack
Date:      2026-12-06
ID:        RUSTSEC-2026-0650
URL:       https://rustsec.org/advisories/RUSTSEC-2026-0650
Solution:  Upgrade to >=1.0.157 (patched)
```

42 allowed warnings, none ignored by this run:

- 12 unmaintained: `atomic-polyfill` 1.0.3, `backoff` 0.4.0, `chrono`
  0.4.45, `chrono-tz` 0.10.4, `humantime` 2.4.0, `instant` 0.1.13, `paste`
  1.0.15, `ttf-parser` 0.25.1, `unsafe-libyaml` 0.2.11, `zbus_names` 3.0.0,
  `zvariant` 4.2.0, `zvariant_derive` 4.2.0 (RUSTSEC-2023-0089,
  2025-0012, 2026-0543, 2026-0555, 2026-0542, 2024-0384, 2024-0436,
  2026-0192, 2024-0449, 2026-0371, 2026-0370, 2026-0372).
- 27 unsound `heapless` warnings across 0.6.1, 0.7.17 and 0.8.0
  (RUSTSEC-2026-0574..0582, 9 advisories x 3 versions).
- 3 yanked: `nostr` 0.45.7, `nostr-sdk` 0.45.6, `pin-project-lite` 0.2.17.

Advisory DB: `C:\Users\PREM KUMAR\.cargo\advisory-db`, 1627 advisories,
1210 crate dependencies scanned.

### 2.2 `cargo deny check advisories bans licenses sources` - exit 3

`advisories FAILED, bans FAILED, licenses ok, sources ok`

- advisories: the same two `serde_json` vulnerabilities
  (RUSTSEC-2026-0649, RUSTSEC-2026-0650) as `error[vulnerability]`, the
  unmaintained advisories as warnings, and `error[yanked]` for yanked crates.
- bans: `error[wildcard]` for every workspace path dependency without a
  `version` field (hundreds of crates). `deny.toml` already documents this as
  the current known state ("currently fails because workspace path dependencies
  omit `version`"); fixing it is a workspace-wide manifest change, not a
  toolchain fix. No ignore was added.
- licenses: ok, with warnings only (`no-license-field` for
  `tokio-tungstenite-wasm` 0.9.0 via `surrealdb`; two `license-not-encountered`
  warnings).
- sources: ok.

### 2.3 `cargo nextest run -p phoenix-provider-contracts -j 1` - exit 100

Queued on the shared `C:\phx-t` lock, then built (15m 13s) and ran:

```text
Summary [ 422.469s] 301 tests run: 281 passed, 20 failed, 0 skipped
```

20 failures:

- `base::tests::recommended_models_preserve_unknown_future_models`
- `canonical::registry::tests::runtime_install_is_atomic_and_reversible`
- `canonical::tests::anthropic_opus_5_5_resolves_with_always_on_adaptive_thinking`
- `canonical::tests::anthropic_wire_name_uses_dashed_versions`
- `canonical::tests::kimi_code_k3_resolves_with_reasoning_and_context_limit`
- `canonical::tests::openrouter_thinking_variant_is_reasoning`
- `canonical::tests::recommended_google_models_use_generate_content`
- `canonical::tests::xai_models_include_provider_inventory_aliases`
- `cost::tests::recognizes_standard_anthropic_cache_pricing`
- `cost::tests::wrapper_corpus_matches_the_canonical_cost_math`
- `images::tests::test_detect_image_path` (+ 4 more `images::tests` variants)
- `model::tests::with_canonical_limits::{fills_supports_vision_from_canonical_model,
  resolves_after_stripping_reasoning_effort_suffix, resolves_claude_sonnet_5_on_aws_bedrock,
  resolves_gpt_6_astra_limits_for_databricks_model_service, sets_limits_from_canonical_model}`

Representative causes: canonical model fields resolve to `None`/wrong values
(e.g. `missing field 'context'` when parsing the canonical models JSON in
`registry.rs:458`), and image-path detection returns `None` for temp paths
under `C:\Users\PREM KUMAR\AppData\Local\Temp`. The run used the shared working
tree while it carried another session's in-flight changes, so these failures
are **not attributed to HEAD or to this run**; they need re-verification on a
clean tree before being treated as regressions. No test was edited, skipped or
weakened.

### 2.4 sccache - present, 0.19.0

- Baseline before the experiment: every counter zero; cache
  `C:\Users\PREM KUMAR\AppData\Local\Mozilla\sccache\cache`; 10 GiB cap.
- `powershell/build/Enable-Sccache.ps1` cannot be dot-sourced under the host's
  default execution policy (`AuthorizationManager check failed`). With
  `Set-ExecutionPolicy -Scope Process Bypass` it runs and sets
  `RUSTC_WRAPPER` for that process only, as designed.
- Wrapped build: `cargo check -p phoenix-usage-types -j 1` (small crate:
  serde + serde_json). With the workspace dev profile (`incremental = true`)
  sccache could not cache anything: 0 hits, 0 misses, all compile requests
  non-cacheable (reasons `missing input` x2, `-` x1, `incremental` x1).
- With `CARGO_INCREMENTAL=0` and a forced recompile (timestamp touch, no
  content change):
  - run 1: 1 cache miss (average compiler 13.2 s)
  - run 2: 1 cache hit (average cache read hit 0.003 s)
  - final stats: 6 compile requests, 2 executed, 1 hit, 1 miss, **50% hit
    rate**, cache size 3 GiB.
- Conclusion: sccache works on this host, but only with incremental disabled;
  the workspace's `[profile.dev]/[profile.test] incremental = true`
  (`.cargo/config.toml`) makes it a no-op for normal dev/test builds. No
  configuration was changed by this run.

### 2.5 Cranelift - not run

`rustc-codegen-cranelift-preview` is not installed for the nightly toolchain,
so `CARGO_PROFILE_DEV_CODEGEN_BACKEND=cranelift cargo +nightly check ...` was
not attempted.

## 3. Register consistency check (independent `rg` recount)

No `cargo-geiger` on the host, but the register's own counting rule can be
replayed with ripgrep (same four-category pattern as
`unsafe-boundary-register.md`):

| Crate | Register | Current HEAD | Delta |
|---|---:|---:|---:|
| phoenix-sandbox | 9 | 95 | +86 |
| phoenix-outbound-proxy | 37 | 39 | +2 |
| phoenix-computer | 8 | 30 | +22 |
| phoenix-agent-types-platform | 27 | 28 | +1 |
| phoenix-security | 6 | 6 | 0 |
| phoenix-unified-exec | 4 | 4 | 0 |
| phoenix-vitals | 3 | 3 | 0 |
| phoenix-agent-types | 2 | 2 | 0 |
| phoenix-supervisor | 2 | 2 | 0 |
| phoenix-superagent | 1 | 1 | 0 |
| phoenix-tui-palette | 1 | 1 | 0 |
| **Total** | **100** | **211** | **+111** |

Cause: commit `311ab777` ("one-unsafe-op-per-block across outbound-proxy,
platform dirs, sandbox and computer") split consolidated blocks into one
operation per block. At the register's verification commit `4335884f` the
sandbox file alone counted 9 matches; at HEAD it counts 95 with the identical
pattern. The register is therefore **stale** relative to HEAD: the operation
count did not necessarily grow, but the AGENTS.md keyword-site metric did
(211 > the 137 baseline). This run did not modify the register's source or
counts; another session owns the in-flight ratchet work.

## 4. Fixes

No code fix was applied. The one clear-fix finding (`serde_json` 1.0.154 ->
>= 1.0.157) requires editing `Cargo.lock`, which currently carries another
session's uncommitted changes; overwriting or committing that file would mix
their work into this run. Proposed patch once the tree is clean:

```powershell
cargo update -p serde_json --precise 1.0.157
cargo check -p phoenix-provider-contracts -j 1   # verify the consumer still builds
```

Everything else has no clear local fix: the unmaintained advisories have no
fixed upgrade, `heapless` is transitive (multiple versions, no direct
dependency), the yanked crates are pinned by the dependency graph
(`cargo update -p nostr` is reported as unlikely to work), and the `bans`
wildcard failure is the documented workspace-wide path-dependency state.

## 5. Absent tools - install commands (not installed on this host)

Nothing was compile-installed here: the host is memory-constrained.

| Tool | Exact install command | Prebuilt alternative |
|---|---|---|
| cargo-geiger | `cargo install cargo-geiger --locked` | `cargo binstall cargo-geiger` (cargo-binstall is absent; bootstrap it with `cargo install cargo-binstall --locked` or its GitHub release) |
| cargo-machete | `cargo install cargo-machete --locked` | `cargo binstall cargo-machete` |
| cargo-udeps | `cargo install cargo-udeps --locked` (runs on nightly, which is installed) | `cargo binstall cargo-udeps` |
| Cranelift backend | `rustup component add rustc-codegen-cranelift-preview --toolchain nightly` | none - rustup component, not a cargo tool |
