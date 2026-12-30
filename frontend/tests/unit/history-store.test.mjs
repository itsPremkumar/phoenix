import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { commonJsModule } from "../support/test-modules.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("the session archive is IndexedDB-backed, bounded and never uses localStorage", () => {
  const source = read("../../src/lib/history-store.ts");
  assert.match(source, /indexedDB\.open\(/);
  assert.match(source, /createObjectStore\(/);
  assert.doesNotMatch(source, /\blocalStorage\./);
  // The caps are configurable (never hardcoded into a growing map) and enforced.
  assert.match(source, /configureHistoryArchive/);
  assert.match(source, /maxMessagesPerThread/);
  assert.match(source, /maxTotalMessages/);
  assert.match(source, /ttlMs/);
  assert.match(source, /if \(typeof message\.content === "string"\) content = message\.content/);
});

test("opening New Chat is ephemeral and only the first real action creates a thread", () => {
  const source = [
    read("../../src/components/chat/use-send-message.ts"),
    // The draft admission moved to its own module with the send-path split;
    // the slice below still spans it because both markers surround this file.
    read("../../src/components/chat/send-thread-admission.ts"),
    read("../../src/components/ChatView.tsx"),
  ].join("\n");
  const draftScope = read("../../src/components/chat/use-draft-scope.ts");
  const clearDraft = draftScope.slice(
    draftScope.indexOf("export function clearDraftChatState"),
    draftScope.indexOf("export function useDraftScope"),
  );
  const newChat = draftScope.slice(
    draftScope.indexOf("const handleNewChat"),
    draftScope.indexOf("/** Owner of a thread"),
  );
  assert.match(newChat, /clearDraftChatState\(/);
  assert.match(clearDraft, /setActiveThreadId\(null\)/);
  assert.doesNotMatch(newChat, /createThread\(/);
  assert.doesNotMatch(newChat, /upsertLocalThread\(/);

  const send = read("../../src/components/chat/use-send-message.ts");
  const admission = read("../../src/components/chat/send-thread-admission.ts");
  assert.match(send, /admitDraftThread\(/);
  assert.match(admission, /if \(!threadId \|\| threadId\.startsWith\("local-"\)\)/);
  assert.match(admission, /const title = draftTitle \?\? content\.slice\(0, 30\)/);
  assert.match(admission, /createThread\(title, \{/);

  const attach = source.slice(
    source.indexOf("const handleAttach"),
    source.indexOf("const handleSaveGoal"),
  );
  assert.match(attach, /deleteThread\(draftServerId\)/);
  assert.match(attach, /empty draft was removed/);
});

test("thread and message APIs walk every server page", () => {
  const source = read("../../src/lib/api.ts");
  const threadList = source.slice(
    source.indexOf("export async function fetchThreadsResult"),
    source.indexOf("/**\n * LEGACY-COMPAT thread list"),
  );
  assert.match(threadList, /while \(true\)/);
  assert.match(threadList, /offset \+= list\.length/);
  assert.doesNotMatch(threadList, /limit = 100/);

  const history = source.slice(
    source.indexOf("export async function fetchThreadHistoryResult"),
    source.indexOf("/**\n * LEGACY-COMPAT thread history"),
  );
  assert.match(history, /messages\/page/);
  assert.match(history, /next_before_seq/);
  assert.match(history, /while \(true\)/);

  const titleSearch = read("../../src/lib/threads-ext.ts");
  assert.match(titleSearch, /pageSize = 200/);
  assert.match(titleSearch, /offset \+= page\.length/);
  // Every page walk needs a non-advancing guard, or a server that ignores
  // `offset` loops forever.
  assert.match(titleSearch, /did not advance/);

  // …and the same rule for the project conversation list.
  const projects = read("../../src/lib/projects.ts");
  const pagination = read("../../src/lib/project-thread-pagination.ts");
  assert.match(projects, /readProjectConversationPages\(/);
  assert.match(pagination, /export async function readProjectConversationPages/);
  assert.match(pagination, /pagination did not advance/);
});

test("bot profiles expose project creation and Projects manages multi-bot membership", () => {
  const detail = read("../../src/components/bots/BotDetailPanel.tsx");
  assert.match(detail, /createProject\(/);
  assert.match(detail, /\[\s*\{\s*name:\s*bot\.name,\s*role:\s*"lead"\s*\},?\s*\]/);

  const card = read("../../src/components/bots/BotProfileCard.tsx");
  // BOT-22: the card itself opens the profile panel; the second Profile
  // button for the same action is gone, so the pin names the card's handler.
  assert.match(card, /onClick=\{\(\) => onSelect\(bot\)\}/);
  assert.match(card, /onSelect\(bot\)/);

  const projects = read("../../src/components/sections/ProjectsSection.tsx");
  const projectStaffing = read("../../src/components/projects/project-staffing-panel.tsx");
  assert.match(projects, /attachProjectAgents/);
  assert.match(projects, /detachProjectAgent/);
  assert.match(projects, /type="checkbox"/);
  assert.match(projectStaffing, /Add .*selected bot/);
});

test("the local archive is never destructively swept for 'empty' threads on startup", () => {
  const source = read("../../src/lib/history-store.ts");
  // Inferring emptiness from an absent local message list destroys real
  // server-side history, so the sweep must not exist at all.
  assert.doesNotMatch(source, /removeEmptyLocalThreads/);
  const chatView = read("../../src/components/chat/history-archive.ts");
  assert.doesNotMatch(chatView, /removeEmptyLocalThreads/);

  // A thread is hidden only behind a complete empty server page AND a
  // confirmed empty upload list; a partial page or failed read never hides it.
  const hide = chatView.slice(
    chatView.indexOf("async function hideConfirmedEmptyDrafts"),
    chatView.indexOf("async function archiveServerHistory"),
  );
  assert.match(hide, /if \(history\.incomplete\) \{/);
  assert.match(hide, /A partial page cannot prove the thread is empty/);
  assert.match(hide, /uploads unavailable/);
});

test("local history writes mutate an owner-scoped projection, then await persistence", () => {
  const source = read("../../src/lib/history-store.ts");
  for (const fn of [
    "export async function upsertLocalThread",
    "export async function appendLocalMessages",
    "export async function updateLocalMessage",
    "export async function setThreadMeta",
  ]) {
    const start = source.indexOf(fn);
    assert.ok(start > 0, `missing ${fn}`);
    const body = source.slice(start, source.indexOf("\nexport ", start + 10));
    assert.match(
      body,
      /getOwnerState\(owner\)/,
      `${fn} must read-modify-write the owner projection`,
    );
    assert.match(body, /await hydrate\(state, owner\)/, `${fn} must hydrate before mutating`);
    assert.match(
      body,
      /await save\(state, owner, record\)/,
      `${fn} must await durable confirmation`,
    );
  }
});

test("owner projections are bounded and IndexedDB handles are cached per owner", () => {
  const source = read("../../src/lib/history-store.ts");
  assert.doesNotMatch(source, /databasePromise/);
  assert.match(source, /ownerStates = new Map/);
  assert.match(source, /MAX_OWNER_PROJECTIONS/);
  assert.match(source, /dbHandles = new Map/);
});

test("thread metadata merges field-wise, distinguishing an omitted field from an explicit null", () => {
  const source = read("../../src/lib/history-store.ts");
  const merge = source.slice(
    source.indexOf("function mergeThreadFields"),
    source.indexOf("function mergeMessageFields"),
  );
  // An older Gateway that omits bot_name / project_id must not drop the badge…
  assert.match(merge, /if \(value === undefined \|\| value === ""\) continue;/);
  assert.match(merge, /merged\.thread_id = incoming\.thread_id/);
  // …but an explicit null is the server saying "unassigned" and must clear it,
  // otherwise a chat moved out of a project keeps that scope forever.
  assert.doesNotMatch(merge, /value === null/);

  // The chat view applies the identical rule when merging the server list.
  const chatView = read("../../src/components/ChatView.tsx");
  const view = chatView.slice(
    chatView.indexOf("const mergeThreads"),
    chatView.indexOf("const reloadThreads"),
  );
  assert.match(view, /if \(value === undefined \|\| value === ""\) continue/);
  assert.doesNotMatch(view, /value === null/);
  assert.doesNotMatch(view, /\{ \.\.\.local, \.\.\.serverThread \}/);

  // api.ts is the producer of that contract: the key is only written when the
  // server actually sent the field, and "" is the documented omission sentinel.
  const api = read("../../src/lib/api.ts");
  assert.match(api, /Empty optional strings let mergeThreads preserve a known local/);
  assert.match(
    api,
    /Object\.hasOwn\(metadata, "alpha_project_id"\) \|\| Object\.hasOwn\(row, "project_id"\)/,
  );
});

test("the whole server history is archived on this computer in bounded background batches", () => {
  const chatView = [
    read("../../src/components/ChatView.tsx"),
    read("../../src/components/chat/use-thread-owner.ts"),
  ].join("\n");
  const archiveModule = read("../../src/components/chat/history-archive.ts");
  const archive = archiveModule.slice(
    archiveModule.indexOf("async function archiveServerHistory"),
    archiveModule.indexOf("export function startHistoryArchive"),
  );
  assert.match(
    archive,
    /for \(const thread of threads\)|for \(let offset = 0; offset < threads\.length/,
  );
  assert.match(archive, /ARCHIVE_BATCH_SIZE/);
  // Partial pages are real history and are archived, with the truncation stated.
  assert.match(archive, /archived partially/);
  assert.match(archive, /await setLocalMessages\(thread\.thread_id, history\.value\)/);
  // The run is fire-and-forget so first paint is not blocked.
  assert.match(archiveModule, /void archiveServerHistory\(/);
  assert.match(archiveModule, /archiveInFlightRef\.current/);
  // A partial page is surfaced in the opened conversation, not hidden.
  const load = chatView.slice(
    chatView.indexOf("async function loadMessages"),
    chatView.indexOf("Restore this conversation's specialist bot"),
  );
  assert.match(load, /history\.incomplete/);
  assert.match(load, /only partially loaded/);
});

test("an unavailable server conversation list is stated, not rendered as empty history", () => {
  const chatView = read("../../src/components/ChatView.tsx");
  assert.match(chatView, /serverHistoryError/);
  assert.match(chatView, /Server conversation list unavailable/);
  assert.match(chatView, /not a confirmed empty history/);
  // A failed refresh keeps the already-listed conversations on screen.
  const reload = chatView.slice(
    chatView.indexOf("const reloadThreads"),
    chatView.indexOf("// Fetch the complete message feed"),
  );
  assert.match(reload, /setServerHistoryError\(result\.error\)/);
  assert.match(reload, /setServerHistoryError\(null\)/);
});

test("a Gateway outage is one banner, not two disagreeing ones", () => {
  const chatView = read("../../src/components/ChatView.tsx");
  // The amber history banner speaks only for a failure the Gateway
  // did NOT explain: during a confirmed outage (`gatewayOk === false`)
  // the history read failed because the Gateway is down, so the red
  // offline banner is the single alert for that cause. The two
  // banners used to render together with independent dismissal,
  // leaving the amber one implying a partial problem after the red
  // one was dismissed.
  assert.match(chatView, /serverHistoryError && view === "chat" && gatewayOk !== false/);
  // The red banner keeps its own gate and dismissal.
  assert.match(chatView, /gatewayOk === false && !offlineDismissed/);
  // Suppressing the amber banner must not lose its information: the
  // outage banner itself discloses that the visible list is the local
  // copy rather than a confirmed empty history.
  assert.match(
    chatView,
    /the\s+conversation list below\s+is the complete local copy, not a\s+confirmed empty history/,
  );
  // The history error is never force-cleared by the outage path: the
  // probe's success handler re-arms only its own dismissal, so the
  // amber banner re-renders the moment the Gateway answers again.
  //
  // Newlines are normalised before slicing: the slice anchors are literal
  // multi-line strings, and a CRLF file with one LF-only line inserted by an
  // edit makes `indexOf` return -1 — which silently turns `slice(start, -1)`
  // into "the entire rest of the file" and fails this assertion for a reason
  // that has nothing to do with the behaviour under test.
  const normalised = chatView.replace(/\r\n/g, "\n");
  const probe = normalised.slice(
    normalised.indexOf("const probeGateway"),
    normalised.indexOf("useEffect(() => {\n    probeGateway();"),
  );
  assert.match(probe, /setGatewayOk\(true\)/);
  assert.doesNotMatch(probe, /setServerHistoryError/);
});

test("a stream that outlives its conversation and rapid duplicate uploads are both fenced", () => {
  const chatView = [
    read("../../src/components/ChatView.tsx"),
    read("../../src/components/chat/use-send-message.ts"),
  ].join("\n");
  // Run generation: navigation invalidates the run's React state writes.
  assert.match(
    chatView,
    /const runIsCurrent = \(\) => runGenerationRef\.current === runGeneration;/,
  );
  assert.match(
    chatView,
    /const stopVoiceForNavigation = \(\) => \{\s*\n\s*\/\/[\s\S]*?runGenerationRef\.current \+= 1;/,
  );
  // The workspace-wide in-flight flag always clears, or the composer wedges.
  assert.match(chatView, /finally \{\s*\n[^}]*setIsLoading\(false\);/);
  // Attachment lock: two rapid drops must not each create a draft thread.
  assert.match(chatView, /if \(attachmentLockRef\.current\) \{/);
  assert.match(chatView, /attachmentLockRef\.current = true;/);
  assert.match(chatView, /attachmentLockRef\.current = false;/);
});

test("sidebar search drops stale responses so a slow query cannot overwrite a newer one", () => {
  const sidebar = read("../../src/components/ThreadSidebar.tsx");
  assert.match(sidebar, /searchGenerationRef/);
  assert.match(sidebar, /if \(searchGenerationRef\.current !== generation\) return;/);
});

// ── Executable durability tests ─────────────────────────────────────────
//
// These run the real `history-store` module (transpiled, no IndexedDB global
// unless a test installs one), so the archive behaviour is exercised instead
// of pinned as source text. Each `loadHistoryStore()` call is a fresh module
// instance: owner projections and limits never leak between cases.

const PROTOCOL_STUB = { HISTORY_STORAGE_KEY: "alpha-chat-history" };

function loadHistoryStore(globals = {}) {
  return commonJsModule("history-store", {
    require: (specifier) => {
      if (specifier === "@/lib/generated/protocol") return PROTOCOL_STUB;
      throw new Error(`history-store required an unexpected module: ${specifier}`);
    },
    globals,
  });
}

const chatThread = (id, title) => ({
  thread_id: id,
  title,
  created_at: "2026-12-20T00:00:00.000Z",
  updated_at: "2026-12-20T00:00:00.000Z",
});

const chatMessage = (id, content) => ({
  id,
  role: "user",
  content,
  createdAt: "2026-12-20T00:00:00.000Z",
});

/**
 * Minimal IndexedDB double: one object store, request callbacks fired on a
 * microtask (after the caller assigned onsuccess/onerror), optional failures.
 */
function fakeIndexedDb({ rows = [], putError = null } = {}) {
  const request = (run) => {
    const req = { result: undefined, error: null, onsuccess: null, onerror: null };
    queueMicrotask(() => {
      try {
        req.result = run();
        req.onsuccess?.();
      } catch (error) {
        req.error = error;
        req.onerror?.();
      }
    });
    return req;
  };
  const store = {
    getAll: () => request(() => rows),
    put: (record) =>
      request(() => {
        if (putError) throw putError;
        return record.threadId;
      }),
    delete: () => request(() => undefined),
    clear: () => request(() => undefined),
  };
  const db = {
    objectStoreNames: { contains: () => true },
    transaction: () => ({ objectStore: () => store }),
  };
  return {
    open: () => {
      const req = {
        result: db,
        error: null,
        onupgradeneeded: null,
        onsuccess: null,
        onerror: null,
        onblocked: null,
      };
      queueMicrotask(() => req.onsuccess?.());
      return req;
    },
  };
}

test("a corrupt or truncated backup file surfaces an error and never resets the archive", async () => {
  const store = loadHistoryStore();
  await store.upsertLocalThread(chatThread("t-keep", "Keep this conversation"));
  await store.appendLocalMessages("t-keep", [
    chatMessage("m-keep", "the only copy of this answer"),
  ]);
  await store.setThreadMeta("t-keep", { botName: "Aster", goal: "keep the archive" });

  const cases = [
    ["garbage JSON", "definitely not json at all", Error],
    [
      "truncated JSON",
      '{"app":"alpha-chat-history","version":1,"threads":[{"thread_id":"t-x"',
      Error,
    ],
    [
      "wrong shape (threads is not a list)",
      JSON.stringify({ app: "alpha-chat-history", version: 1, threads: "not-a-list" }),
      /not a valid chat history export/,
    ],
    ["null body", "null", /not a valid chat history export/],
    ["array body", "[]", /not a valid chat history export/],
  ];

  for (const [label, text, expected] of cases) {
    await assert.rejects(store.importStoreJson(text), expected, `${label} must surface an error`);
    const after = await store.loadStore();
    assert.deepEqual(
      after.threads.map((thread) => thread.thread_id),
      ["t-keep"],
      `${label} must not remove the thread`,
    );
    assert.deepEqual(
      after.messages["t-keep"].map((message) => message.id),
      ["m-keep"],
      `${label} must not remove the messages`,
    );
    assert.equal(after.meta["t-keep"].botName, "Aster", `${label} must not remove the metadata`);
  }
});

test("Backup output restores through Restore", async () => {
  const store = loadHistoryStore();
  await store.upsertLocalThread(chatThread("t-1", "First conversation"));
  await store.appendLocalMessages("t-1", [
    chatMessage("m-1", "hello"),
    chatMessage("m-2", "world"),
  ]);
  await store.setThreadMeta("t-1", { botName: "Aster", goal: "ship it" });

  const backup = await store.exportStoreJson();
  const parsed = JSON.parse(backup);
  assert.equal(parsed.app, "alpha-chat-history");
  assert.equal(parsed.version, 1);
  assert.ok(Array.isArray(parsed.threads));
  assert.equal(typeof parsed.exportedAt, "string");

  await store.clearLocalStore();
  assert.deepEqual((await store.loadStore()).threads, []);

  const counts = await store.importStoreJson(backup);
  assert.deepEqual(counts, { threads: 1, messages: 2 });

  const restored = await store.loadStore();
  assert.deepEqual(
    restored.threads.map((thread) => thread.thread_id),
    ["t-1"],
  );
  assert.equal(restored.threads[0].title, "First conversation");
  assert.deepEqual(
    restored.messages["t-1"].map((message) => message.content),
    ["hello", "world"],
  );
  assert.equal(restored.meta["t-1"].botName, "Aster");
  assert.equal(restored.meta["t-1"].goal, "ship it");

  // A second Restore of the same file is additive, never destructive.
  assert.deepEqual(await store.importStoreJson(backup), { threads: 0, messages: 0 });
  assert.deepEqual(
    (await store.loadStore()).messages["t-1"].map((message) => message.id),
    ["m-1", "m-2"],
  );
});

test("a corrupt durable archive is reported and its readable records still load", async () => {
  const good = {
    threadId: "t-good",
    thread: chatThread("t-good", "Survivor"),
    messages: [chatMessage("m-1", "kept")],
    meta: { botName: null, goal: null },
    touchedAt: Date.now(),
  };
  const store = loadHistoryStore({
    indexedDB: fakeIndexedDb({
      rows: [
        good,
        null,
        42,
        { threadId: "t-bad" },
        { threadId: "t-bad2", thread: {}, messages: "not-a-list" },
      ],
    }),
  });

  const loaded = await store.loadStore();
  assert.deepEqual(
    loaded.threads.map((thread) => thread.thread_id),
    ["t-good"],
  );
  assert.deepEqual(
    loaded.messages["t-good"].map((message) => message.id),
    ["m-1"],
  );
  // The four unreadable rows are disclosed, never silently dropped.
  assert.match(loaded.warning, /4 unreadable records kept on disk, 1 recovered/);
});

test("a failed durable write is reported and counted, not swallowed", async () => {
  const store = loadHistoryStore({
    indexedDB: fakeIndexedDb({ putError: new Error("QuotaExceededError") }),
  });

  await assert.rejects(
    store.upsertLocalThread(chatThread("t-1", "Write me")),
    /QuotaExceededError/,
  );
  const stats = await store.historyArchiveStats();
  assert.equal(stats.failedWrites, 1);
  assert.equal(stats.backend, "indexeddb");
  const loaded = await store.loadStore();
  assert.match(loaded.warning, /Local archive write failed: QuotaExceededError/);
});
