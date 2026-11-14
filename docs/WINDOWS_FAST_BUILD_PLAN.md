# Phoenix Windows Fast Build & Dev Workflow Plan

This document captures the compile-speed, linking, and low-RAM workflow setup for Phoenix on a Windows laptop (~6 GB RAM).

## 1. Tools & Settings Used

| Component | Location / Setting | Purpose |
| :--- | :--- | :--- |
| **Compiler Cache** | `C:\Users\PREM KUMAR\.cargo\bin\sccache.exe` (`0.19.0`) | Caches compiled Rust crates across rebuilds and branch switches (`10 GiB` max disk cache at `%LOCALAPPDATA%\Mozilla\sccache\cache`). |
| **Cargo Global Config** | `%USERPROFILE%\.cargo\config.toml` | Enables `rustc-wrapper = sccache.exe`, `protocol = "sparse"`, `[profile.dev] debug = "line-tables-only"`, and `[target.x86_64-pc-windows-msvc] linker = "rust-lld.exe"`. |
| **Workspace Scope** | `Cargo.toml` | Sets `default-members = ["crates/hosts/phoenix-cli", "crates/hosts/phoenix-api"]` and excludes `crates/compat` and `crates/test-fixtures` from default workspace builds. |
| **Frontend Bundling** | `frontend/vite.config.ts` | Uses `manualChunks` (`react`, `markdown`, `icons`) for cleaner incremental Vite builds. |
| **Low-RAM Cargo Flags** | `--offline -j 1` | Prevents `rustc` and the linker from thrashing RAM/pagefile on ~6 GB RAM. |

> **Important:** Do **not** alter SurrealDB optimization settings in `Cargo.toml` as a compile-speed workaround, and do **not** set `linker = "rust-lld.exe"` directly on `x86_64-pc-windows-gnu` (it breaks MinGW CRT/stdio initialization).

---

## 2. One-Time Local PowerShell Setup (`windows-msvc` + `rust-lld.exe`)

Because `vs_BuildTools.exe` and `rustversion`'s build script (`0xC0000142` in restricted agent runners) require a regular local PowerShell session, run these steps from `C:\Users\PREM KUMAR\Videos\phoenix`:

### Step 1: Install Visual Studio 2022 Build Tools (`VCTools`)
Provides `kernel32.lib`, `msvcrt.lib`, Windows SDK libraries, and `cl.exe` (~4–6 GB on disk; required so `rust-lld.exe` can link on `windows-msvc`):

```powershell
Start-Process -Wait -FilePath "C:\Users\PREM KUMAR\Videos\phoenix\.tmp\vs_BuildTools.exe" -ArgumentList "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive --norestart --wait"
```

### Step 2: Switch Rust Default Host Toolchain to `windows-msvc`
```powershell
rustup default stable-x86_64-pc-windows-msvc
```

### Step 3: Warm `sccache` and Build `phoenix.exe`
```powershell
cd "C:\Users\PREM KUMAR\Videos\phoenix"
$env:TEMP = 'C:\Users\PREM KUMAR\Videos\phoenix\.tmp'
$env:TMP = $env:TEMP
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
cargo build -p phoenix-cli --bin phoenix --offline -j 1
```

### Step 4: Verify `sccache` Cache Hits
```powershell
sccache --show-stats
```
Use `sccache --zero-stats` anytime to reset counters.

---

## 3. Fast Daily Development Loop

1. **Iterate with `cargo check` (skip codegen & linking):**
   ```powershell
   cargo check -p <touched-crate> --offline -j 1
   ```
2. **Run targeted tests only while coding:**
   ```powershell
   cargo test -p <touched-crate> <test_name> --offline -j 1
   ```
3. **Build `phoenix.exe` only when ready for live runtime/browser verification:**
   ```powershell
   cargo build -p phoenix-cli --bin phoenix --offline -j 1
   ```
4. **Iterate on Frontend independently:**
   - Run `bunx tsc --noEmit` and targeted `node --test` scripts in `frontend/` for fast feedback.
   - Run `bun run build` only when updating `frontend/dist` for `phoenix.exe`.
5. **Save RAM during big links:** Close unused heavy browser tabs/apps before linking `phoenix.exe`.
