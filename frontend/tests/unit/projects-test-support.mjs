import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const compileOptions = {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
};
const source = readFileSync(new URL("../../src/lib/projects.ts", import.meta.url), "utf8");
const compiled = ts.transpileModule(source, compileOptions).outputText;

// projects.ts initialises from the generated seed config; load the real module
// (it has no runtime imports) rather than a hand-written stub.
const generatedSource = readFileSync(
  new URL("../../src/lib/generated/project-templates.ts", import.meta.url),
  "utf8",
);
const generatedCompiled = ts.transpileModule(generatedSource, compileOptions).outputText;
export const generatedExports = {};
new Function("exports", "require", generatedCompiled)(generatedExports, (dependency) => {
  assert.fail(`the generated template module must have no runtime imports, got ${dependency}`);
});

export function loadProjects(overrides = {}) {
  const calls = [];
  const exports = {};
  const http = {
    async get(path) {
      calls.push({ path, method: "GET" });
      if (overrides.get) return overrides.get(path, calls.length);
      return {};
    },
    async req(path, init) {
      calls.push({ path, method: init?.method ?? "GET", signal: init?.signal });
      if (overrides.req) return overrides.req(path, init, calls.length);
      return {};
    },
    async send(path, method, payload) {
      calls.push({ path, method, payload });
      if (overrides.send) return overrides.send(path, method, payload, calls.length);
      return {};
    },
    asList(body, keys) {
      if (Array.isArray(body)) return body;
      for (const key of keys) if (Array.isArray(body?.[key])) return body[key];
      return [];
    },
    pick(body, keys, fallback) {
      for (const key of keys)
        if (body?.[key] !== undefined && body?.[key] !== null) return body[key];
      return fallback;
    },
  };
  const hub = {
    async projectRooms(projectId) {
      calls.push({ path: `hub:projectRooms:${projectId}`, method: "HUB" });
      if (overrides.projectRooms) return overrides.projectRooms(projectId);
      return { rooms: [], count: 0 };
    },
  };
  const comm = {
    async roomMessageCount(name) {
      calls.push({ path: `comm:roomMessageCount:${name}`, method: "COMM" });
      if (overrides.roomMessageCount) return overrides.roomMessageCount(name);
      return 0;
    },
  };
  new Function("exports", "require", compiled)(exports, (dependency) => {
    if (dependency === "./generated/project-templates") return generatedExports;
    if (dependency === "./project-hub") return hub;
    if (dependency === "./comm") return comm;
    if (dependency === "./api-envelope" || dependency === "./project-thread-pagination") {
      return stubModuleExports(dependency);
    }
    assert.equal(dependency, "./http");
    return http;
  });
  return { projects: exports, calls };
}

export const flat = (text) => text.replace(/\s+/g, " ").trim();
