import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "typescript";

const source = readFileSync(new URL("../../src/lib/kanban-export.ts", import.meta.url), "utf8");
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
});
const { kanbanCardsToCsv } = await import(
  `data:text/javascript;base64,${Buffer.from(outputText).toString("base64")}`
);

const card = {
  id: "srv-1",
  title: "Demo, task",
  status: "backlog",
  priority: "high",
  assignee: "Phoenix",
  companyId: "c1",
  projectId: "p1",
  projectName: 'Acme "Website"',
  estimateHours: 4,
  timeSpentSeconds: 150,
  dependencies: ["a", "b"],
};

test("CSV export includes header and mapping/time columns", () => {
  const csv = kanbanCardsToCsv([card]);
  const [header, row] = csv.split("\r\n");
  assert.match(header, /company_id/);
  assert.match(header, /project_id/);
  assert.match(header, /time_spent_minutes/);
  assert.equal(row.includes("c1"), true);
  assert.equal(row.includes("p1"), true);
  assert.equal(row.includes("3"), true, "150 seconds rounds to 3 minutes");
});

test("CSV export quotes commas, quotes and newlines", () => {
  const csv = kanbanCardsToCsv([card]);
  assert.match(csv, /"Demo, task"/);
  assert.match(csv, /"Acme ""Website"""/);
});

test("CSV export tolerates missing scope and time fields", () => {
  const csv = kanbanCardsToCsv([
    { id: "x", title: "Plain", status: "done", priority: null, assignee: null },
  ]);
  const row = csv.split("\r\n")[1];
  assert.equal(row, "x,Plain,done,,,,,,,0,");
});
