import { HISTORY_STORAGE_KEY } from "@/lib/generated/protocol";
import type { ChatMessage, Thread } from "@/types/chat";

/**
 * Bounded, IndexedDB-backed chat archive.
 *
 * SurrealDB on the server is the sole authoritative store for threads and
 * messages. This module keeps a **bounded working copy** on this computer for
 * optimistic UI updates and offline reading. The old implementation was an
 * unbounded in-memory `Map` that grew for the life of the tab and never
 * persisted anything despite the `indexedDB`-sounding database name.
 *
 * Every owner gets its own database so a human account can never inherit the
 * pre-identity local archive. Records carry a touch timestamp; TTL and LRU
 * eviction bound both the number of threads and the total message count.
 */

const DB_NAME = HISTORY_STORAGE_KEY;
const DB_VERSION = 1;
const ARCHIVE_STORE = "archive";

export interface ThreadMeta {
  botName: string | null;
  goal: string | null;
  /** Server `updated_at` already copied into this archive, if any. */
  archivedUpdatedAt?: string | null;
  /** How many messages were copied for that server revision. */
  archivedCount?: number;
}

export interface StoreShape {
  version: 1;
  threads: Thread[];
  messages: Record<string, ChatMessage[]>;
  meta: Record<string, ThreadMeta>;
  warning?: string;
}

export interface HistoryArchiveLimits {
  maxThreads: number;
  maxMessagesPerThread: number;
  maxTotalMessages: number;
  ttlMs: number;
}

/** Defaults can be overridden at startup from configuration; never unbounded. */
export const DEFAULT_HISTORY_ARCHIVE_LIMITS: HistoryArchiveLimits = {
  maxThreads: 200,
  maxMessagesPerThread: 500,
  maxTotalMessages: 5000,
  ttlMs: 90 * 24 * 60 * 60 * 1000,
};

let limits: HistoryArchiveLimits = { ...DEFAULT_HISTORY_ARCHIVE_LIMITS };

/** Clamp every limit to a finite positive value so a bad config cannot unbound the archive. */
export function configureHistoryArchive(overrides: Partial<HistoryArchiveLimits>): void {
  const positive = (value: number | undefined, fallback: number) =>
    typeof value === "number" && Number.isFinite(value) && value > 0 ? Math.floor(value) : fallback;
  limits = {
    maxThreads: positive(overrides.maxThreads, DEFAULT_HISTORY_ARCHIVE_LIMITS.maxThreads),
    maxMessagesPerThread: positive(
      overrides.maxMessagesPerThread,
      DEFAULT_HISTORY_ARCHIVE_LIMITS.maxMessagesPerThread,
    ),
    maxTotalMessages: positive(
      overrides.maxTotalMessages,
      DEFAULT_HISTORY_ARCHIVE_LIMITS.maxTotalMessages,
    ),
    ttlMs: positive(overrides.ttlMs, DEFAULT_HISTORY_ARCHIVE_LIMITS.ttlMs),
  };
  // Re-evaluate cached projections against the new caps.
  for (const [owner, state] of ownerStates) enforceLimits(state, owner);
}

interface ArchiveRecord {
  threadId: string;
  thread: Thread;
  messages: ChatMessage[];
  meta: ThreadMeta;
  touchedAt: number;
}

interface OwnerState {
  records: Map<string, ArchiveRecord>;
  hydrated: boolean;
  hydrating: Promise<void> | null;
  warning: string | null;
  evicted: number;
  expired: number;
  failedWrites: number;
  used: number;
}

let historyOwner: string | null = null;
const ownerStates = new Map<string, OwnerState>();
const dbHandles = new Map<string, Promise<IDBDatabase | null>>();
const MAX_OWNER_PROJECTIONS = 8;

function ownerKey(owner: string | null): string {
  return owner ?? "__default__";
}

function getOwnerState(owner: string | null): OwnerState {
  const key = ownerKey(owner);
  let state = ownerStates.get(key);
  if (!state) {
    state = {
      records: new Map(),
      hydrated: false,
      hydrating: null,
      warning: null,
      evicted: 0,
      expired: 0,
      failedWrites: 0,
      used: Date.now(),
    };
    ownerStates.set(key, state);
    // Only a bounded number of owner projections stay in memory at once. The
    // durable records remain in their own IndexedDB databases.
    while (ownerStates.size > MAX_OWNER_PROJECTIONS) {
      let oldestKey: string | null = null;
      let oldestUsed = Infinity;
      for (const [candidate, value] of ownerStates) {
        if (value.used < oldestUsed) {
          oldestUsed = value.used;
          oldestKey = candidate;
        }
      }
      if (oldestKey === null) break;
      ownerStates.delete(oldestKey);
    }
  }
  state.used = Date.now();
  return state;
}

/** Separate human account archives without deleting or adopting legacy data. */
export function historyDatabaseName(owner: string | null): string {
  if (owner !== null && !/^[A-Za-z0-9_-]{1,160}$/.test(owner))
    throw new Error("Invalid local history owner.");
  return owner === null ? DB_NAME : `${DB_NAME}.${owner}`;
}

/** Set once by the session gate before any private views mount. */
export function setHistoryOwner(owner: string | null): void {
  historyDatabaseName(owner);
  historyOwner = owner;
}

/* ── IndexedDB plumbing (no-op in non-browser runtimes) ─────────────────── */

function openDatabase(owner: string | null): Promise<IDBDatabase | null> {
  const key = ownerKey(owner);
  const cached = dbHandles.get(key);
  if (cached) return cached;
  const opened = new Promise<IDBDatabase | null>((resolve) => {
    if (typeof indexedDB === "undefined") {
      resolve(null);
      return;
    }
    let request: IDBOpenDBRequest;
    try {
      request = indexedDB.open(historyDatabaseName(owner), DB_VERSION);
    } catch {
      resolve(null);
      return;
    }
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains(ARCHIVE_STORE)) {
        db.createObjectStore(ARCHIVE_STORE, { keyPath: "threadId" });
      }
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => resolve(null);
    request.onblocked = () => resolve(null);
  });
  dbHandles.set(key, opened);
  return opened;
}

function idbRequest<T>(
  db: IDBDatabase,
  mode: IDBTransactionMode,
  run: (store: IDBObjectStore) => IDBRequest<T>,
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const tx = db.transaction(ARCHIVE_STORE, mode);
    const request = run(tx.objectStore(ARCHIVE_STORE));
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error("IndexedDB request failed."));
  });
}

async function readRecords(owner: string | null): Promise<ArchiveRecord[] | null> {
  const db = await openDatabase(owner);
  if (!db) return null;
  return idbRequest<ArchiveRecord[]>(db, "readonly", (store) => store.getAll());
}

async function putRecord(owner: string | null, record: ArchiveRecord): Promise<boolean> {
  const db = await openDatabase(owner);
  if (!db) return false;
  await idbRequest<IDBValidKey>(db, "readwrite", (store) => store.put(record));
  return true;
}

async function deleteRecord(owner: string | null, threadId: string): Promise<boolean> {
  const db = await openDatabase(owner);
  if (!db) return false;
  await idbRequest<undefined>(db, "readwrite", (store) => store.delete(threadId));
  return true;
}

async function clearRecords(owner: string | null): Promise<boolean> {
  const db = await openDatabase(owner);
  if (!db) return false;
  await idbRequest<undefined>(db, "readwrite", (store) => store.clear());
  return true;
}

/* ── Bounds: TTL first, then per-thread cap, then LRU/global cap ────────── */

function isValidRecord(value: unknown): value is ArchiveRecord {
  if (!value || typeof value !== "object") return false;
  const record = value as ArchiveRecord;
  return (
    typeof record.threadId === "string" &&
    !!record.thread &&
    typeof record.thread.thread_id === "string" &&
    Array.isArray(record.messages)
  );
}

function enforceLimits(state: OwnerState, owner: string | null): void {
  const now = Date.now();
  for (const [id, record] of state.records) {
    if (now - record.touchedAt > limits.ttlMs) {
      state.records.delete(id);
      state.expired += 1;
      void deleteRecord(owner, id).catch(() => undefined);
      continue;
    }
    if (record.messages.length > limits.maxMessagesPerThread) {
      record.messages = record.messages.slice(-limits.maxMessagesPerThread);
      state.evicted += 1;
      void putRecord(owner, record).catch(() => undefined);
    }
  }
  // Global message cap: drop the least recently touched threads first.
  let total = Array.from(state.records.values()).reduce((sum, r) => sum + r.messages.length, 0);
  if (total > limits.maxTotalMessages || state.records.size > limits.maxThreads) {
    const ordered = Array.from(state.records.values()).sort((a, b) => a.touchedAt - b.touchedAt);
    for (const record of ordered) {
      if (total <= limits.maxTotalMessages && state.records.size <= limits.maxThreads) break;
      state.records.delete(record.threadId);
      total -= record.messages.length;
      state.evicted += 1;
      void deleteRecord(owner, record.threadId).catch(() => undefined);
    }
  }
}

async function hydrate(state: OwnerState, owner: string | null): Promise<void> {
  if (state.hydrating) return state.hydrating;
  state.hydrating = (async () => {
    const rows = await readRecords(owner);
    if (rows === null) {
      state.warning =
        "IndexedDB is unavailable — this archive is bounded but only lasts for this browser session.";
    } else {
      const valid = rows.filter(isValidRecord);
      const unreadable = rows.length - valid.length;
      state.records = new Map(
        valid
          .sort((a, b) => b.touchedAt - a.touchedAt)
          .map((record) => [record.threadId, record] as const),
      );
      if (unreadable > 0) {
        // Unreadable records are never deleted or rewritten: they stay on disk
        // exactly as found so a later repair can still read them. The operator
        // is told instead of the archive quietly looking smaller than it was.
        state.warning = `Local archive: ${unreadable} unreadable record${unreadable === 1 ? "" : "s"} kept on disk, ${valid.length} recovered.`;
      }
      enforceLimits(state, owner);
    }
    state.hydrated = true;
  })();
  try {
    await state.hydrating;
  } finally {
    state.hydrating = null;
  }
}

function normalizeMessage(message: ChatMessage): ChatMessage {
  let content = "";
  if (typeof message.content === "string") content = message.content;
  else if (message.content !== undefined && message.content !== null) {
    try {
      content = JSON.stringify(message.content) ?? String(message.content);
    } catch {
      content = String(message.content);
    }
  }
  return { ...message, content };
}

function messageTime(message: ChatMessage): number {
  const value = Date.parse(message.createdAt || "");
  return Number.isFinite(value) ? value : 0;
}

function mergeThreadFields(local: Thread, incoming: Thread): Thread {
  const merged: Thread = { ...local };
  for (const [key, value] of Object.entries(incoming)) {
    if (value === undefined || value === "") continue;
    (merged as unknown as Record<string, unknown>)[key] = value;
  }
  merged.thread_id = incoming.thread_id;
  return merged;
}

function mergeMessageFields(existing: ChatMessage, incoming: ChatMessage): ChatMessage {
  const merged: ChatMessage = { ...existing };
  for (const [key, value] of Object.entries(incoming)) {
    if (value !== undefined) (merged as unknown as Record<string, unknown>)[key] = value;
  }
  return normalizeMessage(merged);
}

function mergeMessages(existing: ChatMessage[], incoming: ChatMessage[]): ChatMessage[] {
  const merged = existing.map(normalizeMessage);
  const used = new Set<number>();

  for (const raw of incoming) {
    const message = normalizeMessage(raw);
    const exactIndex = merged.findIndex(
      (candidate) =>
        candidate.id === message.id ||
        (typeof candidate.sequence === "number" &&
          typeof message.sequence === "number" &&
          candidate.sequence === message.sequence),
    );
    if (exactIndex >= 0) {
      const existingMessage = merged[exactIndex];
      if (existingMessage) merged[exactIndex] = mergeMessageFields(existingMessage, message);
      continue;
    }

    let matchingIndex = -1;
    for (let index = merged.length - 1; index >= 0; index -= 1) {
      if (used.has(index)) continue;
      const candidate = merged[index];
      if (!candidate) continue;
      if (typeof candidate.sequence === "number" && typeof message.sequence === "number") continue;
      if (candidate.role !== message.role || candidate.content !== message.content) continue;
      if (
        typeof candidate.runId === "string" &&
        typeof message.runId === "string" &&
        candidate.runId === message.runId
      ) {
        matchingIndex = index;
        break;
      }
      const delta = Math.abs(messageTime(candidate) - messageTime(message));
      if (delta <= 120_000) {
        matchingIndex = index;
        break;
      }
    }

    if (matchingIndex >= 0) {
      used.add(matchingIndex);
      const matched = merged[matchingIndex];
      if (matched) merged[matchingIndex] = mergeMessageFields(matched, message);
    } else {
      merged.push(message);
    }
  }

  return merged.sort((a, b) => {
    const seqA = typeof a.sequence === "number" ? a.sequence : null;
    const seqB = typeof b.sequence === "number" ? b.sequence : null;
    if (seqA !== null && seqB !== null && seqA !== seqB) return seqA - seqB;
    const tA = messageTime(a);
    const tB = messageTime(b);
    if (tA !== tB) return tA - tB;
    return a.id.localeCompare(b.id);
  });
}

function recordFor(state: OwnerState, threadId: string): ArchiveRecord {
  let record = state.records.get(threadId);
  if (!record) {
    const thread = { thread_id: threadId } as Thread;
    record = {
      threadId,
      thread,
      messages: [],
      meta: { botName: null, goal: null },
      touchedAt: Date.now(),
    };
    state.records.set(threadId, record);
  }
  return record;
}

async function save(state: OwnerState, owner: string | null, record: ArchiveRecord): Promise<void> {
  record.touchedAt = Date.now();
  enforceLimits(state, owner);
  if (!state.records.has(record.threadId)) return;
  try {
    const persisted = await putRecord(owner, record);
    if (!persisted) {
      state.warning =
        "IndexedDB is unavailable — this archive is bounded but only lasts for this browser session.";
    }
  } catch (error) {
    state.failedWrites += 1;
    state.warning = `Local archive write failed: ${error instanceof Error ? error.message : String(error)}`;
    throw error;
  }
}

export async function loadStore(): Promise<StoreShape> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  // Expiry is a fact about time, not about writes: enforce it on every read so
  // an old record is never presented after the tab has been open for hours.
  enforceLimits(state, owner);
  const records = Array.from(state.records.values()).sort(
    (a, b) => Date.parse(b.thread.updated_at || "") - Date.parse(a.thread.updated_at || ""),
  );
  return {
    version: 1,
    threads: records.map((record) => record.thread),
    messages: Object.fromEntries(
      records.map((record) => [record.threadId, record.messages.slice()]),
    ),
    meta: Object.fromEntries(records.map((record) => [record.threadId, { ...record.meta }])),
    ...(state.warning ? { warning: state.warning } : {}),
  };
}

export async function upsertLocalThread(thread: Thread): Promise<void> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const record = recordFor(state, thread.thread_id);
  record.thread = mergeThreadFields(record.thread, thread);
  await save(state, owner, record);
}

export async function remapThreadId(oldId: string, next: Thread): Promise<ThreadMeta | null> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const current = state.records.get(oldId);
  state.records.delete(oldId);
  await deleteRecord(owner, oldId).catch(() => undefined);
  const target = recordFor(state, next.thread_id);
  target.thread = { ...current?.thread, ...next } as Thread;
  target.messages = mergeMessages(target.messages, current?.messages ?? []);
  target.meta = current?.meta ?? target.meta;
  await save(state, owner, target);
  return current?.meta ?? null;
}

export async function appendLocalMessages(
  threadId: string,
  messages: ChatMessage[],
): Promise<void> {
  if (messages.length === 0) return;
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const record = recordFor(state, threadId);
  record.messages = mergeMessages(record.messages, messages).slice(-limits.maxMessagesPerThread);
  record.thread = { ...record.thread, updated_at: new Date().toISOString() };
  await save(state, owner, record);
}

export async function setLocalMessages(threadId: string, messages: ChatMessage[]): Promise<void> {
  await appendLocalMessages(threadId, messages);
}

export async function updateLocalMessage(
  threadId: string,
  messageId: string,
  patch: Partial<ChatMessage>,
): Promise<void> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const record = state.records.get(threadId);
  if (!record) return;
  record.messages = record.messages.map((message) =>
    message.id === messageId ? normalizeMessage({ ...message, ...patch }) : message,
  );
  await save(state, owner, record);
}

export async function removeLocalThread(threadId: string): Promise<void> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  state.records.delete(threadId);
  await deleteRecord(owner, threadId).catch(() => undefined);
}

export async function setThreadMeta(threadId: string, patch: Partial<ThreadMeta>): Promise<void> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const record = recordFor(state, threadId);
  const current = record.meta;
  record.meta = {
    ...current,
    botName: patch.botName !== undefined ? patch.botName : (current.botName ?? null),
    goal: patch.goal !== undefined ? patch.goal : (current.goal ?? null),
    ...(patch.archivedUpdatedAt !== undefined
      ? { archivedUpdatedAt: patch.archivedUpdatedAt }
      : {}),
    ...(patch.archivedCount !== undefined ? { archivedCount: patch.archivedCount } : {}),
  };
  await save(state, owner, record);
}

/** What the background archiver has already copied for a server revision. */
export async function archiveMarker(
  threadId: string,
): Promise<{ updatedAt: string | null; count: number } | null> {
  const store = await loadStore();
  const meta = store.meta[threadId];
  if (!meta?.archivedUpdatedAt) return null;
  return { updatedAt: meta.archivedUpdatedAt, count: meta.archivedCount ?? 0 };
}

/** Record a successful archive pass so later loads do not re-copy every thread. */
export async function markThreadArchived(
  threadId: string,
  updatedAt: string,
  count: number,
): Promise<void> {
  await setThreadMeta(threadId, { archivedUpdatedAt: updatedAt, archivedCount: count });
}

export async function clearLocalStore(): Promise<void> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  state.records.clear();
  state.evicted = 0;
  state.expired = 0;
  state.failedWrites = 0;
  await clearRecords(owner).catch((error) => {
    state.warning = `Local archive could not be cleared: ${error instanceof Error ? error.message : String(error)}`;
  });
}

export interface SearchHit {
  thread_id: string;
  title: string;
  snippet: string;
  messageId: string;
}

/** Full-text search across every session-cached message. */
export async function searchLocalMessages(query: string, limit = 15): Promise<SearchHit[]> {
  const q = query.trim().toLowerCase();
  if (q.length < 2) return [];
  const store = await loadStore();
  const hits: SearchHit[] = [];
  for (const thread of store.threads) {
    const messages = store.messages[thread.thread_id] ?? [];
    for (let index = messages.length - 1; index >= 0; index -= 1) {
      const message = messages[index];
      if (!message) continue;
      const content = typeof message.content === "string" ? message.content : "";
      const matchIndex = content.toLowerCase().indexOf(q);
      if (matchIndex < 0) continue;
      const start = Math.max(0, matchIndex - 40);
      hits.push({
        thread_id: thread.thread_id,
        title: thread.title,
        snippet: (start > 0 ? "…" : "") + content.slice(start, matchIndex + 80).replace(/\n/g, " "),
        messageId: message.id,
      });
      if (hits.length >= limit) return hits;
      break;
    }
  }
  return hits;
}

/** Bounded archive statistics, including eviction counts and the active backend. */
export async function historyArchiveStats(): Promise<{
  threads: number;
  messages: number;
  kb: number;
  evicted: number;
  expired: number;
  failedWrites: number;
  backend: "indexeddb" | "memory";
  limits: HistoryArchiveLimits;
}> {
  const owner = historyOwner;
  const state = getOwnerState(owner);
  await hydrate(state, owner);
  const store = await loadStore();
  const messages = Object.values(store.messages).reduce((count, list) => count + list.length, 0);
  let bytes = 0;
  try {
    bytes = new TextEncoder().encode(JSON.stringify(store)).byteLength;
  } catch {
    bytes = 0;
  }
  const db = await openDatabase(owner);
  return {
    threads: store.threads.length,
    messages,
    kb: Math.ceil(bytes / 1024),
    evicted: state.evicted,
    expired: state.expired,
    failedWrites: state.failedWrites,
    backend: db ? "indexeddb" : "memory",
    limits: { ...limits },
  };
}

export async function storageInfo(): Promise<{ threads: number; messages: number; kb: number }> {
  const stats = await historyArchiveStats();
  return { threads: stats.threads, messages: stats.messages, kb: stats.kb };
}

export async function exportStoreJson(): Promise<string> {
  const store = await loadStore();
  return JSON.stringify(
    { app: "alpha-chat-history", ...store, exportedAt: new Date().toISOString() },
    null,
    2,
  );
}

/** Merge an exported file into the session store. Returns real import counts. */
export async function importStoreJson(
  text: string,
): Promise<{ threads: number; messages: number }> {
  const parsed = JSON.parse(text) as Partial<StoreShape>;
  if (!parsed || !Array.isArray(parsed.threads)) {
    throw new Error("That file is not a valid chat history export.");
  }

  let threadCount = 0;
  let messageCount = 0;
  const current = await loadStore();
  const incomingThreads = parsed.threads.filter((thread): thread is Thread =>
    Boolean(thread && typeof thread.thread_id === "string"),
  );
  for (const thread of incomingThreads) {
    if (current.threads.some((known) => known.thread_id === thread.thread_id)) continue;
    await upsertLocalThread(thread);
    threadCount += 1;
  }

  for (const [threadId, messages] of Object.entries(
    (parsed.messages ?? {}) as Record<string, ChatMessage[]>,
  )) {
    if (!Array.isArray(messages)) continue;
    const knownIds = new Set((current.messages[threadId] ?? []).map((message) => message.id));
    const fresh = messages.filter((message): message is ChatMessage =>
      Boolean(message && typeof message.id === "string" && !knownIds.has(message.id)),
    );
    if (fresh.length === 0) continue;
    await setLocalMessages(threadId, fresh);
    messageCount += fresh.length;
  }

  for (const [threadId, value] of Object.entries(
    (parsed.meta ?? {}) as Record<string, ThreadMeta>,
  )) {
    if (current.meta[threadId] || !value || typeof value !== "object") continue;
    await setThreadMeta(threadId, {
      botName: typeof value.botName === "string" ? value.botName : null,
      goal: typeof value.goal === "string" ? value.goal : null,
    });
  }
  return { threads: threadCount, messages: messageCount };
}
