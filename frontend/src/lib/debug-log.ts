/**
 * Bounded, redacted, in-memory debug log for the browser UI.
 *
 * Entries are capped at {@link DEBUG_LOG_CAPACITY} (oldest dropped first), so
 * a noisy failure loop cannot grow memory without bound. Nothing here is sent
 * anywhere: the log only lives in this page and is shown by the optional
 * DebugPanel.
 *
 * Redaction is by construction, not by caller discipline:
 *   - object fields whose names look like prompts, tokens, passwords, API
 *     keys, auth headers or cookies are replaced wholesale;
 *   - `Error` values contribute only `name` + `message` (never a stack);
 *   - strings are scrubbed for bearer/basic credentials, `key=value`
 *     secrets, known token shapes, and URLs (scheme + host + path only —
 *     userinfo, query and fragment are dropped);
 *   - every message and data string is truncated.
 *
 * Callers should still only pass summaries (method, status, lengths, ids) —
 * never prompt text, tokens, auth headers or credentialed URLs.
 */

export type DebugLevel = "info" | "warn" | "error";

export interface DebugEntry {
  /** Monotonic sequence number, unique per log instance; stable React list key. */
  id: number;
  level: DebugLevel;
  message: string;
  /** Epoch milliseconds when the entry was recorded. */
  timestamp: number;
  /** Sanitised, stringified detail, when the caller supplied any. */
  data?: string;
}

export interface DebugLog {
  info(message: unknown, ...data: unknown[]): void;
  warn(message: unknown, ...data: unknown[]): void;
  error(message: unknown, ...data: unknown[]): void;
  /** Newest-first copy of the retained entries, optionally capped at `limit`. */
  recent(limit?: number): DebugEntry[];
  /** Listener fires synchronously per entry; returns an unsubscribe function. */
  subscribe(listener: (entry: DebugEntry) => void): () => void;
  clear(): void;
}

/** Maximum entries retained by the shared {@link debugLog} ring buffer. */
export const DEBUG_LOG_CAPACITY = 200;
/** Alias kept for callers that prefer the longer name. */
export const MAX_DEBUG_ENTRIES = DEBUG_LOG_CAPACITY;

const MAX_MESSAGE_LENGTH = 1024;
const MAX_STRING_LEAF_LENGTH = 512;
const MAX_DEPTH = 4;
const MAX_ITEMS = 50;

/* ── Redaction ────────────────────────────────────────────────────────────*/

function truncate(text: string, limit: number): string {
  return text.length > limit ? `${text.slice(0, limit)}…[truncated]` : text;
}

function safeUrlText(raw: string): string {
  try {
    const url = new URL(raw);
    // Origin excludes userinfo; pathname excludes query and fragment.
    return `${url.origin}${url.pathname}`;
  } catch {
    return raw
      .replace(/^(https?:\/\/)[^@\s/]*@/, "$1")
      .split(/[?#]/)[0] ?? raw;
  }
}

const SENSITIVE_ASSIGNMENT =
  /(["']?(?:api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|client[_-]?secret|private[_-]?key|prompt|token|secret|password|passwd|pwd|authorization|cookie|set-cookie)["']?\s*[:=]\s*)("[^"]*"|'[^']*'|[^\s"',;&}]+)/gi;

function redactText(text: string): string {
  let out = text;
  // URLs first: keep scheme/host/path, drop credentials, query and fragment.
  out = out.replace(/https?:\/\/[^\s"'<>)\]]+/gi, (match) => safeUrlText(match));
  // Authorization schemes.
  out = out.replace(/\b(bearer|basic)\s+[A-Za-z0-9._\-~+/]+=*/gi, "$1 [redacted]");
  // `key=value` / `"key": "value"` secrets.
  out = out.replace(SENSITIVE_ASSIGNMENT, "$1[redacted]");
  // Known token shapes.
  out = out
    .replace(/\bsk-[A-Za-z0-9_-]{8,}\b/g, "[redacted]")
    .replace(/\b(?:gh[pousr]_[A-Za-z0-9_]{8,}|github_pat_[A-Za-z0-9_]{8,})\b/g, "[redacted]")
    .replace(/\bAKIA[0-9A-Z]{12,}\b/g, "[redacted]")
    .replace(/\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\b/g, "[redacted]");
  return out;
}

function isSensitiveKey(key: string): boolean {
  const lowered = key.toLowerCase();
  if (
    /password|passwd|secret|token|credential|cookie|authorization|api[_-]?key|access[_-]?key|private[_-]?key/.test(
      lowered,
    )
  ) {
    return true;
  }
  const parts = key
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .toLowerCase()
    .split(/[^a-z]+/)
    .filter(Boolean);
  if (parts.some((part) => part === "prompt" || part === "auth" || part === "pwd")) return true;
  return parts.includes("api") && parts.includes("key");
}

function sanitiseString(value: string): string {
  return truncate(redactText(value), MAX_STRING_LEAF_LENGTH);
}

function sanitiseValue(value: unknown, depth: number, seen: WeakSet<object>): unknown {
  if (depth > MAX_DEPTH) return "[truncated]";
  if (value === null || value === undefined) return value;
  if (typeof value === "string") return sanitiseString(value);
  if (typeof value === "number" || typeof value === "boolean" || typeof value === "bigint") return value;
  if (typeof value === "symbol") return value.toString();
  if (typeof value === "function") return `[Function ${(value as { name?: string }).name || "anonymous"}]`;
  if (value instanceof Error) {
    // Name + message only: stacks and causes can carry arbitrary content.
    return truncate(redactText(`${value.name || "Error"}: ${value.message}`), MAX_STRING_LEAF_LENGTH);
  }
  if (value instanceof Date) return value.toISOString();
  if (typeof URL !== "undefined" && value instanceof URL) return safeUrlText(value.href);
  if (Array.isArray(value)) {
    if (seen.has(value)) return "[circular]";
    seen.add(value);
    const out = value.slice(0, MAX_ITEMS).map((item) => sanitiseValue(item, depth + 1, seen));
    seen.delete(value);
    return out;
  }
  if (typeof value === "object") {
    if (seen.has(value)) return "[circular]";
    seen.add(value);
    const out: Record<string, unknown> = {};
    for (const [key, entryValue] of Object.entries(value).slice(0, MAX_ITEMS)) {
      out[key] = isSensitiveKey(key) ? "[redacted]" : sanitiseValue(entryValue, depth + 1, seen);
    }
    seen.delete(value);
    return out;
  }
  return String(value);
}

/** Sanitised one-line stringification used for messages and entry data. */
function stringifyForDebug(value: unknown): string {
  try {
    if (value instanceof Error) {
      return truncate(redactText(`${value.name || "Error"}: ${value.message}`), MAX_MESSAGE_LENGTH);
    }
    if (typeof value === "string") return truncate(redactText(value), MAX_MESSAGE_LENGTH);
    if (value === null) return "null";
    if (value === undefined) return "undefined";
    if (typeof value === "number" || typeof value === "boolean" || typeof value === "bigint") {
      return String(value);
    }
    if (typeof value === "symbol") return value.toString();
    if (typeof value === "function") return `[Function ${(value as { name?: string }).name || "anonymous"}]`;
    if (value instanceof Date) return value.toISOString();
    if (typeof URL !== "undefined" && value instanceof URL) return truncate(safeUrlText(value.href), MAX_MESSAGE_LENGTH);
    const json = JSON.stringify(sanitiseValue(value, 0, new WeakSet<object>()));
    return truncate(redactText(json ?? String(value)), MAX_MESSAGE_LENGTH);
  } catch {
    return "[unserializable]";
  }
}

/* ── The log itself ───────────────────────────────────────────────────────*/

export function createDebugLog(capacity: number = DEBUG_LOG_CAPACITY): DebugLog {
  const cap = Number.isFinite(capacity) && capacity > 0 ? Math.floor(capacity) : DEBUG_LOG_CAPACITY;
  const entries: DebugEntry[] = [];
  let nextId = 0;
  const listeners = new Set<(entry: DebugEntry) => void>();

  const record = (level: DebugLevel, message: unknown, data: unknown[]): void => {
    const entry: DebugEntry = {
      id: nextId++,
      level,
      message: stringifyForDebug(message),
      timestamp: Date.now(),
    };
    if (data.length === 1 && data[0] !== undefined) {
      entry.data = stringifyForDebug(data[0]);
    } else if (data.length > 1) {
      entry.data = stringifyForDebug(data);
    }
    entries.push(entry);
    if (entries.length > cap) entries.splice(0, entries.length - cap);
    // Snapshot: a listener may unsubscribe while being called.
    for (const listener of Array.from(listeners)) {
      try {
        listener({ ...entry });
      } catch {
        // A broken listener must never break the code path being debugged.
      }
    }
  };

  return {
    info: (message, ...data) => record("info", message, data),
    warn: (message, ...data) => record("warn", message, data),
    error: (message, ...data) => record("error", message, data),
    recent: (limit?: number) => {
      const newestFirst = [...entries].reverse();
      if (limit === undefined || !Number.isFinite(limit)) return newestFirst.map((e) => ({ ...e }));
      const count = Math.floor(limit);
      if (count <= 0) return [];
      return newestFirst.slice(0, count).map((e) => ({ ...e }));
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    clear: () => {
      entries.length = 0;
    },
  };
}

/** The shared application log. Bounded at {@link DEBUG_LOG_CAPACITY} entries. */
export const debugLog: DebugLog = createDebugLog();

/* ── Global browser error capture ─────────────────────────────────────────*/

export interface DebugLogTarget {
  addEventListener?: (type: string, listener: (event: never) => void) => void;
  removeEventListener?: (type: string, listener: (event: never) => void) => void;
}

interface ErrorEventLike {
  message?: unknown;
  error?: unknown;
  lineno?: unknown;
  colno?: unknown;
}

interface RejectionEventLike {
  reason?: unknown;
}

const installedByTarget = new WeakMap<object, () => void>();

/**
 * Install `error` (the `window.onerror` equivalent) and
 * `unhandledrejection` capture on `target`, recording into `log`.
 * Idempotent per target. Returns an uninstall function.
 * Only the error message / rejection reason summary is recorded — never a
 * filename or URL, so no credentialed URL can enter the log.
 */
export function installDebugLog(
  target: DebugLogTarget = globalThis as unknown as DebugLogTarget,
  log: DebugLog = debugLog,
): () => void {
  if (!target || typeof target.addEventListener !== "function") return () => {};
  const existing = installedByTarget.get(target);
  if (existing) return existing;

  const onError = (event: ErrorEventLike) => {
    const hasLine = typeof event?.lineno === "number" && event.lineno > 0;
    const where = hasLine
      ? ` (line ${event.lineno}${typeof event.colno === "number" && event.colno > 0 ? `:${event.colno}` : ""})`
      : "";
    let detail = "Unknown error";
    if (event?.error !== undefined && event?.error !== null) detail = stringifyForDebug(event.error);
    else if (typeof event?.message === "string" && event.message) detail = event.message;
    log.error(`Uncaught error${where}: ${detail}`);
  };
  const onUnhandledRejection = (event: RejectionEventLike) => {
    log.error("Unhandled rejection", event?.reason);
  };

  target.addEventListener("error", onError as (event: never) => void);
  target.addEventListener("unhandledrejection", onUnhandledRejection as (event: never) => void);

  const uninstall = () => {
    try {
      target.removeEventListener?.("error", onError as (event: never) => void);
      target.removeEventListener?.("unhandledrejection", onUnhandledRejection as (event: never) => void);
    } finally {
      installedByTarget.delete(target);
    }
  };
  installedByTarget.set(target, uninstall);
  return uninstall;
}

export const installGlobalDebugHandlers = installDebugLog;

if (typeof window !== "undefined" && typeof window.addEventListener === "function") {
  installDebugLog(window as unknown as DebugLogTarget);
}

export default debugLog;
