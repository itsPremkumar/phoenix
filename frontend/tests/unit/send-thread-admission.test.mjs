import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { stubUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const source = read("../../src/components/chat/send-thread-admission.ts")
  .replace(
    'from "@/lib/api"',
    `from "${stubUrl(`
    export async function createThread(title, options) {
      return globalThis.__createThread(title, options);
    }
  `)}"`,
  )
  .replace(
    'from "@/lib/history-store"',
    `from "${stubUrl(`
    export async function upsertLocalThread(thread) {
      return globalThis.__upsertLocalThread(thread);
    }
    export async function remapThreadId(localId, thread) {
      return globalThis.__remapThreadId(localId, thread);
    }
  `)}"`,
  )
  .replace(
    'from "@/lib/http"',
    `from "${stubUrl(`
    export function errMsg(error) {
      return error instanceof Error ? error.message : String(error);
    }
  `)}"`,
  );
const { admitDraftThread } = await import(stubUrl(source));

function setup({ activeThreadId = null, threads = [], createThread, remapThreadId } = {}) {
  const state = {
    activeThreadId,
    pendingProjectId: "project-1",
    threads,
    created: [],
    persisted: [],
    remapped: [],
    flashes: [],
    localThreadMeta: {},
  };
  globalThis.__createThread = async (title, options) => {
    state.created.push({ title, options });
    return createThread ? createThread(title, options) : "server-1";
  };
  globalThis.__upsertLocalThread = async (thread) => {
    state.persisted.push(thread);
  };
  globalThis.__remapThreadId = async (localId, thread) => {
    state.remapped.push({ localId, thread });
    return remapThreadId ? remapThreadId(localId, thread) : { migrated: true };
  };
  const setThreads = (update) => {
    state.threads = typeof update === "function" ? update(state.threads) : update;
  };
  const setActiveThreadId = (update) => {
    state.activeThreadId = typeof update === "function" ? update(state.activeThreadId) : update;
  };
  const setPendingProjectId = (update) => {
    state.pendingProjectId = typeof update === "function" ? update(state.pendingProjectId) : update;
  };
  const input = {
    activeThreadId: state.activeThreadId,
    threads: state.threads,
    pendingProjectId: state.pendingProjectId,
    activeBot: { name: "helper-bot" },
    content: "A prompt that needs its own server thread",
    draftProjectScope: () => ({ projectId: "project-1", workspace: "workspace-1" }),
    localThreadMetaRef: { current: state.localThreadMeta },
    persistLocalHistory: async (operation) => {
      await operation();
      return true;
    },
    flash: (message) => state.flashes.push(message),
    setThreads,
    setActiveThreadId,
    setPendingProjectId,
  };
  return { state, input };
}

test("admission persists and remaps a draft while returning its local id for caller cleanup", async () => {
  const { state, input } = setup();
  input.draftTitle = "Files: a report with a long name.txt";

  const result = await admitDraftThread(input);

  assert.equal(result.threadId, "server-1");
  assert.match(result.localThreadId, /^local-/);
  assert.equal(result.admissionError, null);
  assert.equal(state.persisted.length, 1);
  assert.equal(state.persisted[0].title, input.draftTitle);
  assert.equal(state.created[0].title, input.draftTitle);
  assert.deepEqual(state.created[0].options, {
    botName: "helper-bot",
    projectId: "project-1",
    workspace: "workspace-1",
  });
  assert.equal(state.remapped[0].localId, result.localThreadId);
  assert.equal(state.threads[0].thread_id, "server-1");
  assert.equal(state.activeThreadId, "server-1");
  assert.equal(state.pendingProjectId, null);
  assert.deepEqual(state.localThreadMeta["server-1"], { migrated: true });
});

test("a null server id leaves the saved draft available and reports no thrown error", async () => {
  const { state, input } = setup({ createThread: () => null });

  const result = await admitDraftThread(input);

  assert.equal(result.threadId, result.localThreadId);
  assert.match(result.threadId, /^local-/);
  assert.equal(result.admissionError, null);
  assert.equal(state.persisted.length, 1);
  assert.equal(state.remapped.length, 0);
  assert.equal(state.activeThreadId, result.localThreadId);
});

test("a server refusal is returned with the local draft id and the original error", async () => {
  const refusal = new Error("server unavailable");
  const { state, input } = setup({
    createThread: () => {
      throw refusal;
    },
  });

  const result = await admitDraftThread(input);

  assert.equal(result.threadId, result.localThreadId);
  assert.equal(result.admissionError, refusal);
  assert.equal(state.persisted.length, 1);
  assert.equal(state.remapped.length, 0);
});

test("an existing server thread is returned without creating another draft", async () => {
  const { state, input } = setup({ activeThreadId: "server-existing" });

  const result = await admitDraftThread(input);

  assert.equal(result.threadId, "server-existing");
  assert.equal(result.localThreadId, null);
  assert.equal(result.admissionError, null);
  assert.equal(state.created.length, 0);
  assert.equal(state.persisted.length, 0);
});

test("caller-specific remap failure is reported while server admission succeeds", async () => {
  const failure = new Error("local archive busy");
  const { state, input } = setup({
    remapThreadId: () => {
      throw failure;
    },
  });
  const remapFailures = [];
  input.onRemapFailure = (error) => remapFailures.push(error);

  const result = await admitDraftThread(input);

  assert.equal(result.threadId, "server-1");
  assert.deepEqual(remapFailures, [failure]);
  assert.deepEqual(state.flashes, []);
  assert.equal(state.threads[0].thread_id, "server-1");
});

test("shortcut and attachment flows delegate draft creation to the shared admission owner", () => {
  const chatView = read("../../src/components/ChatView.tsx");

  assert.match(
    chatView,
    /import \{ admitDraftThread \} from "@\/components\/chat\/send-thread-admission"/,
  );
  assert.match(
    chatView,
    /content: command,[\s\S]*?onRemapFailure:[\s\S]*?The shortcut chat exists on the server/,
  );
  assert.match(
    chatView,
    /content: title,[\s\S]*?draftTitle: title,[\s\S]*?The upload chat exists on the server/,
  );
  assert.doesNotMatch(chatView, /serverId = await createThread\(/);
});
