# Build optimization results — `optimize/code-and-build` worktree

Machine: 5.9 GB RAM / 16 cores / `-j 1` mandatory · rustc 1.100.0 stable-msvc + rust-lld · sccache off
Target dir for every measurement in this file: `C:\phx-opt` (cold-started fresh for baseline).
Toolchain: `stable-x86_64-pc-windows-msvc` pinned in rust-toolchain.toml. Flags constant between measurements.

## Baseline (B1) — pristine tree @ f5d67de

Command: `cargo build --release -p phoenix-cli -j 1 --timings` (WMI-detached, TEMP redirected to `C:\phx-opt\build-tmp`)

- Status: PENDING
- Wall time: —
- Top 3 crates: —
- Link time: —

## No-op builds (B2)

- No-op 1: —
- No-op 2: —

## Duplicate versions (B3)

Full list: `.tmp/cargo_tree_dupes.txt` (2038 lines, captured 2026-11-17).
Cross-version dupes observed: darling 0.20/0.23/0.24, base64 0.22/0.23, bitflags 1/2, block-buffer 0.10/0.12, convert_case 0.10/0.11, cpufeatures 0.2/0.3, crypto-common 0.1/0.2, aho-corasick (same-version feature split), anyhow (same-version feature split), data-encoding (same-version feature split).
Safe alignments attempted: — (none yet)
Result: —

## Experiments (B4) — one change at a time, each with before/after

| # | Change | Cold/incremental | Before | After | Verdict |
|---|---|---|---|---|---|
| 1 | `-Cshare-generics=y` | — | — | — | — |
| 2 | `[profile.fast]` (opt 2, cgu 16, incremental) | — | — | — | — |
| 3 | nightly `-Zthreads=8` (optional path only) | — | — | — | documented, not adopted |

## A-part effects on compile time

(store.rs split is not expected to change a COLD full build — it changes per-domain rebuild granularity. Measured where meaningful.)
