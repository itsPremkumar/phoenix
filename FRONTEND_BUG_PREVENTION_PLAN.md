# Phoenix Frontend Bug-Finding & Fixing Plan (development-time, "as strict as it gets")

Goal: every bug class that *can* be caught mechanically is caught before code lands -
type errors, lint errors, dead code, architecture violations, a11y defects, unhandled
rejections, missing effect cleanups, untested behavior - and the rest is caught at
runtime. There is no such thing as 100% bug-free; the achievable target is:

> No known bug class passes silently. Every new rule starts at `warn`, ratchets to
> `error` at zero findings, and is never suppressed to get green.

Current assets in this repo: `strict` + `noUncheckedIndexedAccess` +
`exactOptionalPropertyTypes` tsc, `biome.json`, 4698 `node --test` unit tests,
Playwright e2e, bundle budget.

Current gaps found while auditing: `"lint": "bun run typecheck"` (Biome is never run
by `verify`), no component-render tests at all, tests assert on source *text*
(`source.indexOf("const reload = useCallback(")`), `allowJs: true` with no JS in src,
and no git hooks.

---

## Layer 1 - Compiler: the strictest practical tsconfig

Already on: `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`,
`noImplicitOverride`, `noFallthroughCasesInSwitch`.

Add (each one is a bug class made impossible):

```jsonc
{
  "noUnusedLocals": true,           // dead state/vars left by refactors
  "noUnusedParameters": true,       // stale handler args
  "noImplicitReturns": true,        // a branch that forgets to return a value
  "noPropertyAccessFromIndexSignature": true, // dot-access on untyped maps
  "verbatimModuleSyntax": true,     // type-only imports stay erasable
  "erasableSyntaxOnly": true,       // no enums/namespaces/param-props (TS 5.8+)
  "moduleDetection": "force",
  "allowUnreachableCode": false,
  "allowUnusedLabels": false,
  "forceConsistentCasingInFileNames": true
}
```

Also:
- `allowJs: false` - every file in `src/` is `.ts/.tsx`; `true` only hides errors.
- Evaluate **TypeScript 7** (native compiler, ~10x faster typecheck): upgrade in a
  branch, confirm `exactOptionalPropertyTypes`/`noUncheckedIndexedAccess` behavior
  is identical on this codebase, keep only if the diagnostics match.
- `bunx type-coverage --strict --at-least 100` to find `any` leaks; ratchet a
  minimum percentage if 100 is not reachable yet.
- Optional: `ts-reset` so `JSON.parse`/`filter`/`includes` return honest types.

**Catches:** wrong shapes, forgotten returns, dead code, implicit any.
**Cost:** one-time error triage, then zero.

## Layer 2 - Lint: two-speed linting

### 2a. Biome (already installed - wire it up!)
Today `verify` never runs Biome. Fix:
- `"lint": "biome check --error-on-warnings ."` and keep tsc as `"typecheck"`.
- Escalate to error at zero findings:
  - `correctness/useExhaustiveDependencies` (stale-closure bugs in effects)
  - `suspicious/noExplicitAny`
  - `correctness/noUnusedImports`, `noUnusedVariables`, `noUnusedFunctionParameters`
  - `correctness/useHookAtTopLevel` (conditional hook calls)
  - `a11y/*` group (Biome ships the jsx-a11y rules)
- `linter.domains.react: "recommended"` in Biome 2.x.
- Never `biome-ignore` without a written reason; `reportUnusedDisableDirectives: "error"`.

### 2b. Oxlint (fast deep pass - 2026 standard)
`oxlint` is 50-100x faster than ESLint and now ports 870+ rules including
react-hooks, jsx-a11y, import and **22 React-Compiler-powered Rules-of-React rules**.
- `bun add -D oxlint`, config `.oxlintrc.json` with `plugins: ["react", "react-hooks", "jsx-a11y", "import", "typescript"]`.
- Enable the React Compiler rules (catches conditional hooks, mutation of props/state,
  hook rules violations) - these are the same validation passes the compiler runs.
- Type-aware rules via `oxlint-tsgolint` where supported (no-floating-promises,
  no-misused-promises - the async bug classes).

### 2c. React-specific bug catchers
- `eslint-plugin-react-you-might-not-need-an-effect` (`strict` preset): flags
  derived state in effects, state adjusted on prop change, chained setStates,
  passing state up - the most common React logic bugs.

### 2d. Only if a rule you need exists solely in ESLint
Keep a minimal ESLint 9 flat config with `typescript-eslint` `strictTypeChecked` +
`stylisticTypeChecked` for those rules; disable everything oxlint already covers.
Full `strictTypeChecked` from day one if you accept the noise: no-floating-promises,
no-misused-promises, await-thenable, no-unnecessary-condition, switch-exhaustiveness-check.

**Performance budget:** pre-commit oxlint+biome < 5 s; type-aware pass on pre-push.

## Layer 3 - Architecture and dead code gates

- **dependency-cruiser**: rules for this repo's boundaries - `components/*` may not
  import `components/sections/*` internals, `lib/*` may not import `components/*`,
  no cycles, no orphans, no deprecated entry points. Architecture bugs (circular
  imports are a classic cause of runtime `undefined` in Vite) stop being possible.
- **knip**: unused files, exports and dependencies (the frontend has 193 lib modules -
  dead exports accumulate).
- **jscpd** (optional): duplicate-code threshold ratchet.

## Layer 4 - Runtime safety net (catches what static tools cannot)

- **Error boundaries per workspace section**, not only the root. `WorkspaceSections`
  renders a section inside its own boundary so one crashing view cannot blank the shell.
  Root `ErrorBoundary` stays for the rest.
- **Global handlers**: `window.onerror` + `unhandledrejection` feed the existing bounded,
  redacted `debug-log`; optionally Sentry (release-tagged, source maps uploaded - not
  committed) for field errors. Error boundaries report to the same sink.
- **Boundary validation**: every API response goes through `api-envelope` / Zod-style
  checks at the edge before it reaches components (the repo already has envelope
  coercers; extend rather than duplicate).
- **Abort + cleanup discipline**: every effect that subscribes (SSE channel, interval,
  window listener, observer) returns cleanup; `AbortController` on every fetch tied to a
  thread/view. Add a StrictMode double-mount test asserting exactly one network read per
  resource.
- **React `<Activity>`** (React 19.2): hide inactive workspace views instead of
  unmounting, preserving state and cutting remount bugs.

## Layer 5 - Testing ladder (currently the weakest layer)

1. **Keep node --test for pure logic** (`lib/*.ts` compiled under test via .mjs loaders).
2. **Add Vitest + @testing-library/react + jsdom** (or `vitest browser mode` with
   Playwright provider for real browsers). Today there are zero component-render tests;
   the source-text assertions (`source.indexOf(...)`) both break on refactors and pass
   while behavior is broken. New component tests assert observable behavior
   (role/text/aria), not source strings.
3. **vitest-axe / axe-core** on rendered sections + Playwright e2e: zero serious a11y
   violations.
4. **fast-check property tests** for the pure reducers/parsers where bugs hide:
   `sse-reducer` (any event sequence never throws), `transcript-window`,
   `markdown` sanitization (never emits raw HTML from untrusted input), `api-envelope`.
5. **Playwright** e2e already exists; add a smoke matrix for every workspace view with
   axe scan.
6. **Mutation testing (StrykerJS + Vitest)** on `lib/` and reducers: a test suite is
   only as good as the mutants it kills; aim for a ratcheting mutation score instead of
   a coverage number. Coverage thresholds (`vitest --coverage`) are the cheap proxy.

## Layer 6 - Hooks and CI (the "automatic" part)

**lefthook.yml** (Rust binary, runs commands in parallel, no node dependency):
```yaml
pre-commit:
  parallel: true
  commands:
    biome:   { glob: "frontend/**/*.{ts,tsx}", run: "bunx biome check --write {staged_files}" }
    oxlint:  { glob: "frontend/**/*.{ts,tsx}", run: "bunx oxlint {staged_files}" }
pre-push:
  commands:
    typecheck: { run: "bun run typecheck" }
    tests:     { run: "bun run test" }
    knip:      { run: "bunx knip" }
commit-msg:
  commands:
    message: { run: "bunx commitlint --edit {1}" }  # if conventional commits are wanted
```

**package.json scripts** (one aggregator agents and humans both run):
```json
"check:fast":  "biome check --error-on-warnings . && oxlint .",
"check:types": "tsc --noEmit",
"check:arch":  "depcruise src --config .dependency-cruiser.cjs && knip",
"check:tests": "node --test tests/unit/*.test.mjs && vitest run",
"verify:strict": "bun run check:fast && bun run check:types && bun run check:arch && bun run check:tests && bun run check:dist && bun run check:bundle"
```

**CI**: every gate runs on every push, `continue-on-error` nowhere, reports uploaded
as artifacts. Keep `verify` as the minimum and `verify:strict` as the merge gate.

**IDE loop**: Biome + Oxlint + Error Lens extensions, format-on-save,
`tsc --watch` (already a script), `vitest --watch`.

**Agent loop** (this repo is agent-driven): AGENTS.md already mandates evidence -
make `verify:strict` the single command an agent must show output from before
claiming frontend work is done.

## Layer 7 - Auto-fix policy
- `biome check --write` and `oxlint --fix` for mechanical fixes (imports, style, safe rewrites).
- Anything requiring judgment (type error, failing test, rule with semantic impact) is
  fixed at the cause, never suppressed: no `@ts-ignore`, `eslint-disable`, `biome-ignore`,
  `as any`, non-null `!` - the repo guard already forbids these.
- Ratchet: new rules land as `warn` with a count; the count only goes down; at zero the
  rule flips to `error`.

## Rollout order

| Week | Work |
|---|---|
| 1 | tsconfig flags + `allowJs:false` + wire Biome into verify + a11y/react domains + lefthook pre-commit |
| 2 | Oxlint + React Compiler rules + no-need-effect plugin + dependency-cruiser + knip + `verify:strict` |
| 3 | Vitest + Testing Library + axe on new/changed components + fast-check on SSE reducer; Stryker on `lib/` |
| 4 | Per-section error boundaries + global handlers + StrictMode cleanup tests; CI gate flip |

## What this cannot catch (be honest)
- Business-logic mistakes the tests never think of - address with mutation testing and
  review, not tooling.
- Race conditions in real async flows - partially covered by property tests on reducers
  and StrictMode double-mount tests; full coverage needs real-browser e2e.
- Server/client contract drift - covered only if the envelope validators mirror the
  server schema (keep one schema source).
- Visual regressions - add Playwright screenshots if wanted (not in this plan).

## Non-goals (do not add)
- Storybook, heavy CI matrices, or a second test runner that duplicates node --test.
- `any`-free shortcuts via suppress comments - forbidden by the repo guard.
- Coverage-number theater: mutation score and ratchets decide, not percentages.
