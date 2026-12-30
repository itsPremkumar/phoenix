import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { createRecordingApiClientStub } from "../support/http-answer-harness.mjs";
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
  const { calls, http } = createRecordingApiClientStub(overrides);
  const exports = {};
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
