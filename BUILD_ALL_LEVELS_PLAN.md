# COMPILE PIPELINE — ALL-LEVELS CONTROL PLAN

Every layer of the compile pipeline, from Windows kernel to rustc's LLVM backend,
mapped to its status on branch `optimize/code-and-build`. Legend: ✅ applied · ⏳ armed
(waiting on RAM/compiler) · 🔬 experiment (measured before adoption) · 👤 user action · 🔮 upstream.
Static-census evidence: `Cargo.lock` = **1,410 packages**; fingerprint-timeline = build12's
per-crate stalls; both scripts in `.tmp/`.

---

## LEVEL 0 — Hardware / OS
| Item | Status | Evidence / action |
|---|---|---|
| RAM 5.9 GB → `-j 1` | 👤 | THE binding constraint. 16+ GB unlocks `-j 2/4` + parallel frontend safely |
| Pagefile | 👤 | 12.6 GB allocated, 1.36 GB in use during builds — set a **fixed** 16 GB to avoid resize stalls |
| Power plan | ✅ | verified **High performance** (no throttling) |
| Disk | ✅ | SSD verified (512 GB) |
| AV real-time exclusions | 👤 | third-party AV present; exclude `C:\phx-t`, `C:\phx-opt`, `C:\phx-dev`, `.cargo`, `.rustup`, worktrees — the classic hidden 10–30% Windows tax |

## LEVEL 1 — Toolchain
| Item | Status | Notes |
|---|---|---|
| stable-msvc 1.100 + rust-lld | ✅ | rust-lld ≈20% shorter links, ~half memory vs link.exe |
| sccache | ✅ rejected | dep-info overflow (os error 206), worthless once warm |
| mold 3.0 / wild | ✅ rejected | no Windows PE (mold issue #190; wild Linux-only, roadmap) |
| cranelift | ✅ rejected | Windows unwinding broken |
| nightly `-Zthreads` | ⏳ opt-in | nightly-default since 2026-11-16; stabilizes late-1.10x → then free |
| `-Cshare-generics=y` (E1) | ⏳ | ready-to-run on warm tree (hub crates cgu16+opt0/1 = textbook case) |
| dev-profile `link.exe /INCREMENTAL` (E4) | ⏳ | rust-lld has no incremental linking; per-invocation env A/B |

## LEVEL 2 — Cargo configuration
| Item | Status | Notes |
|---|---|---|
| `lto = false` | ✅ | was a 4 h 10 m link (build10 evidence) |
| `[profile.release.package."*"] codegen-units = 16` | ✅ | kills whole-crate swap stalls (10–17 min/crate → minutes) |
| explicit opt-0/1 overrides preserved | ✅ | hot-work crates keep deliberate opt-3 |
| `[profile.fast]` (+ its own cgu-16 wildcard) | ✅ | incremental release-grade dev loop |
| dev/test `incremental = true` | ✅ | was disabled for artifact size |
| `debug = 0` for deps / line-tables-only for dev | ✅ | ~25–30% faster clean builds (pre-existing) |
| `strip = "symbols"` | ✅ | pre-existing |
| `[env] RUST_MIN_STACK` | ✅ | SurrealQL parser stack overflow guard |
| `cargo-hakari` (E5) | 🔬 | up to 2× on large workspaces; `plan` first |
| Cargo shared check/build artifacts | 🔮 | in progress upstream — ends the double-compile |

## LEVEL 3 — Dependency graph (1,410 packages)
| Item | Status | Evidence |
|---|---|---|
| Vestigial internal deps | ✅ clean | 34-edge census: only 1 candidate (excluded brain-agent); graph-engine's Boa dep already deleted |
| **code-mode/computer/multimodal feature gates** | ✅ | Boa+ICU (7+11 pkgs) skippable in lean builds |
| boa `fuzz` | ✅ | off |
| Duplicate-version waste | 🔬 | **136 packages carry multiple versions = 182 extra compile units** (rstar ×6, hashbrown ×5, windows-sys ×5, bit-vec ×4, fancy-regex ×4…). Cross-version alignment requires bumping *dependents* (third-party-driven) — batch with lockfile review; patch-safe cases first |
| **TLS consolidation (T1 — NEW)** | 🔬 | **THREE stacks compile today**: reqwest→`native-tls`/schannel, surrealdb+tungstenite→`rustls`+`aws-lc-rs`, plus `ring`. Consolidating reqwest→rustls drops schannel/native-tls; aligning rustls providers could drop the **9.5-min aws-lc-sys C build**. ⚠️ changes cert-verification behavior → requires live provider verification (OpenRouter/OVH must still connect) |
| surrealdb / tokio / reqwest feature minimization | ✅ | already minimal (`protocol-ws`+`rustls`; reqwest 4 features) |
| precompressed catalog | ✅ | 5.5-min build-script stall removed (byte-identical artifact) |
| i18n pregen | 🔬 | only if generator proves byte-deterministic |
| aws-lc-sys `prebuilt` bindings (E9) | 🔬 | small win, crypto-crate risk — last |

## LEVEL 4 — Source code (the 1M lines)
| Item | Status | Notes |
|---|---|---|
| `compat/store.rs` 14,460 → 14 domain modules | ✅ | API verified identical (790 methods, 56 traits, 167 stubs) |
| 36 `scoped_to` forwarders → 1 macro | ✅ | |
| `phoenix-agent` 15,283-line root | ⏳ | rank-#4 hotspot; module-split attempt AFTER compile proof (stateful, not mechanical) |
| `phoenix-tools` 10,829-line root | ⏳ | same |
| `phoenix-api` router giant-type | ⏳ | rank-#2; sub-router nesting refactor candidate |
| derive avalanche (211 derives in custom_requests.rs) | ✅ rejected | no behavior-preserving reduction exists |
| trait-object facade (100 `Arc<dyn>`) | ✅ by design | swap-friendly storage API — keep |
| duplication | ✅ clean | 2026-11-12 zero-loss consolidation + this session's sweeps; remaining name-collisions are distinct semantics (verified) |

## LEVEL 5 — Process / workflow
| Item | Status |
|---|---|
| `cargo check` first-loop + ONE-invocation multi-crate checks | ✅ documented (Tier A) |
| `--keep-going` fix loops | ✅ dev-backend.ps1 |
| WMI-detached launches + launchers | ✅ `.tmp/launch_*.ps1` |
| `dev-backend.ps1` watch loop (dev profile, own target `C:\phx-dev`) | ✅ |
| `--timings` / `cargo tree -d` / `cargo llvm-lines` / `cargo bloat` / `cargo machete` | ✅ documented toolbox |
| fingerprint no-op audit (B2) | ⏳ first warm build |
| measurement protocol (cold/warm/incremental/link, one variable) | ✅ BUILD_OPT_RESULTS.md |

## LEVEL 6 — Correctness gates (make it working)
| Gate | Status |
|---|---|
| `cargo check -p phoenix-cli -j 1` | ⏳ armed (blocked on build12 RAM) |
| `cargo check --no-default-features` (lean proof) | ⏳ |
| release build + binary runs | ⏳ |
| `doctor` 0 Fail / `serve` 200 / `exec` real turn | ⏳ |
| frontend tsc + 3,107 unit tests | ⏳ |
| feature/route/tool preservation diff | ⏳ (scripted counts already green) |

## Priority queue (post-build12)
1. Check cascade → fix to zero → lean proof (blocks everything)
2. Release `--timings` build (the reference measurement; inherits ALL fixes)
3. E1 share-generics + E5 hakari (best win-per-risk)
4. T1 TLS consolidation (biggest remaining graph win — with live verification)
5. B2 fingerprint audit → E4 → E7 → duplicate-version batch → E9
6. LEVEL-4 monolith splits only with compile feedback and only if the timeline shows them still hot
