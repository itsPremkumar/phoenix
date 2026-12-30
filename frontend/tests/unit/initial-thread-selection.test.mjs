// Execute the real initialization selection callbacks, not a duplicate policy.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const source = readFileSync(new URL("../../src/components/ChatView.tsx", import.meta.url), "utf8");
const draftScopeSource = readFileSync(
  new URL("../../src/components/chat/use-draft-scope.ts", import.meta.url),
  "utf8",
);
const ast = ts.createSourceFile(
  "ChatView.tsx",
  source,
  ts.ScriptTarget.Latest,
  true,
  ts.ScriptKind.TSX,
);
let initialization;
function find(node) {
  if (ts.isFunctionDeclaration(node) && node.name?.text === "init") initialization = node;
  ts.forEachChild(node, find);
}
find(ast);
assert.ok(initialization, "the actual workspace initializer must exist");
const selectors = [];
const publishers = [];
function collect(node) {
  if (ts.isCallExpression(node) && node.expression.getText(ast) === "setActiveThreadId")
    selectors.push(node.arguments[0].getText(ast));
  if (ts.isCallExpression(node) && node.expression.getText(ast) === "setThreads")
    publishers.push(node.arguments[0].getText(ast));
  ts.forEachChild(node, collect);
}
collect(initialization);
assert.equal(
  selectors.length,
  2,
  "both local and server hydration select a default only when no newer intent exists",
);

function selection(expression, epoch, current) {
  const code = ts.transpileModule(`const choose = ${expression};`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
  const choose = new Function(
    "runGenerationRef",
    "selectionGeneration",
    "sorted",
    "merged",
    `${code}; return choose;`,
  )({ current: epoch }, 0, [{ thread_id: "local-old" }], [{ thread_id: "server-old" }]);
  assert.equal(
    typeof choose,
    "function",
    "selection must recheck intent when React applies the update",
  );
  return choose(current);
}

test("late local and server hydration cannot reopen an old thread after New Chat", () => {
  for (const expression of selectors) {
    assert.equal(selection(expression, 1, null), null);
    assert.equal(selection(expression, 1, "chosen-thread"), "chosen-thread");
  }
});

test("initial hydration still selects a real default when there is no newer intent", () => {
  assert.equal(selection(selectors[0], 0, null), "local-old");
  assert.equal(selection(selectors[1], 0, null), "server-old");
  for (const expression of selectors)
    assert.equal(selection(expression, 0, "already-selected"), "already-selected");
});

test("initial selection captures navigation intent and an explicit draft immediately fences old history", () => {
  assert.match(
    initialization.getText(ast),
    /const selectionGeneration = runGenerationRef\.current/,
  );
  const newChat = draftScopeSource.slice(
    draftScopeSource.indexOf("const handleNewChat"),
    draftScopeSource.indexOf("/** Owner of a thread"),
  );
  assert.match(newChat, /stopVoiceForNavigation\(\)/);
  const fence = newChat.indexOf("historyLoadGenerationRef.current += 1");
  const clearDraft = draftScopeSource.slice(
    draftScopeSource.indexOf("export function clearDraftChatState"),
    draftScopeSource.indexOf("export function useDraftScope"),
  );
  assert.ok(fence >= 0 && fence < newChat.indexOf("clearDraftChatState("));
  assert.match(clearDraft, /setActiveThreadId\(null\)/);
  assert.doesNotMatch(
    newChat,
    /createThread\(|upsertLocalThread\(/,
    "choosing a draft must remain free of server admission",
  );
});

test("late hydration preserves newly admitted threads and their newer metadata", () => {
  assert.equal(publishers.length, 1, "both hydration stages must use the same guarded publisher");
  const code = ts.transpileModule(`const publish = ${publishers[0]};`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
  const snapshot = [
    { thread_id: "old", title: "old snapshot" },
    { thread_id: "edited", title: "before edit" },
  ];
  const current = [
    { thread_id: "new", title: "newly admitted" },
    { thread_id: "edited", title: "newer edit" },
  ];
  const ref = { current: 1 };
  const publish = new Function(
    "runGenerationRef",
    "selectionGeneration",
    "snapshot",
    `${code}; return publish;`,
  )(ref, 0, snapshot);
  const result = publish(current);
  assert.equal(result.find((thread) => thread.thread_id === "new").title, "newly admitted");
  assert.equal(result.find((thread) => thread.thread_id === "edited").title, "newer edit");
  assert.equal(result.find((thread) => thread.thread_id === "old").title, "old snapshot");
  ref.current = 0;
  assert.equal(
    publish(current),
    snapshot,
    "without newer intent the measured hydration snapshot still applies",
  );
});
