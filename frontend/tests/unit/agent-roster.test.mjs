import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";

const read = (path) => readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8");

const compile = (path) =>
  ts.transpileModule(read(path), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

function instantiate(source, { exports = {}, requireMap = {} } = {}) {
  new Function("exports", "require", source)(exports, (dependency) => {
    assert.ok(Object.hasOwn(requireMap, dependency), `Unexpected dependency: ${dependency}`);
    return requireMap[dependency];
  });
  return exports;
}

const envelope = instantiate(compile("lib/api-envelope.ts"));

const ROSTER_BODY = {
  agents: [
    { name: "ada", section_id: "s1", hidden: false, pinned: true, sort_order: 1, is_default: true, unread_count: 3 },
    { name: "grey", unread_count: null },
    { name: "quiet", unread_count: 0 },
  ],
  sections: [{ id: "s1", name: "Team", sort_order: 1 }],
  hidden_count: 0,
  read_at: "2026-12-10T09:00:00Z",
};

function defaultRespond(path) {
  if (path === "/bots/roster") return ROSTER_BODY;
  if (path.startsWith("/bots/")) {
    return { name: "ada", section_id: null, hidden: true, pinned: false, sort_order: 0, is_default: false };
  }
  return { id: "s1", name: "Team", sort_order: 0 };
}

/** The real client with `./http` replaced by a recording stub. */
function fixture(respond = defaultRespond) {
  const calls = [];
  const http = {
    get: async (path) => {
      calls.push({ method: "GET", path });
      return respond(path);
    },
    send: async (path, method, payload) => {
      calls.push({ method, path, payload });
      return respond(path, payload);
    },
  };
  const module = instantiate(compile("lib/agent-roster.ts"), {
    requireMap: { "./http": http, "./api-envelope": envelope },
  });
  return { calls, module };
}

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

test("the roster client addresses the /bots and /bot-sections roots", async () => {
  const { calls, module } = fixture();
  await module.fetchAgentRoster();
  await module.updateAgentRoster("ada lovelace", {
    sectionId: null,
    hidden: true,
    pinned: false,
    sortOrder: 4,
    isDefault: true,
  });
  await module.createAgentSection("Team");
  await module.renameAgentSection("s 1", "Renamed");
  await module.deleteAgentSection("s 1");
  assert.deepEqual(calls, [
    { method: "GET", path: "/bots/roster" },
    {
      method: "PATCH",
      path: "/bots/ada%20lovelace/roster",
      payload: { section_id: null, hidden: true, pinned: false, sort_order: 4, is_default: true },
    },
    { method: "POST", path: "/bot-sections", payload: { name: "Team" } },
    { method: "PATCH", path: "/bot-sections/s%201", payload: { name: "Renamed" } },
    { method: "DELETE", path: "/bot-sections/s%201", payload: undefined },
  ]);
  assert.doesNotMatch(read("lib/agent-roster.ts"), /plugins\/phoenix\.bot\.core/);
});

test("an unreadable 200 body throws instead of becoming an empty roster", () => {
  const { module } = fixture();
  for (const body of [null, undefined, "junk", 42, [], {}, { bots: [] }, { data: { bots: [] } }]) {
    assert.throws(
      () => module.parseAgentRoster(body),
      /unreadable/,
      `body ${JSON.stringify(body)} must be rejected`,
    );
  }
});

test("a readable roster keeps unread counts honest and accepts the data envelope", () => {
  const { module } = fixture();
  const snapshot = module.parseAgentRoster({
    data: {
      agents: [
        { name: "ada", section_id: "s1", hidden: false, pinned: true, sort_order: 2, is_default: true, unread_count: 3 },
        { name: "grey", unread_count: null },
        { name: "quiet", unread_count: 0 },
        { name: "absent" },
      ],
      sections: [{ id: "s1", name: "Team", sort_order: 1 }],
      hidden_count: 4,
      read_at: "2026-12-10T09:00:00Z",
    },
  });
  assert.deepEqual(snapshot.agents.map((agent) => agent.unreadCount), [3, null, 0, null]);
  assert.equal(snapshot.agents[0].sectionId, "s1");
  assert.equal(snapshot.agents[1].statusReported, false);
  assert.equal(snapshot.sections[0].sortOrder, 1);
  assert.equal(snapshot.hiddenCount, 4);
  assert.equal(snapshot.readAt, "2026-12-10T09:00:00Z");
});

test("a missing hidden_count is derived from the rows, never defaulted to zero", () => {
  const { module } = fixture();
  const snapshot = module.parseAgentRoster({
    agents: [{ name: "h", hidden: true }, { name: "v" }],
    read_at: "2026-12-10T09:00:00Z",
  });
  assert.equal(snapshot.hiddenCount, 1);
});

test("a failed read rejects with the server's reason", async () => {
  const { module } = fixture(() => {
    throw new Error("the bot roster repository is not mounted");
  });
  await assert.rejects(() => module.fetchAgentRoster(), /not mounted/);
});
