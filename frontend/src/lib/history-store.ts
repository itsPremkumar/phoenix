import { ChatMessage, Thread } from "@/types/chat";
import { HISTORY_STORAGE_KEY } from "@/lib/generated/protocol";

/**
 * In-memory chat history cache for the current browser session.
 *
 * SurrealDB on the server is the sole durable store for threads and messages;
 * this module keeps an in-memory working copy for optimistic UI updates and
 * merges without writing to `indexedDB` or `localStorage`.
 */

const DB_NAME = HISTORY_STORAGE_KEY;

export interface ThreadMeta {
  botName: string | null;
  goal: string | null;
}

export interface StoreShape {
  version: 1;
  threads: Thread[];
  messages: Record<string, ChatMessage[]>;
  meta: Record<string, ThreadMeta>;
  warning?: string;
}

let historyOwner: string | null = null;
const ownerStores = new Map<string, StoreShape>();

function ownerKey(owner: string | null): string {
  return owner ?? "__default__";
}

function getOwnerStore(): StoreShape {
  const key = ownerKey(historyOwner);
  let store = ownerStores.get(key);
  if (!store) {
    store = { version: 1, threads: [], messages: {}, meta: {} };
    ownerStores.set(key, store);
  }
  return store;
}

/** Separate human account archives without deleting or adopting legacy data. */
export function historyDatabaseName(owner: string | null): string {
  if (owner !== null && !/^[A-Za-z0-9_-]{1,160}$/.test(owner)) throw new Error("Invalid local history owner.");
  return owner === null ? DB_NAME : `${DB_NAME}.${owner}`;
}

/** Set once by the session gate before any private views mount. */
export function setHistoryOwner(owner: string | null): void {
  historyDatabaseName(owner);
  historyOwner = owner;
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
      merged[exactIndex] = mergeMessageFields(merged[exactIndex], message);
      continue;
    }

    let matchingIndex = -1;
    for (let index = merged.length - 1; index >= 0; index -= 1) {
      if (used.has(index)) continue;
      const candidate = merged[index];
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
      merged[matchingIndex] = mergeMessageFields(merged[matchingIndex], message);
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

export async function loadStore(): Promise<StoreShape> {
  const store = getOwnerStore();
  return {
    version: 1,
    threads: [...store.threads].sort((a, b) => Date.parse(b.updated_at || "") - Date.parse(a.updated_at || "")),
    messages: { ...store.messages },
    meta: { ...store.meta },
  };
}

export async function upsertLocalThread(thread: Thread): Promise<void> {
  const store = getOwnerStore();
  const idx = store.threads.findIndex((t) => t.thread_id === thread.thread_id);
  if (idx >= 0) {
    store.threads[idx] = mergeThreadFields(store.threads[idx], thread);
  } else {
    store.threads.unshift(thread);
  }
}

export async function remapThreadId(oldId: string, next: Thread): Promise<ThreadMeta | null> {
  const store = getOwnerStore();
  const idx = store.threads.findIndex((t) => t.thread_id === oldId);
  const currentThread = idx >= 0 ? store.threads[idx] : undefined;
  if (idx >= 0) store.threads.splice(idx, 1);
  const existingNextIdx = store.threads.findIndex((t) => t.thread_id === next.thread_id);
  const merged = { ...(currentThread ?? {}), ...next };
  if (existingNextIdx >= 0) store.threads[existingNextIdx] = merged;
  else store.threads.unshift(merged);

  const currentHistory = store.messages[oldId];
  const targetHistory = store.messages[next.thread_id];
  if (currentHistory || targetHistory) {
    store.messages[next.thread_id] = mergeMessages(targetHistory ?? [], currentHistory ?? []);
    delete store.messages[oldId];
  }

  const currentMeta = store.meta[oldId];
  const targetMeta = store.meta[next.thread_id];
  const nextMeta = currentMeta ?? targetMeta;
  if (nextMeta) {
    store.meta[next.thread_id] = nextMeta;
    delete store.meta[oldId];
  }
  return currentMeta ?? null;
}

export async function appendLocalMessages(threadId: string, messages: ChatMessage[]): Promise<void> {
  if (messages.length === 0) return;
  const store = getOwnerStore();
  store.messages[threadId] = mergeMessages(store.messages[threadId] ?? [], messages);
  const idx = store.threads.findIndex((t) => t.thread_id === threadId);
  if (idx >= 0) {
    store.threads[idx] = { ...store.threads[idx], updated_at: new Date().toISOString() };
  }
}

export async function setLocalMessages(threadId: string, messages: ChatMessage[]): Promise<void> {
  await appendLocalMessages(threadId, messages);
}

export async function updateLocalMessage(threadId: string, messageId: string, patch: Partial<ChatMessage>): Promise<void> {
  const store = getOwnerStore();
  const current = store.messages[threadId];
  if (!current) return;
  store.messages[threadId] = current.map((message) =>
    message.id === messageId ? normalizeMessage({ ...message, ...patch }) : message,
  );
}

export async function removeLocalThread(threadId: string): Promise<void> {
  const store = getOwnerStore();
  store.threads = store.threads.filter((t) => t.thread_id !== threadId);
  delete store.messages[threadId];
  delete store.meta[threadId];
}

export async function setThreadMeta(threadId: string, patch: Partial<ThreadMeta>): Promise<void> {
  const store = getOwnerStore();
  const current = store.meta[threadId];
  store.meta[threadId] = {
    botName: patch.botName !== undefined ? patch.botName : current?.botName ?? null,
    goal: patch.goal !== undefined ? patch.goal : current?.goal ?? null,
  };
}

export async function clearLocalStore(): Promise<void> {
  const store = getOwnerStore();
  store.threads = [];
  store.messages = {};
  store.meta = {};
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

export async function storageInfo(): Promise<{ threads: number; messages: number; kb: number }> {
  const store = await loadStore();
  const messages = Object.values(store.messages).reduce((count, list) => count + list.length, 0);
  let bytes = 0;
  try {
    bytes = new TextEncoder().encode(JSON.stringify(store)).byteLength;
  } catch {
    bytes = 0;
  }
  return { threads: store.threads.length, messages, kb: Math.ceil(bytes / 1024) };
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
export async function importStoreJson(text: string): Promise<{ threads: number; messages: number }> {
  const parsed = JSON.parse(text) as Partial<StoreShape>;
  if (!parsed || !Array.isArray(parsed.threads)) {
    throw new Error("That file is not a valid chat history export.");
  }

  let threadCount = 0;
  let messageCount = 0;
  const current = await loadStore();
  const incomingThreads = parsed.threads.filter(
    (thread): thread is Thread => Boolean(thread && typeof thread.thread_id === "string"),
  );
  for (const thread of incomingThreads) {
    if (current.threads.some((known) => known.thread_id === thread.thread_id)) continue;
    await upsertLocalThread(thread);
    threadCount += 1;
  }

  for (const [threadId, messages] of Object.entries((parsed.messages ?? {}) as Record<string, ChatMessage[]>)) {
    if (!Array.isArray(messages)) continue;
    const knownIds = new Set((current.messages[threadId] ?? []).map((message) => message.id));
    const fresh = messages.filter(
      (message): message is ChatMessage => Boolean(message && typeof message.id === "string" && !knownIds.has(message.id)),
    );
    if (fresh.length === 0) continue;
    await setLocalMessages(threadId, fresh);
    messageCount += fresh.length;
  }

  for (const [threadId, value] of Object.entries((parsed.meta ?? {}) as Record<string, ThreadMeta>)) {
    if (current.meta[threadId] || !value || typeof value !== "object") continue;
    await setThreadMeta(threadId, {
      botName: typeof value.botName === "string" ? value.botName : null,
      goal: typeof value.goal === "string" ? value.goal : null,
    });
  }
  return { threads: threadCount, messages: messageCount };
}
