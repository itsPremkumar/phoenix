// chat-restore.test.mjs - the model restore and in-flight run decisions.
//
// Both are pure functions living in ChatView.tsx. They are extracted from the
// real source with the TypeScript AST (the same technique
// chat-request-error.test.mjs uses for sendMessage) so the test drives the
// shipped code, not a copy of it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { moduleUrl } from "../support/test-modules.mjs";

const { initialSelectedModel } = await import(moduleUrl("model-menu"));

const source = readFileSync(
  new URL("../../src/components/ChatView.tsx", import.meta.url),
  "utf8",
);
const ast = ts.createSourceFile(
  "ChatView.tsx",
  source,
  ts.ScriptTarget.Latest,
  true,
  ts.ScriptKind.TSX,
);

const WANTED = new Set([
  "restoredModelChoice",
  "inFlightRun",
  "IN_FLIGHT_RUN_STATES",
]);
const declarations = new Map();
for (const statement of ast.statements) {
  if (ts.isFunctionDeclaration(statement) && statement.name) {
    const name = statement.name.getText(ast);
    if (WANTED.has(name)) declarations.set(name, statement.getText(ast));
    continue;
  }
  if (!ts.isVariableStatement(statement)) continue;
  for (const declaration of statement.declarationList.declarations) {
    const name = declaration.name.getText(ast);
    if (!WANTED.has(name) || !declaration.initializer) continue;
    declarations.set(
      name,
      `const ${name} = ${declaration.initializer.getText(ast)};`,
    );
  }
}
assert.deepEqual(
  [...declarations.keys()].sort(),
  [...WANTED].sort(),
  "every decision helper must still exist in ChatView.tsx",
);

const compiled = ts.transpileModule(
  `${[...declarations.values()].join("\n")}
   return { restoredModelChoice, inFlightRun };`,
  {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
    },
  },
).outputText;
const { restoredModelChoice, inFlightRun } = new Function(
  "initialSelectedModel",
  compiled,
)(initialSelectedModel);

test("a saved model that is not in this catalog read is kept, not silently replaced by the default", () => {
  const restored = restoredModelChoice("vireonix/auto", [
    { id: "openrouter/nvidia/nemotron-3.5-lightning:free" },
  ]);
  assert.equal(restored.model, "vireonix/auto");
  assert.equal(restored.missingFromCatalog, true);
});

test("a saved model the catalog lists is restored without a warning", () => {
  const restored = restoredModelChoice("vireonix/auto", [
    { id: "vireonix/auto" },
    { id: "other/model" },
  ]);
  assert.equal(restored.model, "vireonix/auto");
  assert.equal(restored.missingFromCatalog, false);
});

test("an unloaded catalog keeps the saved model instead of claiming it is the default", () => {
  const restored = restoredModelChoice("vireonix/auto", []);
  assert.equal(restored.model, "vireonix/auto");
  assert.equal(restored.missingFromCatalog, false);
});

test("no saved model means auto-routing, exactly as before", () => {
  const restored = restoredModelChoice(null, [{ id: "vireonix/auto" }]);
  assert.equal(restored.model, "default");
  assert.equal(restored.missingFromCatalog, false);
});

test("only a run that can still move on its own counts as in flight", () => {
  assert.equal(inFlightRun([]), null);
  assert.equal(
    inFlightRun([{ run_id: "done", status: "completed" }]),
    null,
    "a completed run is not watched",
  );
  assert.equal(
    inFlightRun([{ run_id: "paused", status: "awaiting_approval" }]),
    null,
    "a run waiting for a person is not polled forever",
  );
  assert.equal(
    inFlightRun([
      { run_id: "done", status: "completed" },
      { run_id: "live", status: "running" },
    ])?.run_id,
    "live",
  );
  assert.equal(
    inFlightRun([{ run_id: "case", status: "Running" }])?.run_id,
    "case",
    "the server's state spelling is matched case-insensitively",
  );
});

test("ChatView restores the saved model through the keep-or-report decision", () => {
  assert.match(
    source,
    /const restored = restoredModelChoice\(savedModel, mList\);/,
  );
  assert.match(source, /if \(restored\.missingFromCatalog && savedModel\)/);
  assert.match(source, /it stays selected until you choose another/);
});

test("a thread the server no longer knows is cleared, not left selected to poll forever", () => {
  // The verdict is the shared unusable-thread predicate (400 and 404), not a
  // literal 404 check: a malformed id is just as dead as a deleted thread, and
  // this test pins that the dead id is recovered instead of polled forever.
  assert.match(source, /!history\.ok && isUnusableThreadStatus\(history\.status\)/);
  assert.match(source, /setActiveThreadId\(null\)/);
  assert.match(source, /removeLocalThread\(threadId\)/);
  // The URL is persisted state too: dropping the id only in memory would
  // restore the dead thread on the next reload.
  assert.match(source, /params\.delete\("thread"\)/);
});
