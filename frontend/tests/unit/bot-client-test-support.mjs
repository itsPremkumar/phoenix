import assert from "node:assert/strict";
import { commonJsModule, createNoNetworkTestGlobals } from "../support/test-modules.mjs";
import { requireStub } from "../support/transitive-import-stubs.mjs";

export function loadBotsModule(dependencies = {}) {
  return commonJsModule("bots", {
    require: requireStub(dependencies),
    globals: createNoNetworkTestGlobals(),
  });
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
