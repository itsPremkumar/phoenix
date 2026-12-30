import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const shell = readFileSync(
  new URL("../../src/components/agents/shell/AgentsWorkspace.tsx", import.meta.url),
  "utf8",
);
const chat = readFileSync(new URL("../../src/components/ChatView.tsx", import.meta.url), "utf8");

test("the workspace keeps the classic gallery reachable", () => {
  assert.match(shell, /BotGallery/);
  assert.match(shell, /Classic/);
});
test("the workspace hosts the roster and a stage", () => {
  assert.match(shell, /AgentRosterSidebar/);
  assert.match(shell, /children|stage/);
});
test("ChatView renders the new workspace behind the preference", () => {
  assert.match(chat, /AgentsWorkspace/);
  assert.match(chat, /agents\.workspace_v2/);
});
test("the rail names its destinations and is keyboard reachable", () => {
  const rail = readFileSync(
    new URL("../../src/components/agents/shell/AgentsWorkspaceRail.tsx", import.meta.url),
    "utf8",
  );
  for (const label of ["Inbox", "Agents", "Group chats", "Routines", "Fleet"]) {
    assert.match(rail, new RegExp(label), label);
  }
  assert.match(rail, /aria-label=/);
});
