# Additional build-speed analysis — new angles (2026-11-17 research)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


This supplements `BUILD_SPEED_IMPROVEMENT_PLAN.md`. These are the angles we had
**not** covered before this research round.

---

## NEW ANGLE 1 — Duplicate crate versions are being compiled multiple times

Measured from `Cargo.lock` and the actual rlibs in `$env:PHOENIX_TARGET_DIR\release\build`:

| Crate | Versions in lock | Distinct rlibs built |
|---|---|---|
| `syn` | 1.0.109, 2.0.119, **3.0.9** | 4 copies |
| `rand` | 0.8.8, 0.9.5, **0.10.3** | 6 copies |
| `hashbrown` | 0.12.3, 0.14.5, 0.15.5, 0.16.1, **0.17.1** | 6 copies |
| `darling` | 0.20.11, 0.23.0, 0.24.1 | 6 copies |
| `getrandom` | multiple | 8 copies |
| `windows_sys` | multiple | 8 copies |

**Why:** a dependency graph where different crates require different major versions
cannot unify them. Cargo's `resolver = "2"` (already set) unifies what it can, but
not incompatible majors.

**What can be done:**
- `cargo tree -d` shows exactly which dependents pull each version.
- `cargo update -p <crate> --precise <version>` can sometimes align minors
  (e.g. get all `0.10.x` users onto one patch).
- `resolver = "3"` + `[resolver] feature-unification = "workspace"` (Cargo Book,
  **nightly/unstable**) reduces *feature-set* rebuilds, not version duplication —
  only useful if you switch toolchains.

**Verdict:** version duplication is real but mostly driven by third-party crates
(surrealdb, sqlx, boa, reqwest transitive deps). Fixing it means upgrading those
dependencies, which risks breaking the working code. **Not safe now.** Worth a
dedicated task after everything is verified, using `cargo tree -d` first.

---

## NEW ANGLE 2 — `-C share-generics=y` (measured guide, gpoblon.net)

> "Shares monomorphized generics across codegen units within the same crate,
> avoiding redundant work per CGU. Only meaningful at higher codegen-units; pairs
> well with opt-level=0."

This is directly relevant: our hub crates have `codegen-units = 16` and
`opt-level = 0/1` — exactly the configuration where share-generics helps. It could
cut the duplicated monomorphization work inside `store.rs`'s 1,523 async fns.

**How:** `-Cshare-generics=y` via `RUSTFLAGS` or profile. Needs a clean rebuild to
take effect (changes fingerprint), so **do not apply during build12**. Low runtime
risk (it is a codegen optimization, not a semantic change), but must be measured.

---

## NEW ANGLE 3 — Build-script invalidation diagnosis (mehdi.cz diagnostic tree)

A build script with a bad `rerun-if-changed` declaration can rebuild **on every
invocation** — including incremental ones — with no obvious error. Our four
`build.rs` scripts declare inputs:
- `provider-types`: `rerun-if-changed=canonical_models.json` ✅ correct
- `localization`: `rerun-if-changed=locales/` ✅ directory, probably fine
- `security`: `rerun-if-changed=build.rs`, env vars ✅ correct; Linux-only C build
- `runtime`: `rerun-if-changed=build.rs` ✅ correct

**Diagnostic:** run `Get-Content` of a build twice with no changes — if it compiles
anything, read `CARGO_LOG=cargo::core::compiler::fingerprint=info` before touching
settings. We have not done this; it is free and reversible, and should be part of
the post-build verification.

---

## NEW ANGLE 4 — Profiling tools to find the *true* bottleneck (before changing more)

From InfoWorld / corrode.dev / mehdi.cz:

| Tool | Gives | Needs |
|---|---|---|
| `cargo build --timings` | HTML Gantt of crate times, link time, critical path | stable ✅ |
| `cargo bloat --time` | per-crate build time | cargo-bloat install |
| `cargo llvm-lines` | which generic functions generate the most LLVM IR | cargo-llvm-lines install |
| `-Ztime-passes` | phase breakdown inside one crate (e.g. LLVM_passes 4.0 s vs type_check 0.008 s in mehdi.cz's example) | nightly |
| `-Zmacro-stats` | lines generated per macro | nightly |
| `-Zprint-mono-items=yes` | all monomorphized items | nightly |
| `samply record cargo build` + `-Zhuman_readable_cgu_names=yes` | which CGU is slow | nightly |

**Key insight from mehdi.cz:** in his example, type checking was **0.008 s of a
5.167 s compile** — LLVM dominated. This matches our findings (`opt-level` did not
change memory because the cost is in mono/codegen). **Measure before acting.**

---

## NEW ANGLE 5 — Cargo `--timings` before/after one change only

The 5-metric harness (kunalganglani.com):
1. Cold build (clean target) — baseline
2. Warm build (no edits) — should compile nothing
3. Incremental (one-line edit in a leaf crate) — should recompile 1 crate
4. Cache hit rate (sccache — not applicable here, removed)
5. Link time

Rule: **same target, same features, same toolchain, same flags** every time.
We violated this earlier (changing `lto` invalidated all 79 crates) — that is exactly
why the diagnosis took so long.

---

## NEW ANGLE 6 — Feature unification (`resolver = "3"`) is NOT a fix here

Cargo Book suggests `[resolver] feature-unification = "workspace"` to reuse more
dependency builds when switching between packages. But:
- requires nightly/unstable,
- our build is a single package (`-p phoenix-cli`) so there is no switching,
- it can mask missing feature declarations.

**Not applicable.**

---

## NEW ANGLE 7 — `cargo add-dynamic` (dynlib dependencies) — not applicable

InfoWorld: wrapping dependencies as dynamic libraries speeds up linking dramatically.
But Phoenix deploys as a single self-contained binary; dynlibs would break that and
aren't native to Rust's toolchain. **Reject.**

---

## Final ranked list of *new* ideas after this round

| Rank | Idea | Safety | When |
|---|---|---|---|
| 1 | Run `cargo build --timings` on the finished tree, read the Gantt | zero risk | after build12 |
| 2 | No-op build twice + fingerprint log → find any always-dirty build script | zero risk | after build12 |
| 3 | `cargo tree -d` → find duplicate versions that could be aligned | zero risk | after build12 |
| 4 | `-Cshare-generics=y` experiment on hub crates | low, but changes fingerprints → separate rebuild | after verification, measured |
| 5 | Try nightly `-Zthreads=8` (published 28–44% front-end gain) | low, opt-in toolchain only | optional experiment |
| 6 | Fix duplicate versions by upgrading transitive deps | medium risk to working code | dedicated task, not now |

**Nothing here should be applied while build12 is running.** Every one of these
either changes fingerprints or competes for the 5.9 GB of RAM.
