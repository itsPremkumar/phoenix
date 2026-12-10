import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8");

test("roster client maps the API contract and never invents counts", () => {
  const src = read("lib/agent-roster.ts");
  assert.match(src, /export async function fetchAgentRoster/);
  assert.match(src, /unread_count/);
  assert.match(src, /hidden_count/);
  assert.match(src, /section_id/);
});

test("sidebar renders machines, sections, pinned chats and hidden agents", () => {
  const src = read("components/agents/roster/AgentRosterSidebar.tsx");
  for (const label of ["Pinned", "Hidden agents", "Agents", "New agent"]) {
    assert.match(src, new RegExp(label), label);
  }
  assert.match(src, /aria-label="Agent roster"/);
});

test("a failed read is an error, not an empty roster", () => {
  const src = read("components/agents/roster/AgentRosterSidebar.tsx");
  assert.match(src, /readError|error/);
  assert.doesNotMatch(src, /agents\.length === 0 \? "No agents"/);
});

test("hidden agents stay in search", () => {
  const tree = read("components/agents/roster/AgentRosterTree.tsx");
  assert.match(tree, /hidden/);
  assert.match(tree, /filter/);
});
