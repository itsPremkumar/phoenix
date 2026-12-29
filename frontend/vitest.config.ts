import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

/**
 * Vitest owns the two test layers `node --test` cannot express:
 *
 * - `tests/render`: React component behaviour in jsdom (Testing Library),
 *   asserting on roles, names and aria state - never on source text;
 * - `tests/property`: fast-check properties over the pure reducers/parsers.
 *
 * `tests/unit` stays exclusively owned by `node --test` (`bun run test`). It is
 * excluded here on purpose: running one suite through two runners only hides
 * which runner is authoritative.
 */
export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  test: {
    environment: "jsdom",
    // Limit concurrent jsdom renders so interaction tests stay within their
    // existing per-test timeout during the full suite.
    maxWorkers: 2,
    // Explicit `import { expect } from "vitest"` in every test; no injected
    // globals keeps the test modules ordinary ESM.
    globals: false,
    setupFiles: ["./tests/setup.ts"],
    include: ["tests/render/**/*.test.{ts,tsx}", "tests/property/**/*.test.ts"],
    exclude: ["tests/unit/**", "tests/e2e/**", "node_modules/**", "dist/**"],
    coverage: {
      provider: "v8",
      reporter: ["text", "json-summary"],
      reportsDirectory: "./coverage",
      include: [
        "src/lib/sse-reducer.ts",
        "src/lib/transcript-window.ts",
        "src/lib/api-envelope.ts",
        "src/components/primitives/Button.tsx",
        "src/components/ui.tsx",
      ],
      // Report-only: no thresholds are configured yet, so `--coverage` can
      // never fail the run. Thresholds ratchet once a baseline is recorded
      // (FRONTEND_BUG_PREVENTION_PLAN.md, layer 5).
    },
  },
});
