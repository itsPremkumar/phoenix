/**
 * SurrealDB-backed operator preferences, read cursors, souls, prompt history,
 * and unified skill document clients.
 *
 * Preference and soul reads are **tri-state**: a successful empty read, a
 * successful stored value, and a failed read are different facts. Callers must
 * not turn the third into the first — a backend 500 is not proof that the
 * operator never chose a theme or wrote a soul.
 */

import { errMsg, get, send } from "./http";

/**
 * The minimal `Storage` surface the server-backed preference adapters need.
 * Declared here because this module owns preference persistence; the composer
 * preference modules re-export it instead of defining their own copies.
 */
export type StorageLike = Pick<Storage, "getItem" | "setItem" | "removeItem">;

interface PreferenceRecord<T = Record<string, unknown>> {
  owner_id: string;
  namespace: string;
  payload: T;
}

export interface ReadCursorRecord {
  owner_id: string;
  channel: string;
  scope_id: string;
  seen_at: string;
}

interface SoulDocRecord {
  owner_id: string;
  kind: "soul" | "user";
  scope_id: string;
  body_md: string;
  version: number;
}

/** `ok: false` carries the backend's own reason; it never means "no value". */
export type PreferenceRead<T> = { ok: true; value: T | null } | { ok: false; reason: string };

const PREFERENCE_READ_FAILED_EVENT = "phoenix:preference-read-failed";
const PREFERENCE_WRITE_FAILED_EVENT = "phoenix:preference-write-failed";

/** Publish one preference event when the browser surface is available. */
function dispatchPreferenceEvent<T>(eventName: string, detail: T): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(new CustomEvent(eventName, { detail }));
}

/** Keep failed preference writes honest when an error has no message. */
function preferenceWriteFailureReason(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error) || "the Gateway refused the write";
}

/** Publish the shared failure reason together with a preference's rollback details. */
export function reportPreferenceWriteFailure<TDetails extends object>(
  eventName: string,
  error: unknown,
  details: TDetails,
): void {
  dispatchPreferenceEvent(eventName, {
    ...details,
    reason: preferenceWriteFailureReason(error),
  });
}

function reportFailure(
  kind: typeof PREFERENCE_READ_FAILED_EVENT | typeof PREFERENCE_WRITE_FAILED_EVENT,
  namespace: string,
  reason: string,
): void {
  dispatchPreferenceEvent(kind, { namespace, reason });
}

async function readRecord<T>(
  path: string,
  namespace: string,
  event: string,
): Promise<PreferenceRead<T>> {
  try {
    const res = await get<{ ok: boolean; data?: T }>(path);
    return { ok: true, value: res.data ?? null };
  } catch (error) {
    const reason = errMsg(error);
    reportFailure(event as typeof PREFERENCE_READ_FAILED_EVENT, namespace, reason);
    return { ok: false, reason };
  }
}

/**
 * The host returns the stored record (`{ owner_id, namespace, payload }`) as
 * `data`, but every caller wants the fields inside `payload`. Recognize exactly
 * that envelope so a plain payload (an older server, or a value that merely
 * happens to be an object) still passes through unchanged.
 */
function isStoredPreference<T>(value: unknown): value is PreferenceRecord<T> {
  if (typeof value !== "object" || value === null) return false;
  const record = value as Record<string, unknown>;
  return (
    typeof record["owner_id"] === "string" &&
    typeof record["namespace"] === "string" &&
    "payload" in record
  );
}

/**
 * The host's wrapper for a payload that is not a JSON object.
 *
 * `put_preference` stores an object payload verbatim but wraps everything else
 * as `{ "value": payload }`, so a scalar, an array or `null` written through
 * this client came back as an object and no longer matched its own type. The
 * check mirrors the host rule exactly: a single `value` key whose content is
 * not an object (arrays included). A real object payload can never match it,
 * because the host never wraps objects.
 */
function isWrappedPayload<T>(value: unknown): value is { value: T } {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const record = value as Record<string, unknown>;
  const keys = Object.keys(record);
  if (keys.length !== 1 || keys[0] !== "value") return false;
  const inner = record["value"];
  return inner === null || typeof inner !== "object" || Array.isArray(inner);
}

/** Unwrap the stored envelope and the host's non-object wrapper; anything else keeps its own shape. */
function preferenceValue<T>(value: T | null | undefined): T | null {
  const body = isStoredPreference<T>(value) ? value.payload : value;
  if (isWrappedPayload<T>(body)) return body.value;
  return body ?? null;
}

/** Tri-state preference read. `value: null` means the server answered "unset". */
export async function readServerPreference<T = Record<string, unknown>>(
  namespace: string,
): Promise<PreferenceRead<T>> {
  const result = await readRecord<T>(
    `/preferences/${encodeURIComponent(namespace)}`,
    namespace,
    PREFERENCE_READ_FAILED_EVENT,
  );
  if (!result.ok) return result;
  return { ok: true, value: preferenceValue(result.value) };
}

/** Tri-state soul read, with the same distinction between unset and failed. */
export async function readSoulDoc(
  kind: "soul" | "user",
  scopeId = "default",
): Promise<PreferenceRead<SoulDocRecord>> {
  return readRecord<SoulDocRecord>(
    `/souls/${encodeURIComponent(kind)}/${encodeURIComponent(scopeId)}`,
    `soul.${kind}.${scopeId}`,
    PREFERENCE_READ_FAILED_EVENT,
  );
}

/**
 * Compatibility wrapper for callers that only need the value. On failure it
 * returns `null` BUT also publishes the reason, so a surface that cares can
 * show it instead of presenting a default as if the server chose it.
 */

/** Compatibility wrapper for the soul document; see `readSoulDoc`. */

/**
 * Awaitable write. Callers that optimistically changed UI state must roll it
 * back when this rejects; the event is a fallback for callers that cannot.
 */
export async function writeServerPreference<T = Record<string, unknown>>(
  namespace: string,
  payload: T,
  rollback?: () => void,
): Promise<void> {
  try {
    await send(`/preferences/${encodeURIComponent(namespace)}`, "PUT", { payload });
  } catch (error) {
    rollback?.();
    reportFailure(PREFERENCE_WRITE_FAILED_EVENT, namespace, errMsg(error));
    throw error;
  }
}

export async function listReadCursors(channel: string): Promise<ReadCursorRecord[]> {
  const res = await get<{ ok: boolean; data?: ReadCursorRecord[] }>(
    `/cursors/${encodeURIComponent(channel)}`,
  );
  return res.data ?? [];
}

export async function saveReadCursor(
  channel: string,
  scopeId: string,
  seenAt: string,
): Promise<void> {
  await send(`/cursors/${encodeURIComponent(channel)}/${encodeURIComponent(scopeId)}`, "PUT", {
    seen_at: seenAt,
  });
}
