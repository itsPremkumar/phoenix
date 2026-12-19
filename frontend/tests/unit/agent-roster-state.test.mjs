import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

/**
 * The agent roster sidebar's read states.
 *
 * A failed refresh over a roster we already hold must keep the last good list
 * AND name the failure. Before this helper the sidebar replaced the roster with
 * an error box on any failure, so one blipped refresh erased a perfectly good
 * list - the exact opposite of the "keeps the last snapshot visible" contract
 * the workspace shell documents.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

function instantiate(relative) {
  const source = ts.transpileModule(read(relative), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const exports = {};
  new Function("exports", "require", source)(exports, (dependency) => {
    if (dependency === "./api-envelope") return stubModuleExports("./api-envelope");
    throw new Error(`Unexpected dependency: ${dependency}`);
  });
  return exports;
}

const { rosterReadState } = instantiate(
  "../../src/components/agents/shared/roster-state.ts",
);

const count = (snapshot) => snapshot.agents.length;
const held = { agents: [{ name: "ada" }, { name: "grey" }] };

test("a first read in flight is loading, not an empty roster", () => {
  assert.deepEqual(rosterReadState(null, count, null), { kind: "unknown", reason: null });
});

test("a failed first read is an error with its reason", () => {
  assert.deepEqual(rosterReadState(null, count, "HTTP 503"), {
    kind: "unknown",
    reason: "HTTP 503",
  });
});

test("a failed refresh keeps the held roster and names the failure", () => {
  const state = rosterReadState(held, count, "the bot roster repository is not mounted");
  assert.equal(state.kind, "ready");
  assert.equal(state.agentCount, 2);
  assert.deepEqual(state.snapshot, held, "the snapshot the decision was made from is rendered");
  assert.equal(state.staleError, "the bot roster repository is not mounted");
});

test("a successful read over a snapshot clears the stale error", () => {
  assert.deepEqual(rosterReadState(held, count, null), {
    kind: "ready",
    snapshot: held,
    agentCount: 2,
    staleError: null,
  });
});

test("an answered empty roster is a distinct state from an unknown one", () => {
  const empty = rosterReadState({ agents: [] }, count, null);
  assert.equal(empty.kind, "ready");
  assert.equal(empty.agentCount, 0);
  assert.equal(rosterReadState(null, count, null).kind, "unknown");
});

test("the sidebar renders the stale error above the kept list", () => {
  const sidebar = read("../../src/components/agents/roster/AgentRosterSidebar.tsx");
  assert.match(sidebar, /rosterReadState\(/);
  assert.match(sidebar, /staleError !== null \? <StaleReadError/);
  assert.match(sidebar, /last successful read/);
});
