// Actual file-operation cards and their transcript/workspace projections.
// No UI stubs: transpile the local module graph and render the real components.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";
import ts from "typescript";

const require = createRequire(import.meta.url);
const packageUrl = (name) => name === "lucide-react"
  ? new URL("../../node_modules/lucide-react/dist/esm/lucide-react.js", import.meta.url).href
  : pathToFileURL(require.resolve(name)).href;
const root = new URL("../../src/", import.meta.url);
const modules = new Map();
function moduleUrl(file) {
  if (!/\.(ts|tsx)$/.test(file.pathname)) {
    file = [".ts", ".tsx"].map((extension) => new URL(`${file.href}${extension}`))
      .find((candidate) => existsSync(fileURLToPath(candidate)));
    assert.ok(file, "Every local value import must resolve to real source");
  }
  if (modules.has(file.href)) return modules.get(file.href);
  let code = ts.transpileModule(readFileSync(file, "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.ReactJSX },
  }).outputText;
  const compiled = ts.createSourceFile("test-module.js", code, ts.ScriptTarget.ES2022, true, ts.ScriptKind.JS);
  const imports = compiled.statements.filter((statement) => ts.isImportDeclaration(statement)
    || ts.isExportDeclaration(statement) && statement.moduleSpecifier);
  const rewrites = imports.map((statement) => {
    const name = statement.moduleSpecifier.text;
    const target = name.startsWith("@/") ? moduleUrl(new URL(name.slice(2), root))
      : name.startsWith(".") ? moduleUrl(new URL(name, file)) : packageUrl(name);
    return { start: statement.moduleSpecifier.getStart(compiled), end: statement.moduleSpecifier.getEnd(), target };
  });
  for (const { start, end, target } of rewrites.reverse()) {
    code = `${code.slice(0, start)}${JSON.stringify(target)}${code.slice(end)}`;
  }
  const url = `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
  modules.set(file.href, url);
  return url;
}

const { createElement } = await import(packageUrl("react"));
const { renderToStaticMarkup } = await import(packageUrl("react-dom/server"));
const { FileWriteBlock } = await import(moduleUrl(new URL("../../src/components/agent-ui/FileWriteBlock.tsx", import.meta.url)));
const { AgentToolBlocks } = await import(moduleUrl(new URL("../../src/components/agent-ui/AgentToolBlocks.tsx", import.meta.url)));
const { WorkspaceSheet } = await import(moduleUrl(new URL("../../src/components/WorkspaceSheet.tsx", import.meta.url)));
const { TurnSummaryStrip } = await import(moduleUrl(new URL("../../src/components/agent-ui/TurnSummaryStrip.tsx", import.meta.url)));
const { collectWorkspaceContent } = await import(moduleUrl(new URL("../../src/lib/workspace-sheet.ts", import.meta.url)));
const { summarizeTurnWork } = await import(moduleUrl(new URL("../../src/lib/agent-ui.ts", import.meta.url)));
const { indexToolResultStatuses, fetchThreadHistoryResult } = await import(moduleUrl(new URL("../../src/lib/api.ts", import.meta.url)));
const { toMessageRow } = await import(moduleUrl(new URL("../../src/lib/phoenix/transform.ts", import.meta.url)));

const diff = "@@ -1,1 +1,2 @@\n-old\n+new\n+more";
const call = (status, output = diff) => ({ id: "file-call", name: "fs_write", args: { path: "proof.txt" }, status, output });
const transcript = (toolCalls) => [{ id: "answer", role: "assistant", content: "", toolCalls, createdAt: null }];
const render = (component, props) => renderToStaticMarkup(createElement(component, props));
const noAppliedClaim = (markup) => {
  assert.doesNotMatch(markup, /Wrote file|Edited file|files? changed/);
  assert.doesNotMatch(markup, /text-emerald-|border-emerald-|data-diff-view/);
};

for (const variant of ["file-write", "file-edit"]) {
  for (const [status, expected] of [["failed", "failed"], ["error", "error"], ["partial", "partial"], ["unknown", "unknown"], [undefined, "not-reported"], ["denied", "not-reported"], ["future-verdict", "not-reported"]]) {
    test(`${variant} with ${String(status)} never claims an applied operation`, () => {
      const markup = render(FileWriteBlock, { toolCall: call(status), variant, defaultOpen: true });
      noAppliedClaim(markup);
      assert.match(markup, new RegExp(`data-tool-status="${expected}"`));
      assert.match(markup, /proof\.txt/);
      assert.match(markup, /@@ -1,1 \+1,2 @@/, "unverified/rejected output remains readable as raw text");
      assert.doesNotMatch(markup, /Writing file…|Editing file…/);
    });
  }

  test(`${variant} reports a completed result and its applied diff`, () => {
    const markup = render(FileWriteBlock, { toolCall: call("completed"), variant, defaultOpen: true });
    assert.match(markup, variant === "file-write" ? /Wrote file/ : /Edited file/);
    assert.match(markup, /data-tool-status="success"/);
    assert.match(markup, /data-diff-view/);
    assert.match(markup, />\+2</);
    assert.match(markup, />−1</);
  });
}

test("a denied write surfaces its actual refusal instead of a write receipt", () => {
  const markup = render(FileWriteBlock, { toolCall: call("error", "tool denied: tool is not registered"), variant: "file-write", defaultOpen: true });
  noAppliedClaim(markup);
  assert.match(markup, /Error output/);
  assert.match(markup, /tool denied: tool is not registered/);
});

test("only a live unreported call is rendered as running", () => {
  const props = { toolCall: call(undefined, ""), variant: "file-write", defaultOpen: true };
  const archived = render(FileWriteBlock, props);
  const live = render(FileWriteBlock, { ...props, inFlight: true });
  noAppliedClaim(archived);
  noAppliedClaim(live);
  assert.match(archived, /no result reported/);
  assert.doesNotMatch(archived, /Writing file…|data-tool-status="running"/);
  assert.match(live, /data-tool-status="running"/);
  assert.match(live, /Writing file…/);
});

test("the actual transcript and workspace pass live state to file cards", () => {
  const toolCalls = [call(undefined, "")];
  const content = collectWorkspaceContent(transcript(toolCalls));
  for (const live of [false, true]) {
    for (const markup of [render(AgentToolBlocks, { toolCalls, live }), render(WorkspaceSheet, { content, live, onClose() {} })]) {
      noAppliedClaim(markup);
      assert.match(markup, new RegExp(`data-tool-status="${live ? "running" : "not-reported"}"`));
    }
  }
});

test("unconfirmed file output is never counted as applied changes by either projection", () => {
  const toolCalls = [undefined, "running", "failed", "error", "partial", "unknown", "denied", "future-verdict"].map((status) => call(status));
  const work = summarizeTurnWork(toolCalls);
  assert.equal(work.files, toolCalls.length, "operation counts remain visible, without a completion claim");
  assert.equal(work.changedFiles, 0);
  assert.equal(work.added, null);
  assert.equal(work.removed, null);
  const content = collectWorkspaceContent(transcript(toolCalls));
  assert.equal(content.files.length, toolCalls.length);
  for (const file of content.files) {
    assert.equal(file.hasDiff, false);
    assert.equal(file.added, 0);
    assert.equal(file.removed, 0);
    assert.equal(file.call.output, diff, "the source output is preserved");
  }
  const markup = render(TurnSummaryStrip, { toolCalls });
  noAppliedClaim(markup);
  assert.match(markup, /file operations/);
});

test("mixed outcomes total only the completed diff", () => {
  const toolCalls = [call("completed"), call("failed"), call("unknown")];
  assert.deepEqual(summarizeTurnWork(toolCalls), {
    commands: 0, files: 3, searches: 0, reads: 0, browser: 0, agents: 0, other: 0,
    changedFiles: 1, added: 2, removed: 1,
  });
  const content = collectWorkspaceContent(transcript(toolCalls));
  assert.deepEqual(content.files.map(({ hasDiff }) => hasDiff), [true, false, false]);
});

test("restored results honor stamped failure and never default unknown verdicts to completion", () => {
  const statuses = indexToolResultStatuses([
    { content: { type: "tool", tool_call_id: "missing", content: "written" } },
    { content: { type: "tool", tool_call_id: "future", status: "future-verdict", content: "written" } },
    { content: { type: "tool", tool_call_id: "denied", status: "success", additional_kwargs: { alpha_tool_meta: { status: "error" } } } },
    { content: { type: "tool", tool_call_id: "partial", status: "success", additional_kwargs: { alpha_tool_receipt: { status: "partial_success" } } } },
    { content: { type: "tool", tool_call_id: "done", status: "success" } },
  ]);
  assert.deepEqual([...statuses], [["missing", "unknown"], ["future", "unknown"], ["denied", "error"], ["partial", "partial"], ["done", "completed"]]);
  for (const id of ["missing", "future", "denied", "partial"]) {
    noAppliedClaim(render(FileWriteBlock, { toolCall: call(statuses.get(id)), variant: "file-write" }));
  }
});

test("native history bridges preserve unknown verdicts and join result output without assistant bubbles", async () => {
  const native = [
    { id: "assistant", role: "assistant", run_id: "run-1", parts: [],
      tool_calls: [{ id: "call-1", name: "fs_write", arguments: { path: "proof.txt" } }] },
    { id: "result", role: "tool", run_id: "run-1", tool_call_id: "call-1", name: "fs_write",
      parts: [{ type: "text", text: "tool refused the write" }] },
  ];
  const previous = globalThis.__phoenixFetch__;
  try {
    for (const [wireStatus, status] of [[undefined, "unknown"], ["future-verdict", "unknown"], ["denied", "error"], ["completed", "completed"]]) {
      const rows = native.map((row, index) => toMessageRow(index === 1 ? { ...row, status: wireStatus } : row, index + 1));
      globalThis.__phoenixFetch__ = async (path) => {
        assert.match(path, /^\/threads\/thread-1\/messages\/page\?/);
        return Response.json({ data: rows, has_more: false });
      };
      const history = await fetchThreadHistoryResult("thread-1");
      assert.equal(history.ok, true);
      assert.equal(history.value.length, 1, "a tool result is not an assistant answer");
      const tool = history.value[0].toolCalls[0];
      assert.equal(tool.id, "call-1");
      assert.equal(tool.status, status);
      assert.equal(tool.output, "tool refused the write");
      if (status !== "completed") noAppliedClaim(render(FileWriteBlock, { toolCall: tool, variant: "file-write" }));
    }
  } finally {
    if (previous === undefined) delete globalThis.__phoenixFetch__;
    else globalThis.__phoenixFetch__ = previous;
  }
});

async function nativeHistory(native) {
  const previous = globalThis.__phoenixFetch__;
  try {
    globalThis.__phoenixFetch__ = async () => Response.json({ data: native.map((row, index) => toMessageRow(row, index + 1)), has_more: false });
    const history = await fetchThreadHistoryResult("thread-1");
    assert.equal(history.ok, true);
    return history.value;
  } finally {
    if (previous === undefined) delete globalThis.__phoenixFetch__;
    else globalThis.__phoenixFetch__ = previous;
  }
}

const nativeCall = (id, run, name = "fs_write") => ({ id, role: "assistant", run_id: run, parts: [],
  tool_calls: [{ id: "shared-call", name, arguments: { path: `${id}.txt` } }] });
const nativeResult = (run, status, text, name = "fs_write") => ({ role: "tool", run_id: run, name,
  tool_call_id: "shared-call", status, parts: [{ type: "text", text }] });

test("a later run reusing a provider call ID cannot turn an earlier denial into success", async () => {
  const history = await nativeHistory([
    nativeCall("denied-assistant", "run-denied"), nativeResult("run-denied", "denied", "operator refused the first write"),
    nativeCall("approved-assistant", "run-approved"), nativeResult("run-approved", "completed", "the second run wrote its file"),
  ]);
  assert.equal(history.length, 2);
  assert.deepEqual(history.map((message) => [message.runId, message.toolCalls[0].status, message.toolCalls[0].output]), [
    ["run-denied", "error", "operator refused the first write"], ["run-approved", "completed", "the second run wrote its file"],
  ]);
  noAppliedClaim(render(FileWriteBlock, { toolCall: history[0].toolCalls[0], variant: "file-write" }));
});

test("an unscoped status lookup reports ambiguous cross-run call IDs as unknown", () => {
  const rows = [nativeResult("run-denied", "denied", "refused"), nativeResult("run-approved", "completed", "written")]
    .map((row, index) => toMessageRow(row, index + 1));
  assert.equal(indexToolResultStatuses(rows).get("shared-call"), "unknown");
});

test("a result from a different tool cannot be borrowed by a file call", async () => {
  const history = await nativeHistory([
    nativeCall("assistant", "run-1"), nativeResult("run-1", "completed", "read output", "fs_read"),
  ]);
  assert.equal(history.length, 1);
  assert.equal(history[0].toolCalls[0].status, undefined);
  assert.equal(history[0].toolCalls[0].output, undefined);
  noAppliedClaim(render(FileWriteBlock, { toolCall: history[0].toolCalls[0], variant: "file-write" }));
});

test("ambiguous legacy call owners are not assigned a guessed result", async () => {
  const history = await nativeHistory([
    nativeCall("first-assistant", undefined), nativeCall("second-assistant", undefined), nativeResult(undefined, "completed", "not attributable"),
  ]);
  assert.equal(history.length, 2);
  for (const message of history) {
    assert.equal(message.toolCalls[0].status, undefined);
    assert.equal(message.toolCalls[0].output, undefined);
    noAppliedClaim(render(FileWriteBlock, { toolCall: message.toolCalls[0], variant: "file-write" }));
  }
});

test("replayed rows for one canonical owner keep their matching receipt", async () => {
  const assistant = nativeCall("canonical-assistant", "run-1");
  const history = await nativeHistory([assistant, { ...assistant }, nativeResult("run-1", "completed", "measured result")]);
  assert.equal(history.length, 1);
  assert.equal(history[0].toolCalls[0].status, "completed");
  assert.equal(history[0].toolCalls[0].output, "measured result");
});
