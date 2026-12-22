> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

## B4. TypeScript: strictness, API integrity, maintainability

### B4.1 Compiler configuration

Inspect the installed TypeScript version and project structure. Use the
strictest supported settings compatible with the actual toolchain. The intended
baseline includes:

```json
{
  "compilerOptions": {
    "strict": true,
    "noImplicitOverride": true,
    "noImplicitReturns": true,
    "noFallthroughCasesInSwitch": true,
    "noUncheckedIndexedAccess": true,
    "exactOptionalPropertyTypes": true,
    "noPropertyAccessFromIndexSignature": true,
    "forceConsistentCasingInFileNames": true,
    "verbatimModuleSyntax": true,
    "isolatedModules": true,
    "noEmit": true
  }
}
```

Add `noUncheckedSideEffectImports` when supported by the project's TypeScript
version. Pin the toolchain and resolve deprecations during upgrades; do not add
`ignoreDeprecations`, `skipLibCheck`, `@ts-ignore`, `@ts-nocheck`, unsafe casts,
or `any` merely to make the migration pass.

When a temporary compatibility exception is unavoidable, isolate it behind a
typed adapter, record the reason and removal condition, and do not let it
spread. Do not treat `unknown as T` as runtime validation.

### B4.2 Type design

- Prefer `unknown` at untrusted boundaries and narrow it with runtime
  validation.
- Avoid `any`, broad index signatures, unchecked property access, and unsafe
  type assertions.
- Use discriminated unions for state machines, plugin results, command results,
  tool lifecycle, and error categories.
- Use branded/opaque types for identifiers or validated values when accidental
  mixing would be dangerous.
- Keep optional and nullable semantics explicit. `missing`, `null`, and
  `undefined` are not interchangeable.
- Make API DTOs separate from React view models and internal domain models when
  their responsibilities differ.
- Validate all incoming API, IPC, plugin, model, storage, and local persistence
  data with schemas at runtime (for example a maintained schema-validation
  library).
- Derive TypeScript types from the same schema source when practical; avoid
  maintaining duplicated handwritten interfaces and validators.
- Use generated clients/types for backend contracts where stable generation is
  practical. Treat generated files as generated; edit their source
  schema/generator, not the output.
- Avoid giant `Record<string, any>` maps and loosely typed event buses.

### B4.3 Module design and reuse

- Use feature-oriented modules with explicit public exports.
- Prefer named exports and explicit type-only imports where supported by the
  project's conventions.
- Keep dependency direction acyclic; do not let leaf features import the
  application shell.
- Centralize shared domain rules, API clients, schema validators, formatting,
  and capability adapters when semantics truly match.
- Do not build a generic helper just because two code fragments look similar.
  Share behavior only when the underlying contract is the same.
- Avoid barrel files that create circular imports or pull large dependency
  graphs into otherwise small bundles.
- Keep side effects at application/plugin boundaries; keep utility modules
  pure.
- Use typed result patterns for recoverable errors; reserve thrown exceptions
  for exceptional control flow and boundary handling.
- Do not silently swallow promise rejections. Every async call must have an
  owner and an error path.

### B4.4 Frontend/backend contract safety

- The backend is authoritative for authorization, capability grants,
  validation, and durable state transitions.
- React visibility/disabled state is not a security boundary.
- Validate IPC and plugin messages on both send and receive boundaries when
  they cross trust or version boundaries.
- Keep command names, payload schemas, result schemas, and permissions in one
  discoverable contract location.
- Make breaking API changes explicit and versioned. Support a defined
  compatibility window if old plugin UIs may still be loaded.
- Do not allow a UI plugin to call arbitrary backend commands simply because it
  knows the command name.

## B5. React frontend: rendering, state, bundle, and interaction performance

### B5.1 Measure before memoizing

- Use React DevTools Profiler and/or the React Profiler API to identify
  components that render too often or take too long.
- Capture a reproducible interaction and production-like build. Development
  Strict Mode intentionally adds extra checks and can change render counts.
- Separate render cost, layout/paint cost, network delay, and backend delay. Do
  not blame React for a slow database or provider call.
- Prefer the React Compiler when supported by the actual React/build stack.
  Confirm compilation and inspect diagnostics; introduce it incrementally if
  the app has unsupported patterns.
- Do not wrap every function in `useCallback`, every value in `useMemo`, or
  every component in `memo`. Manual memoization is for measured cases, library
  stability contracts, or specific identity-sensitive effects - not
  decoration.

### B5.2 State architecture

- Keep state as close as possible to the feature that owns it.
- Separate server state, transient UI state, persisted preferences, and derived
  state.
- Do not duplicate derived values in state. Derive them from the canonical
  source or a memoized selector when measurement justifies it.
- Normalize large collections by stable IDs and avoid copying entire
  histories/agent trees for small updates.
- Use selectors or fine-grained subscriptions so one plugin's state change does
  not rerender the entire shell.
- Avoid giant global stores with unrelated slices and implicit cross-plugin
  coupling.
- Keep event subscriptions, timers, WebSocket listeners, and observers within
  clear component/service lifecycles; clean them up deterministically.
- Abort stale fetches and ignore stale responses. Handle retries and reconnects
  with bounded exponential backoff and jitter.
- Debounce high-frequency user input where it helps; do not debounce
  security-sensitive state or user-visible feedback without reason.

### B5.3 Rendering and large data

- Lazy-load plugin routes and heavy panels. Use `React.lazy`/`Suspense` or the
  router/bundler equivalent when supported.
- Virtualize large chat histories, event streams, tool logs, agent lists,
  memory records, and Kanban boards.
- Paginate or incrementally load history instead of rendering all records.
- Keep list keys stable and derived from persistent identities, not array
  positions for reorderable data.
- Avoid expensive filtering/sorting in render on every keystroke; use efficient
  selectors and measured memoization.
- Avoid effects for values that can be computed during render.
- Do not perform synchronous large JSON parsing, diffing, or markdown rendering
  on the UI thread without measuring and, if needed, moving work to a Worker.
- Prefer transitions/deferred rendering for non-urgent large UI updates when
  they improve responsiveness.
- Use error boundaries and explicit loading/empty/error/permission states
  around plugin views.

### B5.4 Bundle and asset performance

- Inspect production bundle/chunk analysis before adding bundle optimizations.
- Avoid importing an entire icon, date, chart, or utility library for a few
  functions when tree-shakable imports or smaller alternatives exist.
- Split large plugin-specific dependencies from the base shell.
- Avoid duplicate versions of the same large package; resolve dependency
  duplication deliberately.
- Lazy-load rarely used editors, terminal emulators, graph visualizations, code
  viewers, and media tools.
- Optimize image dimensions/formats and lazy-load off-screen images.
- Avoid shipping server-only code, credentials, or secret configuration to the
  browser.
- Keep source maps and production diagnostics aligned with the deployment's
  security policy.

### B5.5 Accessibility and UX are quality requirements

- Maintain keyboard navigation, semantic elements, focus handling,
  screen-reader labels, and sufficient contrast.
- Loading and streaming UI must not trap focus or continuously shift the user's
  viewport.
- Provide cancellation for long-running agent tasks and visible state for
  queued/running/blocked/failed/completed operations.
- Do not use animation as a substitute for clear state; respect reduced-motion
  preferences.

### B5.6 Frontend anti-patterns (from measured Phoenix work)

- Update the UI at perception frequency (~16 ms, batched via `requestAnimationFrame`), never at data frequency (dispatching state per SSE event).
- Triage `set-state-in-effect`: external-sync (document why), derivable-in-render (remove the effect), or event-caused (move to the event handler).
- One static import defeats a lazy boundary (`INEFFECTIVE_DYNAMIC_IMPORT`); dual static + dynamic imports break chunking.
- No `Date.now()` or ref reads during render; no array-index keys for reorderable lists.
- Every subscribing `useEffect` returns cleanup. A StrictMode double-mount test must assert exactly one network read per resource.
- Use per-section error boundaries around plugin views.
- Validate response envelopes at the API edge, not inside components.
- Do not virtualize short lists - Ctrl+F cannot see unmounted rows.
