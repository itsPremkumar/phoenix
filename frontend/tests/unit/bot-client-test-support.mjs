import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { requireStub } from "../support/transitive-import-stubs.mjs";

const compiled = new Map(
  ["api-client", "bots"].map((name) => [
    name,
    ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
  ]),
);

export function loadBotsModule(dependencies = {}) {
  const exports = {};
  new Function("exports", "require", "process", "console", "fetch", compiled.get("bots"))(
    exports,
    requireStub(dependencies),
    { env: {} },
    { error: () => {} },
    () => {
      throw new Error("Raw fetch must not be used");
    },
  );
  return exports;
}

/** The bodies a queued stub answers with, in order. Mirrors apiFetch: non-2xx throws. */
export function makeBotsClient(responses) {
  const queue = [...responses];
  const calls = [];
  const bots = loadBotsModule({
    "./api-client": {
      apiFetch: async (path, init = {}) => {
        calls.push({
          path,
          method: init.method || "GET",
          body: init.body ? JSON.parse(init.body) : undefined,
        });
        const r = queue.shift();
        assert.ok(r, `no canned response queued for ${path}`);
        if (r.status && (r.status < 200 || r.status >= 300)) {
          throw new Error(`Request failed (HTTP ${r.status}).${r.detail ? ` ${r.detail}` : ""}`);
        }
        return { json: async () => r.body };
      },
    },
  });
  return { calls, bots };
}

export const response = (body, status = 200) => ({ body, status });
