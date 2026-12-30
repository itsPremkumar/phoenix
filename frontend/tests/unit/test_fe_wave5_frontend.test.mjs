// Wave 5 regression tests (FE-01..FE-14).
// Pure Node: transpiles the real modules where behavior is testable and uses
// source assertions for the React wiring (no DOM/bundler required).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const read = (relative) => readFileSync(join(ROOT, relative), "utf8");

/* ── FE-02: 401 is expiry, 403 is permission ───────────────────────────── */

test("errMsg splits expired-session 401 from permission 403", () => {
  const src = read("src/lib/http.ts");
  const client = read("src/lib/api-client.ts");
  assert.match(src, /status === 401\) return "Your session has expired/);
  assert.match(src, /err\.status === 403\)\s*return "Not allowed/);
  // W2 moved the 401 publication behind the shared client: http.ts registers
  // the callback and api-client.ts fires it on a 401 response. Both halves are
  // pinned so an expired session is still published, not just paraphrased.
  assert.match(src, /onSessionExpired: \(\) => notifySessionExpired\(/);
  assert.match(client, /response\.status === 401\) options\.onSessionExpired\?\.\(\)/);
});

test("the session gate revalidates on visibility and on a published 401", () => {
  const src = read("src/components/BrowserSessionGate.tsx");
  assert.match(src, /visibilitychange/);
  assert.match(src, /SESSION_EXPIRED_EVENT/);
  assert.match(src, /session expired/);
  // No query cache exists to clear on identity switch (dead react-query layer
  // removed); the remaining privacy step is detaching the previous owner.
  assert.match(src, /setHistoryOwner\(null\)/);
  assert.doesNotMatch(src, /queryClient|react-query/);
});

/* ── FE-03: tri-state preference reads ─────────────────────────────────── */

const httpStub = stubUrl(`
export function errMsg(err) { return err instanceof Error ? err.message : String(err); }
export async function get(path) {
  if (globalThis.__FAIL_READS__) throw new Error("backend 500");
  return { data: globalThis.__PREF_VALUE__ ?? null };
}
export async function send(path, method, payload) {
  if (globalThis.__FAIL_WRITES__) throw new Error("backend 500");
  globalThis.__LAST_WRITE__ = { path, payload };
}
`);
const preferences = await import(moduleUrl("preferences", { stubs: { "./http": httpStub } }));

test("a failed preference read carries a reason and does not look like 'unset'", async () => {
  globalThis.__FAIL_READS__ = true;
  const result = await preferences.readServerPreference("ui.theme");
  assert.equal(result.ok, false);
  assert.match(result.reason, /backend 500/);
  globalThis.__FAIL_READS__ = false;
  globalThis.__PREF_VALUE__ = { mode: "dark" };
  const success = await preferences.readServerPreference("ui.theme");
  assert.equal(success.ok, true);
  assert.equal(success.value.mode, "dark");
  globalThis.__PREF_VALUE__ = null;
  const empty = await preferences.readServerPreference("ui.theme");
  assert.equal(empty.ok, true);
  assert.equal(empty.value, null);
});

test("soul reads are tri-state too", async () => {
  globalThis.__FAIL_READS__ = true;
  const failed = await preferences.readSoulDoc("soul");
  assert.equal(failed.ok, false);
  globalThis.__FAIL_READS__ = false;
});

test("a rejected preference write exposes a rollback hook and rethrows", async () => {
  const original = globalThis.__FAIL_WRITES__;
  globalThis.__FAIL_WRITES__ = true;
  let rolledBack = false;
  await assert.rejects(
    () =>
      preferences.writeServerPreference("ns", { a: 1 }, () => {
        rolledBack = true;
      }),
    /backend 500/,
  );
  assert.equal(rolledBack, true, "the optimistic toggle must be rolled back");
  globalThis.__FAIL_WRITES__ = original;
});

/* ── FE-05/06: bounded IndexedDB archive ───────────────────────────────── */

const history = await import(
  moduleUrl("history-store", {
    stubs: {
      "@/types/chat": stubUrl("export const ChatMessage = null; export const Thread = null;"),
      "@/lib/generated/protocol": stubUrl(
        'export const HISTORY_STORAGE_KEY = "alpha-chat-history";',
      ),
    },
  })
);

const thread = (id) => ({ thread_id: id, title: id, updated_at: new Date().toISOString() });
const message = (id) => ({ id, role: "user", content: id, createdAt: new Date().toISOString() });

test("the archive is bounded by thread, per-thread and global caps", async () => {
  history.configureHistoryArchive({ maxThreads: 2, maxMessagesPerThread: 3, maxTotalMessages: 4 });
  history.setHistoryOwner(null);
  await history.clearLocalStore();
  for (let i = 0; i < 5; i += 1) await history.upsertLocalThread(thread(`t${i}`));
  for (let i = 0; i < 6; i += 1) await history.appendLocalMessages("t0", [message(`m${i}`)]);
  const stats = await history.historyArchiveStats();
  assert.ok(stats.threads <= 2, `threads=${stats.threads}`);
  assert.ok(stats.messages <= 4, `messages=${stats.messages}`);
  assert.ok(stats.evicted > 0, "evictions must be counted, not silent");
  assert.equal(stats.backend, "memory", "Node has no IndexedDB; the fallback must be disclosed");
  history.configureHistoryArchive({});
});

test("expired records are dropped and counted instead of being shown", async () => {
  history.configureHistoryArchive({ ttlMs: 1 });
  await history.upsertLocalThread(thread("expired"));
  await new Promise((resolve) => setTimeout(resolve, 5));
  const stats = await history.historyArchiveStats();
  assert.equal(stats.threads, 0);
  assert.ok(stats.expired > 0);
  history.configureHistoryArchive({});
});

test("archive markers stop a reload from re-copying every thread", async () => {
  history.setHistoryOwner(null);
  await history.clearLocalStore();
  await history.upsertLocalThread(thread("stable"));
  assert.equal(await history.archiveMarker("stable"), null);
  await history.markThreadArchived("stable", "2026-01-01T00:00:00Z", 2);
  const marker = await history.archiveMarker("stable");
  assert.deepEqual(marker, { updatedAt: "2026-01-01T00:00:00Z", count: 2 });
});

test("the real module uses IndexedDB, not an unbounded Map", () => {
  const src = read("src/lib/history-store.ts");
  assert.match(src, /indexedDB\.open\(/);
  assert.match(src, /createObjectStore\(/);
  assert.match(src, /configureHistoryArchive/);
  assert.match(src, /markThreadArchived/);
});

/* ── FE-09: SSE status, bounded backoff, refetch on reopen ─────────────── */

class FakeEventSource {
  constructor(url) {
    this.url = url;
    this.listeners = new Map();
    FakeEventSource.instances.push(this);
  }
  addEventListener(type, handler) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(handler);
  }
  emit(type, data) {
    for (const handler of this.listeners.get(type) ?? []) {
      handler({ data: JSON.stringify(data) });
    }
  }
  close() {
    this.closed = true;
  }
}
FakeEventSource.instances = [];
globalThis.EventSource = FakeEventSource;
const { subscribeSseChannel } = await import(moduleUrl("sse-channel"));

test("SSE subscriptions expose connecting/online/offline and refetch on reopen", () => {
  const statuses = [];
  let reopens = 0;
  const dispose = subscribeSseChannel({
    url: "/api/stream",
    events: ["room_event"],
    onStatus: (status) => statuses.push(status),
    onReopen: () => {
      reopens += 1;
    },
    onEvent: () => undefined,
  });
  const source = FakeEventSource.instances.at(-1);
  assert.deepEqual(statuses, ["connecting"]);
  source.onopen();
  assert.equal(statuses.at(-1), "online");
  assert.equal(reopens, 1);
  source.onerror(new Event("error"));
  assert.equal(statuses.at(-1), "offline");
  dispose();
  assert.equal(source.closed, true);
});

/* ── FE-10: malformed runtime frames are disclosed ─────────────────────── */

test("malformed runtime data emits a gap frame rather than vanishing", () => {
  const src = read("src/lib/phoenix/sse.ts");
  assert.match(src, /event: "gap"/);
  assert.match(src, /Malformed runtime frame/);
  // The relay must stop translating after the run ended and after the one
  // gap disclosure; both guards are pinned individually because the
  // implementation splits them into separate early returns.
  assert.match(src, /if \(state\.ended\) return \[\];/);
  assert.match(src, /if \(state\.gapEmitted\) return \[\];/);
});

/* ── FE-07/08/11/14: source wiring ─────────────────────────────────────── */

test("bootstrap uses allSettled and renders per-surface errors", () => {
  const src = read("src/components/ChatView.tsx");
  assert.match(src, /Promise\.allSettled\(\[/);
  assert.match(src, /bootstrapErrors/);
  assert.match(src, /setServerHistoryError\(threadResult\.error\)/);
  assert.match(src, /setBotsError\(bList\.error\)/);
});

test("the slash palette has an explicit registry-unavailable state", () => {
  const composer = read("src/components/Composer.tsx");
  assert.match(composer, /registryUnavailable/);
  assert.match(composer, /built-in fallback — registry unavailable/);
  const chat = read("src/components/ChatView.tsx");
  assert.match(chat, /setSlashCommandsError/);
  assert.match(chat, /slashCommandsError=\{slashCommandsError\}/);
});

test("notice timers are owned and cancelled", () => {
  const hook = read("src/lib/use-notice.ts");
  assert.match(hook, /clearTimeout\(timerRef\.current\)/);
  assert.match(hook, /useEffect\(\s*\(\) =>\s*\(\)/);
  const settings = read("src/components/sections/SettingsSection.tsx");
  assert.match(settings, /noticeTimerRef/);
  const chat = read("src/components/ChatView.tsx");
  assert.match(chat, /noticeTimerRef/);
});

test("dead import and unused settings state were removed", () => {
  const chat = read("src/components/ChatView.tsx");
  assert.doesNotMatch(chat, /readStoredSwarmPreference/);
  const settings = read("src/components/sections/SettingsSection.tsx");
  assert.doesNotMatch(settings, /streamSpeed|codeHighlightTheme/);
});

/* ── FE-01/12: static-file wiring ──────────────────────────────────────── */

test("missing frontend build serves a diagnostic instead of a dev-server redirect", () => {
  const src = readFileSync(
    join(ROOT, "..", "crates", "hosts", "phoenix-api", "src", "frontend.rs"),
    "utf8",
  );
  assert.match(src, /attach_missing/);
  assert.match(src, /Phoenix UI build missing/);
  assert.match(src, /no-store/);
  assert.match(src, /is_hashed_asset/);
  assert.match(src, /no-cache/);
});
