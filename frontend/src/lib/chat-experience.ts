/**
 * Chat-experience helpers shared by the chat shell, the roster and the
 * inspector.
 *
 * Every function here is pure (or takes its storage as an argument) so the
 * behaviour that used to live inline in a 5k-line component is testable
 * without a browser. The components keep the wiring; this module owns the
 * decisions.
 */

// ---------------------------------------------------------------------------
// Inspector tab state, including its URL parameter
// ---------------------------------------------------------------------------

/** The query parameter that remembers which inspector tab is open. */
export const INSPECTOR_QUERY_PARAM = "inspector";

/**
 * The allowed tab id named by `raw`, or `null`.
 *
 * `allowed` is the inspector's own tab catalog, so an unknown or stale value in
 * a bookmarked URL resolves to "no tab requested" instead of selecting a panel
 * that no longer exists.
 */
export function parseInspectorTab<T extends string>(
  raw: string | null | undefined,
  allowed: readonly T[],
): T | null {
  if (!raw) return null;
  return allowed.find((id) => String(id) === raw) ?? null;
}

/**
 * The tab index an Alt+digit chord selects, or `null`.
 *
 * Only the exact chord counts: Alt+1..N with no Ctrl/Meta/Shift. The composer
 * and the browser keep their own Alt combinations.
 */
export function inspectorShortcutTab(
  event: {
    altKey: boolean;
    ctrlKey: boolean;
    metaKey: boolean;
    shiftKey: boolean;
    key: string;
  },
  count: number,
): number | null {
  if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return null;
  const digit = Number(event.key);
  if (!Number.isInteger(digit) || digit < 1 || digit > count) return null;
  return digit - 1;
}

// ---------------------------------------------------------------------------
// Conversation grouping by age
// ---------------------------------------------------------------------------

export type AgeGroupId = "today" | "yesterday" | "earlier";

export interface AgeGroup<T> {
  id: AgeGroupId;
  label: string;
  items: T[];
}

const AGE_LABELS: Record<AgeGroupId, string> = {
  today: "Today",
  yesterday: "Yesterday",
  earlier: "Earlier",
};

/** Local midnight of the day `ms` falls in. */
function startOfDay(ms: number): number {
  const date = new Date(ms);
  date.setHours(0, 0, 0, 0);
  return date.getTime();
}

/** The row's own timestamp, or `null` when it has none it can parse. */
function threadTimestamp(thread: {
  updated_at?: string | undefined;
  created_at?: string | undefined;
}): number | null {
  const raw = thread.updated_at || thread.created_at;
  if (!raw) return null;
  const parsed = Date.parse(raw);
  return Number.isFinite(parsed) ? parsed : null;
}

/**
 * Conversations bucketed into Today / Yesterday / Earlier.
 *
 * Rows keep the order they arrived in, and an unparseable or absent timestamp
 * lands in "Earlier" rather than "Today": a missing date is not evidence the
 * conversation happened now. Empty groups are omitted so the caller can render
 * a sticky heading per returned group without filtering again.
 */
export function groupThreadsByAge<
  T extends { updated_at?: string | undefined; created_at?: string | undefined },
>(threads: readonly T[], now: number | Date = Date.now()): AgeGroup<T>[] {
  const nowMs = now instanceof Date ? now.getTime() : now;
  const today = startOfDay(nowMs);
  const yesterdayDate = new Date(today);
  yesterdayDate.setDate(yesterdayDate.getDate() - 1);
  const yesterday = yesterdayDate.getTime();
  const buckets: Record<AgeGroupId, T[]> = {
    today: [],
    yesterday: [],
    earlier: [],
  };
  for (const thread of threads) {
    const at = threadTimestamp(thread);
    const id: AgeGroupId =
      at === null ? "earlier" : at >= today ? "today" : at >= yesterday ? "yesterday" : "earlier";
    buckets[id].push(thread);
  }
  return (["today", "yesterday", "earlier"] as const)
    .filter((id) => buckets[id].length > 0)
    .map((id) => ({ id, label: AGE_LABELS[id], items: buckets[id] }));
}

// ---------------------------------------------------------------------------
// Roster filters and pins
// ---------------------------------------------------------------------------

export type RosterFilter = "all" | "pinned" | "projects";

/** The storage key the pinned conversations live under. */
export const PINNED_THREADS_KEY = "phoenix.roster.pinnedThreads";

export interface ReadableStorage {
  getItem(key: string): string | null;
}

export interface WritableStorage extends ReadableStorage {
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** Narrow a list to the roster filter. `all` returns the same array. */
export function filterRosterThreads<
  T extends { thread_id: string; projectId?: string | null | undefined },
>(threads: T[], mode: RosterFilter, pinned: readonly string[]): T[] {
  if (mode === "pinned") {
    const wanted = new Set(pinned);
    return threads.filter((thread) => wanted.has(thread.thread_id));
  }
  if (mode === "projects") return threads.filter((thread) => Boolean(thread.projectId));
  return threads;
}

/** Add or remove one pin, preserving the order of the rest. */
export function togglePinnedThread(pinned: readonly string[], id: string): string[] {
  return pinned.includes(id)
    ? pinned.filter((candidate) => candidate !== id)
    : [...pinned, id];
}

/** Pins stored by an earlier session. A corrupt entry reads as "none". */
export function readPinnedThreads(
  storage: ReadableStorage | null | undefined,
): string[] {
  if (!storage) return [];
  try {
    const raw = storage.getItem(PINNED_THREADS_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (id): id is string => typeof id === "string" && id.length > 0,
    );
  } catch {
    return [];
  }
}

/** Persist pins; `false` means this browser refused the write. */
export function writePinnedThreads(
  storage: WritableStorage | null | undefined,
  pinned: readonly string[],
): boolean {
  if (!storage) return false;
  try {
    storage.setItem(PINNED_THREADS_KEY, JSON.stringify(pinned));
    return true;
  } catch {
    return false;
  }
}

// ---------------------------------------------------------------------------
// Per-conversation composer drafts
// ---------------------------------------------------------------------------

/** Prefix for one conversation's unsent draft. */
export const THREAD_DRAFT_PREFIX = "phoenix.draft.";

/** The storage key for a draft scope (a thread id, or `new`). */
export function threadDraftKey(scope: string): string {
  return `${THREAD_DRAFT_PREFIX}${scope}`;
}

/** The saved draft for `scope`, or `""`. */
export function readThreadDraft(
  storage: ReadableStorage | null | undefined,
  scope: string,
): string {
  if (!storage) return "";
  try {
    return storage.getItem(threadDraftKey(scope)) ?? "";
  } catch {
    return "";
  }
}

/**
 * Save (or, for an empty draft, clear) a conversation's draft.
 * Returns `false` when the browser refused the write.
 */
export function writeThreadDraft(
  storage: WritableStorage | null | undefined,
  scope: string,
  text: string,
): boolean {
  if (!storage) return false;
  const key = threadDraftKey(scope);
  try {
    if (text.length === 0) storage.removeItem(key);
    else storage.setItem(key, text);
    return true;
  } catch {
    return false;
  }
}

/**
 * The browser's local storage, or `null` when it is absent or blocked.
 *
 * Accessing `window.localStorage` itself throws in some privacy modes, so the
 * read is guarded once here instead of at every caller.
 */
export function browserStorage(): WritableStorage | null {
  try {
    if (typeof window === "undefined") return null;
    return window.localStorage;
  } catch {
    return null;
  }
}

// ---------------------------------------------------------------------------
// Grow-on-scroll
// ---------------------------------------------------------------------------

/**
 * The next visible-row count for an incremental list.
 *
 * Clamped to the total, so the sentinel that asks for more can never grow the
 * list past what exists (and a zero total stays zero instead of rendering a
 * phantom row).
 */
export function nextGrowCount(current: number, total: number, step = 6): number {
  if (total <= 0) return 0;
  const increment = Math.max(step, 1);
  return Math.min(Math.max(current, 0) + increment, total);
}

// ---------------------------------------------------------------------------
// The shortcut legend
// ---------------------------------------------------------------------------

export interface ShortcutLegendEntry {
  keys: string;
  action: string;
}

/**
 * Every keyboard shortcut the chat surface honours, in one place.
 *
 * The legend dialog renders this list and the handlers read the same
 * constants, so a shortcut cannot be documented after it stops working (or
 * work without ever being documented).
 */
export const CHAT_SHORTCUTS: readonly ShortcutLegendEntry[] = [
  { keys: "Ctrl+K", action: "Open the command palette" },
  { keys: "Ctrl+I", action: "Toggle the inspector" },
  { keys: "Ctrl+N", action: "Start a new conversation" },
  { keys: "Alt+1…5", action: "Switch inspector tab" },
  { keys: "Ctrl+F", action: "Search this conversation" },
  { keys: "/", action: "Open slash commands" },
  { keys: "@", action: "Tag an agent" },
  { keys: "Enter", action: "Send" },
  { keys: "Shift+Enter", action: "New line" },
  { keys: "Esc", action: "Close the open surface" },
  { keys: "?", action: "Show this shortcut legend" },
];
