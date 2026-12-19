# Phoenix Frontend Strict-Compiler Expansion Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the last gaps between this frontend's dev-time checks and the strictest practical 2026 setup, so every mechanically-detectable bug class is caught before code lands.

**Architecture:** Keep the existing Rust-speed pair (Biome + Oxlint) and the native TypeScript 7 compiler; add the one missing engine (type-aware Oxlint via tsgolint), one tsconfig flag, the `allowJs` honesty fix, and global error capture. Each rule starts at `warn` with a recorded count and flips to `error` only at zero - never by suppression.

**Tech Stack:** TypeScript 7.1.2 (native), Oxlint 1.98 + oxlint-tsgolint 7, Biome 2.6.11, React 19.3, Vite 8.4, lefthook, `node:test` + Vitest.

**Spec:** `FRONTEND_BUG_PREVENTION_PLAN.md` (rule rationale), `FRONTEND_STACK_ASSESSMENT.md` (tool decisions), `docs/superpowers/plans/2026-12-19-frontend-full-optimization.md` (the optimization program this follows).

## Global Constraints

- No suppression comments (`eslint-disable`, `biome-ignore`, `@ts-ignore`, `@ts-expect-error`); no `as any`, `as unknown as T`, non-null `!`.
- Never weaken, delete or skip a test or gate. A stale pin is re-pinned to the canonical shape and the change is stated in the commit.
- Every new rule starts at `warn` with a recorded count; it becomes `error` only when the count is zero.
- Shared resources are serialized: one `vite build` at a time (`--outDir dist-<case>`, deleted afterwards); Cargo with `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`.
- `frontend/package.json` `engines` stays `node >=24 <25`; Bun 1.5.0 remains the package manager.

## Review Focus

- A type-aware rule that fires on the harness `.mjs` files (data-URL modules) must be scoped to `src/`, not blanket-disabled.
- `noPropertyAccessFromIndexSignature` primarily affects `Record<string, unknown>` envelope reads - fix them with explicit brackets or typed records, never with `as`.
- Global error capture must not log prompts, tokens or API bodies - reuse the existing redaction in `debug-log`.
- tsgolint needs a TypeScript >= 7 program and a tsconfig without legacy options; a future downgrade of TypeScript would break it silently.
- `@typescript/typescript6` exists only for the test harnesses - it must not become the type-aware program's compiler.

---

## Bug class → tool matrix (what "all possible" means here)

| Bug class | Tool that catches it | State |
|---|---|---|
| Type errors, null/undefined, excess props | `tsc` (TS 7 native) | ON |
| Unknown keys hidden by index signatures | `noPropertyAccessFromIndexSignature` | **Task 1** |
| JS files sneaking into src untyped | `allowJs: false` | **Task 1** |
| Floating/unhandled promises, async misuse | type-aware Oxlint (tsgolint) | **Task 2-3** |
| Hook order, stale deps, compiler rules | Oxlint react + React Compiler | ON |
| Re-render hazards (pure/refs/immutability) | React Compiler diagnostics | ON (documented tail) |
| a11y (roles, labels, key handlers) | Biome a11y + jsx-a11y + axe tests | ON |
| Unhandled runtime errors / rejections | global capture -> debug log | **Task 4** |
| Dead code, cycles, layering | knip + dependency-cruiser | ON (0 violations) |
| Bundle regressions | bundle budget ratchet | ON |
| Any-leaks at the type level | `type-coverage` | **Task 5 (evaluate)** |
| Duplication, mutation-proof tests | jscpd, Stryker | **Task 5 (evaluate)** |

---

### Task 1: tsconfig honesty flags

**Files:**
- Modify: `frontend/tsconfig.json`
- Modify: whatever `noPropertyAccessFromIndexSignature` flags (measured first).

**Interfaces:**
- Produces: `allowJs: false`, `noPropertyAccessFromIndexSignature: true`; later tasks assume the compiler is at exit 0 with these on.

- [ ] **Step 1: Flip the flags**

```jsonc
    "allowJs": false,
    "noPropertyAccessFromIndexSignature": true,
```

- [ ] **Step 2: Run and record**

Run: `cd frontend; bun run typecheck`
Expected: a list of `TS4111: Property 'x' comes from an index signature, so it must be accessed with ['x']` (count it) and no `allowJs` fallout (nothing in the include list is JS).

- [ ] **Step 3: Fix each at the cause**

For a real record, name the field (`row["thread_id"] as string` is a cast - instead type the record: `interface ThreadRow { thread_id: string }`). For genuinely dynamic maps keep `row["x"]` with an `optStr(row["x"])`-style narrowing (the envelope helpers already exist in `lib/api-envelope.ts`).

- [ ] **Step 4: Gate**

Run: `bun run typecheck; bun run test; bunx vitest run`
Expected: typecheck 0, suite 4777+/0, vitest 54+.

- [ ] **Step 5: Commit**

```bash
git commit -am "build(frontend): strict index-signature access and no JS in src"
```

---

### Task 2: type-aware linting engine

**Files:**
- Modify: `frontend/package.json` (devDependency `oxlint-tsgolint@^7`)
- Modify: `.oxlintrc.json`
- Modify: `frontend/package.json` scripts (`lint:fast` stays syntactic; add `lint:types`)

**Interfaces:**
- Consumes: TS 7 program, tsconfig without `baseUrl` (already true).
- Produces: `bun run lint:types` = `oxlint --type-aware src`.

- [ ] **Step 1: Install and run a baseline**

```bash
bun add -d oxlint-tsgolint@7
bunx oxlint --type-aware src
```

- [ ] **Step 2: Configure only type-aware rules, scoped to src**

```jsonc
{
  "options": { "typeAware": true },
  "rules": {
    "typescript/no-floating-promises": ["warn", { "ignoreVoid": true }],
    "typescript/no-misused-promises": "warn",
    "typescript/await-thenable": "warn",
    "typescript/no-unnecessary-condition": "off"
  }
}
```

Keep `no-unnecessary-condition` off until the baseline is reviewed - it fires on every intentional defensive check.

- [ ] **Step 3: Record the baseline counts per rule in the plan status table**

- [ ] **Step 4: Commit** (config only, no source fixes yet)

---

### Task 3: ratchet the type-aware rules to zero

**Files:** the files reported by `bunx oxlint --type-aware src`, one rule at a time.

- [ ] **Step 1: `no-floating-promises`** - every finding is either `void promise` (intentional fire-and-forget, allowed by `ignoreVoid`) or a real missing await. Fix the real ones (add `await`, return the promise, or handle the rejection).
- [ ] **Step 2: `no-misused-promises`** - `onClick={async () => ...}` on a void prop: wrap in `() => { void run(); }` or make the handler non-async.
- [ ] **Step 3: `await-thenable`** - remove `await` from non-promises or fix the value.
- [ ] **Step 4: Flip to `error` only when each rule is at zero**, and add `lint:types` to the pre-push hook in `lefthook.yml`.
- [ ] **Step 5: Gate** `bun run typecheck; bun run lint:types; bun run test`.

---

### Task 4: global error capture (TDD)

**Files:**
- Modify: `frontend/src/lib/debug-log.ts` (re-add the handler installer, bounded and redacted)
- Modify: `frontend/src/main.tsx`
- Test: `frontend/tests/unit/global-error-capture.test.mjs`

- [ ] **Step 1: Write the failing test** - installs the handlers on a stub window, dispatches `error` and `unhandledrejection`, asserts one redacted debug entry each with the bounded ring intact.
- [ ] **Step 2: Run it, watch it fail.**
- [ ] **Step 3: Implement**

```ts
export function installGlobalErrorCapture(host: Window = window): () => void {
  const onError = (event: ErrorEvent) => debugLog.warn("window.error", event.message);
  const onRejection = (event: PromiseRejectionEvent) => debugLog.warn("unhandledrejection", String(event.reason));
  host.addEventListener("error", onError);
  host.addEventListener("unhandledrejection", onRejection);
  return () => {
    host.removeEventListener("error", onError);
    host.removeEventListener("unhandledrejection", onRejection);
  };
}
```

Call it once in `main.tsx`. Redaction stays in `debugLog` (never log the raw event object).

- [ ] **Step 4: Gate** the new test + `node --test tests/unit/debug-log.test.mjs`.
- [ ] **Step 5: Commit.**

---

### Task 5: evaluate-only spikes (each with a decision criterion)

- [ ] **`ts-reset`** - adopt only if `JSON.parse`/`filter`/`includes` hidden-any sites exist beyond the envelope helpers; criterion: at least 5 real sites it would type better.
- [ ] **`type-coverage --strict`** - record the percentage; adopt a ratchet only if it is stable across runs (criterion: identical percentage on two runs).
- [ ] **`jscpd`** - record the duplication percentage; set a threshold one point above it, never tighter on the first pass.
- [ ] **Stryker** on `lib/` + reducers - adopt only if the full mutant run finishes under 10 minutes locally; otherwise record the cost and skip.

Each spike ends with "adopt" or "skip" written into this document with the measured number.

---

### Task 6: hooks and documentation

**Files:** `lefthook.yml`, `FRONTEND_BUG_PREVENTION_PLAN.md`, this plan.

- [ ] pre-commit stays lint-only (fast); pre-push gains `lint:types` after the existing jobs (serialized - `parallel: false` is already set because parallel gates exhausted memory).
- [ ] Update the bug-prevention plan's layer table with the final state.
- [ ] Gate: a push runs all gates green.

---

## Self-review notes

- The plan adds one dependency (`oxlint-tsgolint`), one tsconfig flag pair, one runtime guard and four decision spikes - nothing speculative is adopted without a measured criterion.
- Every rule is ratcheted, never suppressed; the existing 0-error state must not regress.
- Browser-only checks (Lighthouse, Playwright) are still out of scope here and stay in the optimization plan's FE-G1.

---

## Task 5 decisions (evaluate-only spikes, measured 2026-12-19)

Environment: Bun 1.5.0, Node 24.21.0, TypeScript 7.1.2 (native), `@typescript/typescript6` 6.0.2 present. Commands run from `frontend/`; raw evidence in `frontend/.verification/task5-spikes.md`.

| Spike | Measured number | Decision |
|---|---|---|
| `ts-reset` | 25 `.includes()` cast sites (array cast to satisfy the needle type) + 6 unguarded `JSON.parse` assignments where `any` flows on + 5 direct `JSON.parse(...) as` casts | **ADOPT** (>= 5 real sites; no install in this task) |
| `type-coverage --strict` | **99.45%** (268286 / 269768) - identical on two consecutive runs | **ADOPT a ratchet at 99.45%** |
| `jscpd` | **0.17%** duplicated lines (323 / 184946, 13 clones, 0.16% tokens); 2.5 s wall clock | **ADOPT threshold 1.17%** (one point above; never tighter on the first pass) |
| Stryker | Install **28.1 MB** unpacked (162 packages, registry closure); expected runtime for `src/lib` (200 files / 57,317 lines / thousands of mutants x vitest re-run per mutant) **>= ~80 min**, and only 5 `src/lib` modules are reachable from vitest tests | **SKIP** - fails the < 10 min criterion; rerun only with explicit user approval |

Exact commands:

```powershell
rg -n "as readonly string\[\]\)\.includes|as string\[\]\)\.includes" src
rg -n "JSON\.parse\(" src
rg -n "\.filter\(Boolean\)" src
bunx type-coverage --strict --detail 2>&1 | Select-Object -Last 5   # run twice
bunx jscpd src --min-lines 20 --reporters console
```

`ts-reset` detail: the 25 cast sites are the strongest signal; `.filter(Boolean)` contributes 53 call sites but most are `split(...).filter(Boolean)` on `string[]` with no narrowing benefit, so they were not counted. `type-coverage` ran successfully on TS 7 - no compatibility block. `jscpd` threshold is deliberately loose on the first pass (0.17% -> 1.17%) and can be tightened after the baseline is recorded. Stryker was not installed or run; the 28.1 MB is the resolved dependency closure and the runtime is an estimate from the mutant-point count and the 4.62 s vitest suite.
