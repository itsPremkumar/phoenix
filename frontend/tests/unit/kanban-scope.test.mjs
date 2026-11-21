import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const source = readFileSync(new URL("../../src/lib/kanban-scope.ts", import.meta.url), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
});
const { companyForProject, projectsForCompany, projectFitsCompany } = await import(
  `data:text/javascript;base64,${Buffer.from(outputText).toString("base64")}`
);

const projects = [
  { id: "p1", name: "Acme Website", companyId: "c1" },
  { id: "p2", name: "Acme Mobile", companyId: "c1" },
  { id: "p3", name: "Personal Notes", companyId: null },
];

test("selecting a project under a company auto-fills that company", () => {
  assert.equal(companyForProject("p1", projects), "c1");
  assert.equal(companyForProject("p2", projects), "c1");
});

test("selecting a standalone project implies no company", () => {
  assert.equal(companyForProject("p3", projects), null);
});

test("an unknown or absent project implies no company", () => {
  assert.equal(companyForProject("deleted", projects), null);
  assert.equal(companyForProject(null, projects), null);
  assert.equal(companyForProject("", projects), null);
});

test("company selection narrows the project list", () => {
  assert.deepEqual(
    projectsForCompany("c1", projects).map((p) => p.id),
    ["p1", "p2"],
  );
  assert.deepEqual(
    projectsForCompany(null, projects).map((p) => p.id),
    ["p3"],
  );
  assert.deepEqual(projectsForCompany("c2", projects), []);
});

test("changing company keeps only a fitting project", () => {
  assert.equal(projectFitsCompany("c1", "c1"), true);
  assert.equal(projectFitsCompany("c1", "c2"), false);
  assert.equal(projectFitsCompany("c1", null), false);
  assert.equal(projectFitsCompany(null, null), true, "standalone project survives a clear");
  assert.equal(
    projectFitsCompany(null, "c1"),
    false,
    "no project selected — nothing to keep, harmless in the dialog",
  );
});
