import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { extractApiPaths, matchesManifestPath, normalizePath } from "../support/api-path.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const frontend = path.resolve(here, "..", "..");
const repo = path.resolve(frontend, "..");
const manifest = JSON.parse(
  fs.readFileSync(path.join(repo, "qa", "endpoint-manifest.json"), "utf8"),
);
const manifestPaths = manifest.endpoints.map((entry) => entry.path);
const baseline = JSON.parse(
  fs.readFileSync(path.join(frontend, "tests", "support", "api-contract-baseline.json"), "utf8"),
);

function walk(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, acc);
    else if (/\.(ts|tsx)$/.test(entry.name)) acc.push(full);
  }
  return acc;
}

// These fixtures deliberately contain literal `${...}` placeholders: the
// transport helpers must treat them as expressions, not paste them through.
// Escaped template literals keep the placeholders literal.
test("normalizes template expressions, the /api prefix, query strings and slashes", () => {
  assert.equal(
    normalizePath(`/api/threads/\${encodeURIComponent(id)}/goal?x=1`),
    "/threads/{param}/goal",
  );
  assert.equal(normalizePath("https://example.test/api/a//b/"), "/a/b");
  assert.equal(normalizePath("/memory/facts"), "/memory/facts");
  assert.equal(normalizePath("/api"), "/");
});

test("an expression glued to a segment does not invent a segment", () => {
  assert.equal(normalizePath(`/bots\${suffix}`), "/bots");
  assert.equal(
    normalizePath(`/models/free/catalog\${qs ? \`?\${qs}\` : ""}`),
    "/models/free/catalog",
  );
});

test("matches frontend paths against manifest paths with parameter names", () => {
  assert.equal(
    matchesManifestPath(`/threads/\${id}/runs/stream`, "/api/threads/{thread_id}/runs/stream"),
    true,
  );
  assert.equal(matchesManifestPath(`/runs/\${runId}/cancel`, "/api/runs/:run_id/cancel"), true);
  assert.equal(matchesManifestPath(`/bots\${suffix}`, "/api/bots"), true);
  assert.equal(matchesManifestPath("/memory/facts", "/api/memory/facts"), true);
});

test("rejects paths with a different shape", () => {
  assert.equal(matchesManifestPath("/not/a/real/path", "/api/bots"), false);
  assert.equal(matchesManifestPath(`/threads/\${id}/goal`, "/api/threads/{thread_id}"), false);
});

test("extracts only transport path literals", () => {
  const source = [
    `apiFetch(\`/threads/\${id}/goal\`)`,
    'get("/memory/facts")',
    'const unrelated = get("display-name");',
    `apiUrl(\`/groups/\${name}/stream\`)`,
  ].join("\n");
  assert.deepEqual(extractApiPaths(source), [
    `/threads/\${id}/goal`,
    "/memory/facts",
    `/groups/\${name}/stream`,
  ]);
});

test("every frontend API path is served by the endpoint manifest", () => {
  const unmatched = new Set();
  for (const file of walk(path.join(frontend, "src"))) {
    for (const raw of extractApiPaths(fs.readFileSync(file, "utf8"))) {
      const normalized = normalizePath(raw);
      // Plugin namespaces are mounted dynamically and are not in the host manifest.
      if (normalized.startsWith("/plugins/")) continue;
      if (manifestPaths.some((manifestPath) => matchesManifestPath(normalized, manifestPath)))
        continue;
      unmatched.add(normalized);
    }
  }
  assert.deepEqual(
    [...unmatched].sort(),
    baseline.unmatched,
    "Frontend API paths changed. Fix the path, or update frontend/tests/support/api-contract-baseline.json after review.",
  );
});
