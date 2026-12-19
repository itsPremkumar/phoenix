// D-20: a bot's space listed EVERY project in the workspace instead of the
// ones the bot belongs to. The rail's "bot" scope admitted a project when the
// bot had a loaded conversation there, and fell back to the whole list when it
// had none - chat history was standing in for membership.
//
// Membership is now one aggregated server read (`GET /bots/{name}/projects`,
// the crew-membership index), never a per-project fan-out and never inferred
// from conversations. These tests drive the pure scoping helper and pin the
// rail to the aggregated read.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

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
const generatedExports = {};
new Function("exports", "require", generatedCompiled)(generatedExports, (dependency) => {
  assert.fail(`the generated template module must have no runtime imports, got ${dependency}`);
});

function loadProjects(overrides = {}) {
  const calls = [];
  const exports = {};
  const http = {
    async get(path) {
      calls.push({ path, method: "GET" });
      if (overrides.get) return overrides.get(path, calls.length);
      return {};
    },
    async send(path, method, payload) {
      calls.push({ path, method, payload });
      if (overrides.send) return overrides.send(path, method, payload, calls.length);
      return {};
    },
    asList(body, keys) {
      if (Array.isArray(body)) return body;
      for (const key of keys) if (Array.isArray(body?.[key])) return body[key];
      return [];
    },
    pick(body, keys, fallback) {
      for (const key of keys) if (body?.[key] !== undefined && body?.[key] !== null) return body[key];
      return fallback;
    },
  };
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
    assert.equal(dependency, "./http");
    return http;
  });
  return { projects: exports, calls };
}

const flat = (text) => text.replace(/\s+/g, " ").trim();

// ------------------------------------------------------- membership scoping

test("a bot with one project shows exactly that project", () => {
  const { projects } = loadProjects();
  const all = [{ id: "p1" }, { id: "p2" }, { id: "p3" }];
  const scoped = projects.scopeProjectsToBot(all, "builder-bot", new Set(["p2"]));
  assert.deepEqual(scoped.map((project) => project.id), ["p2"]);
});

test("a bot with no project shows none - not every project", () => {
  const { projects } = loadProjects();
  const all = [{ id: "p1" }, { id: "p2" }];
  assert.deepEqual(projects.scopeProjectsToBot(all, "builder-bot", new Set()), []);
});

test("no bot selected keeps the whole workspace", () => {
  const { projects } = loadProjects();
  const all = [{ id: "p1" }, { id: "p2" }];
  assert.deepEqual(
    projects.scopeProjectsToBot(all, null, null).map((project) => project.id),
    ["p1", "p2"],
  );
  // A membership set left over from a previous selection must not narrow the
  // unscoped list either.
  assert.deepEqual(
    projects.scopeProjectsToBot(all, null, new Set(["p1"])).map((project) => project.id),
    ["p1", "p2"],
  );
});

test("an unread membership is UNKNOWN, never 'member of everything'", () => {
  const { projects } = loadProjects();
  // The read has not answered (or failed): showing all projects would claim
  // the bot belongs to each of them.
  assert.deepEqual(projects.scopeProjectsToBot([{ id: "p1" }, { id: "p2" }], "builder-bot", null), []);
});

test("the scoped list is a copy, so a caller cannot mutate the source", () => {
  const { projects } = loadProjects();
  const all = [{ id: "p1" }];
  const scoped = projects.scopeProjectsToBot(all, null, null);
  scoped.push({ id: "p2" });
  assert.equal(all.length, 1);
});

// ------------------------------------------------------ the aggregated read

test("membership is ONE aggregated read, keyed by the bot's own handle", async () => {
  const { projects, calls } = loadProjects({
    get: async (path) => {
      assert.equal(path, "/bots/builder%20bot/projects");
      return {
        bot: "builder bot",
        projects: [
          { id: "p1", name: "Launch", status: "active", role: "lead", member_status: "active" },
          { id: "p2", name: "Ops", status: "paused", role: "worker", member_status: "idle" },
        ],
      };
    },
  });

  const rows = await projects.listBotProjects("  builder bot  ");
  assert.deepEqual(rows.map((row) => row.id), ["p1", "p2"]);
  assert.deepEqual(rows.map((row) => row.name), ["Launch", "Ops"]);
  assert.deepEqual(rows.map((row) => row.role), ["lead", "worker"]);
  assert.equal(calls.length, 1, "one request for the whole workspace, not one per project");
  assert.equal(calls[0].method, "GET");
});

test("an empty membership list is a real answer, not a failure", async () => {
  const { projects } = loadProjects({
    get: async () => ({ bot: "solo", projects: [] }),
  });
  assert.deepEqual(await projects.listBotProjects("solo"), []);
});

test("a membership envelope without a project list rejects instead of reading as empty", async () => {
  const { projects } = loadProjects({ get: async () => ({ bot: "solo" }) });
  await assert.rejects(() => projects.listBotProjects("solo"), /unreadable project membership list/);
});

test("a membership row without a project id rejects instead of being dropped silently", async () => {
  const { projects } = loadProjects({
    get: async () => ({ projects: [{ name: "Launch" }] }),
  });
  await assert.rejects(() => projects.listBotProjects("solo"), /without a project id/);
});

test("an unnamed bot is rejected before any request is made", async () => {
  const { projects, calls } = loadProjects();
  await assert.rejects(() => projects.listBotProjects("   "), /bot name is required/);
  assert.equal(calls.length, 0);
});

// ------------------------------------------------------------- rail wiring

const railSource = readFileSync(
  new URL("../../src/components/chat-shell/BotWorkspaceRail.tsx", import.meta.url),
  "utf8",
);
const rail = flat(railSource);

test("the rail scopes projects by membership, not by loaded conversations", () => {
  assert.match(rail, /import \{ type Project, listBotProjects, scopeProjectsToBot \} from "@\/lib\/projects"/);
  assert.match(rail, /scopeProjectsToBot\(projects, botName, membershipForBot\)/);
  // The old filter admitted a project the bot had merely chatted in.
  assert.doesNotMatch(
    rail,
    /row\.leadsSelectedBot === true\) return true/,
    "chat history must not stand in for membership",
  );
  assert.doesNotMatch(
    rail,
    /projGroup && projGroup\.items\.length > 0\) return true/,
    "a loaded conversation in a project is not membership",
  );
});

test("no bot selected, or a bot with no projects, never falls back to the full list", () => {
  // The old expression: botProjectRows.length > 0 ? botProjectRows : projectRows.
  // An empty bot scope therefore rendered every project in the workspace.
  assert.doesNotMatch(
    rail,
    /projectScope === "bot" && botProjectRows\.length > 0 \? botProjectRows : projectRows/,
    "an empty membership must stay empty",
  );
  assert.match(rail, /const displayedProjectRows = projectScope === "bot" \? botProjectRows : projectRows/);
});

test("the explicit All Projects toggle stays reachable even when the bot has none", () => {
  // Zero membership is a real answer, but the operator must still be able to
  // look at the rest of the workspace on purpose - the toggle is the explicit
  // choice, never the default.
  assert.match(
    rail,
    /membershipForBot !== null && botProjectRows\.length < projectRows\.length/,
  );
});

test("the rail reads membership once per bot, not once per project", () => {
  const start = rail.indexOf("listBotProjects(requestedBot).then(");
  const end = rail.indexOf("}, [membershipRequest]);");
  assert.notEqual(start, -1, "the aggregated membership effect must exist");
  assert.notEqual(
    end,
    -1,
    "the effect must depend on the membership request - the retry button and the project-list re-read are otherwise dead",
  );
  assert.ok(end > start);
  // The request value carries every trigger: the bot, an explicit retry, and
  // the project list itself (a create, delete or rename re-reads it). A lossy
  // summary such as projects.length would keep a rename from re-running.
  assert.match(rail, /const membershipRequest = useMemo\(/);
  assert.match(rail, /\(\) => \(\{ botName, membershipRefresh, projects \}\)/);
  assert.match(rail, /\[botName, membershipRefresh, projects\]/);
  // No per-project request for membership anywhere in the rail.
  assert.doesNotMatch(rail, /projects\.map\([^)]*listBotProjects/);
});

test("the rail reads thread rows without an any/unknown double cast", () => {
  // `thread as unknown as Record<string, unknown>` turns off type checking at
  // the one boundary where the row shape is shared. A spread keeps the check.
  assert.doesNotMatch(rail, /as unknown as/);
});

test("a failed membership read is disclosed, not rendered as 'no projects'", () => {
  assert.match(rail, /Could not read \{currentBotDisplayName\}&apos;s projects\./);
  assert.match(rail, /membershipMessage/);
  assert.match(rail, /Reading \{currentBotDisplayName\}&apos;s projects…/);
});

// ------------------------------------------------- conversation scoping (3)

test("the conversation list the rail receives is already scoped to the selected bot", () => {
  const chatView = flat(
    readFileSync(new URL("../../src/components/ChatView.tsx", import.meta.url), "utf8"),
  );
  assert.match(
    chatView,
    /threads=\{ activeBot \? threads\.filter\(\(t\) => threadOwner\(t\) === activeBot\.name\) : threads \}/,
    "ThreadSidebar must receive only the selected bot's conversations",
  );

  // And the rail does not re-broaden that list: its grouping only reads the
  // threads it was handed.
  assert.match(rail, /const groups = groupConversations\(threads, projects\)/);
});
