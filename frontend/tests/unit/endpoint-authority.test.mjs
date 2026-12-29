import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { createFrontendRepositoryContext } from "../support/repository-paths.mjs";

// Guards the endpoint authority: the frontend fallback must equal
// config/endpoints.json and no production source may hardcode the API origin.
// The first test is a negative control proving the detector can fail.

const {
  frontendRoot: frontend,
  readRepository,
  readFrontend,
} = createFrontendRepositoryContext(import.meta.url);
const authority = JSON.parse(readRepository("config/endpoints.json"));
const endpointsSource = readFrontend("src/lib/phoenix/endpoints.ts");

function fallbackEntries(source) {
  const block = /const FALLBACK[^=]*=\s*\{([\s\S]*?)\};/.exec(source);
  if (!block) return {};
  const entries = {};
  for (const match of block[1].matchAll(/(\w+):\s*(?:"([^"]+)"|(\d+))/g)) {
    entries[match[1]] = match[2] ?? Number(match[3]);
  }
  return entries;
}

function hardcodedApiOrigins(files) {
  const pattern = /https?:\/\/(?:127\.0\.0\.1|localhost):8181\b/;
  return files.filter(({ text }) => pattern.test(text)).map(({ file }) => file);
}

test("the detector catches a hardcoded API origin (negative control)", () => {
  assert.deepEqual(
    hardcodedApiOrigins([{ file: "bad.ts", text: 'const base = "http://127.0.0.1:8181";' }]),
    ["bad.ts"],
  );
});

test("the frontend fallback equals config/endpoints.json", () => {
  const fallback = fallbackEntries(endpointsSource);
  for (const key of [
    "host",
    "phoenix",
    "dev_ui",
    "surreal",
    "ollama",
    "lm_studio",
    "vllm",
    "peer_hints",
    "otlp",
  ]) {
    assert.deepEqual(fallback[key], authority[key], `${key} drifted from config/endpoints.json`);
  }
});

test("no production frontend source hardcodes the API origin", () => {
  const files = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (/\.(ts|tsx|js|mjs)$/.test(entry.name)) {
        files.push({ file: path.relative(frontend, full), text: fs.readFileSync(full, "utf8") });
      }
    }
  };
  walk(path.join(frontend, "src"));
  assert.deepEqual(hardcodedApiOrigins(files), []);
});
