// project-workspace.test.mjs - pins for D-30: a project without a folder was a
// dead end (the chat chip flipped back to "Standalone Chat • No project" and no
// thread could be bound), and project conversations were invisible to the crew.
//
// The design: the folder is the project's workspace and the durable
// conversation key, so the server derives a default under the configured
// workspace root instead of refusing, the project detail starts a conversation
// already bound to the project, and sharing announces it in the project room
// WITHOUT an @mention (the room route queues bot turns only for mentions, so
// sharing never spends model tokens).
//
// Pure Node test: projects.ts is transpiled and loaded through a CommonJS
// harness with its transport stubbed; the component claims are source pins.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const source = read("../../src/lib/projects.ts");
const compiled = ts.transpileModule(source, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

const templateSource = read("../../src/lib/generated/project-templates.ts");
const templateCompiled = ts.transpileModule(templateSource, {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
const templateExports = {};
new Function("exports", "require", templateCompiled)(templateExports, (dependency) => {
  throw new Error(`unexpected dependency in generated template module: ${dependency}`);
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
    async projectRooms() {
      return { rooms: [], count: 0 };
    },
  };
  const comm = {
    async roomMessageCount() {
      return 0;
    },
  };
  const envelope = stubModuleExports("./api-envelope");
  new Function("exports", "require", compiled)(exports, (dependency) => {
    if (dependency === "./api-envelope") return envelope;
    if (dependency === "./generated/project-templates") return templateExports;
    if (dependency === "./project-hub") return hub;
    if (dependency === "./comm") return comm;
    if (dependency === "./project-thread-pagination") return stubModuleExports("./project-thread-pagination");
    assert.equal(dependency, "./http");
    return http;
  });
  return { projects: exports, calls };
}

/** The source between two unique markers, asserting both exist in order. */
function between(text, start, end) {
  const from = text.indexOf(start);
  assert.notEqual(from, -1, `missing ${JSON.stringify(start)}`);
  const to = text.indexOf(end, from + start.length);
  assert.notEqual(to, -1, `missing ${JSON.stringify(end)} after ${JSON.stringify(start)}`);
  return text.slice(from, to);
}

// ------------------------------------------------------------------ client

test("the default folder is requested from the server, never composed in the client", async () => {
  const { projects, calls } = loadProjects({
    send: async (path, method, payload) => {
      assert.equal(path, "/projects/project%2F1");
      assert.equal(method, "PATCH");
      assert.deepEqual(payload, { use_default_folder: true });
      return { id: "project/1", name: "Bot Collab", folder: "C:/ws/projects/project/1" };
    },
  });
  const project = await projects.ensureProjectFolder("project/1");
  assert.equal(project.folder, "C:/ws/projects/project/1");
  assert.equal(calls.length, 1);
});

test("an ensure answer without a folder stays honestly null", async () => {
  const { projects } = loadProjects({
    send: async () => ({ id: "project/1", name: "Bot Collab", folder: "" }),
  });
  assert.equal((await projects.ensureProjectFolder("project/1")).folder, null);
});

// ---------------------------------------------------------- project detail

const section = read("../../src/components/sections/ProjectsSection.tsx");
const detailPanel = read("../../src/components/projects/project-detail-panel.tsx");

test("the project detail starts a conversation already bound to the project", () => {
  assert.match(section, /Start conversation/);
  const start = between(section, "const startProjectConversation", "const shareExistingThread");
  assert.match(start, /projectWorkspaceFolder\(project\)/, "the folder comes from the project itself");
  assert.match(start, /createThread\(title, \{/);
  assert.match(start, /workspace: folder/, "the thread carries the project folder as its workspace");
  assert.match(start, /props\.onOpenThread\(threadId\)/, "the created conversation is opened");
  // A project without a folder leads to the setter instead of a silent refusal.
  assert.match(start, /setDetailTab\("overview"\)/);
});

test("a project without a folder is repaired inline, with a one-click default", () => {
  assert.match(detailPanel, /aria-label=\{`Project folder for \$\{p\.name\}`\}/);
  assert.match(detailPanel, /onClick=\{\(\) => void setDefaultProjectFolder\(p\)\}/);
  const repair = between(section, "const setDefaultProjectFolder", "const selectedProject");
  assert.match(repair, /ensureProjectFolder\(project\.id\)/);
  const save = between(section, "const saveProjectFolder", "const setDefaultProjectFolder");
  assert.match(save, /validateWorkspacePath\(folder\)/, "the jail path is validated before it is stored");
  assert.match(save, /updateProject\(project\.id, \{ folder \}\)/);
});

test("sharing a conversation with the crew posts a summary without mentioning a bot", () => {
  const share = between(section, "const shareConversationWithCrew", "const startProjectConversation");
  assert.match(share, /postToRoom\(/);
  assert.match(share, /thread \$\{threadId\.slice\(0, 8\)\}/, "the thread is identifiable in the room");
  // No @mention in the posted text: the room route queues bot turns only for
  // explicit mentions, so sharing cannot spend model tokens.
  const post = between(share, "await postToRoom(", ");");
  assert.doesNotMatch(post, /@/);
});

// ----------------------------------------------------------------- chat chip

const chat = [
  read("../../src/components/chat/use-draft-scope.ts"),
  read("../../src/components/ChatView.tsx"),
].join("\n");

test("the chat project chip repairs a folder-less project instead of flipping back", () => {
  assert.match(chat, /const ensureProjectWorkspace = async/);
  assert.match(chat, /ensureProjectFolder\(projectId\)/);
  const pick = between(chat, "const handlePickProject", "// Keep the resolved identity");
  const repairAt = pick.indexOf("ensureProjectWorkspace(projectId)");
  const moveAt = pick.indexOf("await moveThread(activeThreadId, projectId)");
  assert.notEqual(repairAt, -1, "the pick repairs the project");
  assert.notEqual(moveAt, -1, "the pick still moves the persisted chat");
  assert.ok(repairAt < moveAt, "the folder exists before the move is attempted");
});

test("a new chat for a folder-less project is repaired, not refused", () => {
  const newChat = between(chat, "const handleNewChat", "const globalShortcutRef");
  assert.match(newChat, /void ensureProjectFolder\(projectId\)/);
  assert.match(
    newChat,
    /draftScopeGenerationRef\.current !== generation/,
    "a late repair must not scope a later draft",
  );
  assert.doesNotMatch(newChat, /has no project folder, so a new chat cannot be scoped/);
});
