import { ApiClientError, createApiClient } from "./api-client";

export { GATEWAY_BASE } from "./api-client";

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/**
 * A 401 is an authentication verdict, not a permission verdict. Every client
 * that goes through `req` publishes it so the session gate can revalidate the
 * HttpOnly cookie instead of leaving an expired session looking "live".
 */
export const SESSION_EXPIRED_EVENT = "phoenix:session-expired";

export function notifySessionExpired(reason?: string): void {
  if (typeof window === "undefined") return;
  window.dispatchEvent(
    new CustomEvent(SESSION_EXPIRED_EVENT, { detail: { reason: reason ?? null } }),
  );
}

async function parseBody(res: Response): Promise<unknown> {
  const text = await res.text();
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/** Default ceiling for API calls so a hung backend cannot freeze the UI forever. */
export const DEFAULT_TIMEOUT_MS = 60000;

function timeoutSentence(timeoutMs: number): string {
  return `Request timed out after ${Math.round(timeoutMs / 1000)}s — the server may be busy.`;
}

/**
 * The one transport policy behind `req`/`get`/`send`. Configured instances are
 * cached per timeout so the per-request `__phoenixFetch__` hook is still read
 * at call time by `createApiClient` (never captured at module load), while a
 * repeated default request does not rebuild the client.
 */
const clients = new Map<number, ReturnType<typeof createApiClient>>();

function clientFor(timeoutMs: number): ReturnType<typeof createApiClient> {
  let client = clients.get(timeoutMs);
  if (!client) {
    client = createApiClient({
      timeoutMs,
      errorText: {
        // Sentence, casing and the em dash are a published contract: the UI
        // tells the user the backend may be busy, not that the browser gave up.
        timeout: timeoutSentence(timeoutMs),
        network: "Network error",
      },
      onSessionExpired: () => notifySessionExpired("The backend rejected this browser session."),
    });
    clients.set(timeoutMs, client);
  }
  return client;
}

/** Low-level request. Throws ApiError with the server's detail message on failure. */
export async function req<T = unknown>(
  path: string,
  init?: RequestInit,
  timeoutMs = DEFAULT_TIMEOUT_MS,
): Promise<T> {
  let res: Response;
  try {
    res = await clientFor(timeoutMs)(path, init ?? {});
  } catch (err) {
    if (err instanceof ApiClientError) {
      // Status 0 carries the transport's own sentence (timeout / network /
      // local stop); an HTTP status carries the Gateway's verbatim detail.
      throw new ApiError(err.kind === "timeout" ? 0 : err.status, err.message);
    }
    throw err;
  }
  const body = await parseBody(res);
  return body as T;
}

export function get<T = unknown>(path: string, timeoutMs?: number): Promise<T> {
  return req<T>(path, undefined, timeoutMs);
}

export function send<T = unknown>(
  path: string,
  method: string,
  payload?: unknown,
  timeoutMs?: number,
): Promise<T> {
  return req<T>(
    path,
    {
      method,
      headers: { "Content-Type": "application/json" },
      ...(payload === undefined ? {} : { body: JSON.stringify(payload) }),
    },
    timeoutMs,
  );
}

/** Human-friendly message for catch blocks. 401 and 403 are different verdicts. */
export function errMsg(err: unknown): string {
  if (err instanceof ApiError) {
    if (err.status === 0) return err.message;
    // 401 says *who* you are is no longer accepted; 403 says *what* you asked
    // for is not permitted. Showing "different permissions" for an expired
    // session sent operators to the wrong control for hours at a time.
    if (err.status === 401) return "Your session has expired — sign in again to continue.";
    if (err.status === 403)
      return "Not allowed — your account lacks permission for this action, or the feature is disabled.";
    if (err.status === 404) return "Not found — it may have been deleted.";
    return err.message;
  }
  return err instanceof Error ? err.message : "Something went wrong.";
}

export interface FailureTextOptions {
  /**
   * Which status-carrying errors keep their message verbatim:
   * - `"any"` (default): any numeric status, but only a non-empty message
   *   (completion/harness-lab/mods/side-effects semantics).
   * - `"http-error"`: status >= 400, even for an empty message
   *   (sentinel.ts semantics — an empty 403 renders "", not errMsg's paraphrase).
   */
  verbatimStatus?: "any" | "http-error";
}

/**
 * The sentence a failure renders when the server's own words *are* the answer.
 *
 * `errMsg` swaps a 401/403/404 detail for a generic sentence — right for an
 * incidental call, wrong for a deliberate refusal. So an `Error` carrying a
 * numeric status keeps its message verbatim and everything else falls back
 * to `errMsg`.
 */
export function failureText(err: unknown, options?: FailureTextOptions): string {
  if (err instanceof Error) {
    const status = (err as { status?: unknown }).status;
    if (options?.verbatimStatus === "http-error") {
      if (typeof status === "number" && status >= 400) return err.message;
    } else if (err.message && typeof status === "number") {
      return err.message;
    }
  }
  return errMsg(err);
}

/**
 * Clamp a caller's limit onto a server `ge=1, le=max` window, falling back
 * to the server's default for anything that is not a finite number rather
 * than omitting it (which could earn an unbounded page).
 */
export function clampLimit(
  limit: number | null | undefined,
  fallback: number,
  max: number,
): number {
  if (typeof limit !== "number" || !Number.isFinite(limit)) return fallback;
  return Math.min(max, Math.max(1, Math.round(limit)));
}

/** The server's reason bound shared by the cancel/block/reconcile fields. */
export const REASON_MIN_LENGTH = 1;
export const REASON_MAX_LENGTH = 2000;

export interface AssertReasonOptions {
  /** Name interpolated into the refusal. Defaults to `"reason"`. */
  label?: string;
  /**
   * Minimum length. `0` (default) refuses only over-long reasons with an
   * "at most" message (harness-lab/mods); a positive minimum refuses empty
   * reasons too, with a "min–max" range message (completion/side-effects).
   */
  minLength?: number;
  /** Maximum length. Defaults to `REASON_MAX_LENGTH`. */
  maxLength?: number;
}

/**
 * Refuse a reason the server would 422, naming the bound. Length is the raw
 * string's, exactly as the server measures it — no trimming.
 */
export function assertReason(reason: string, options?: AssertReasonOptions): void {
  const label = options?.label ?? "reason";
  const maxLength = options?.maxLength ?? REASON_MAX_LENGTH;
  const minLength = options?.minLength ?? 0;
  const length = reason.length;
  if (minLength > 0) {
    if (length < minLength || length > maxLength) {
      throw new Error(`${label} must be ${minLength}–${maxLength} characters (got ${length})`);
    }
    return;
  }
  if (length > maxLength) {
    throw new Error(`${label} must be at most ${maxLength} characters (got ${length})`);
  }
}

/** Pick the first present key from a record (tolerates backend shape drift). */
export function pick<T>(obj: unknown, keys: string[], fallback: T): T {
  if (obj && typeof obj === "object") {
    const rec = obj as Record<string, unknown>;
    for (const k of keys) {
      if (rec[k] !== undefined && rec[k] !== null) return rec[k] as T;
    }
  }
  return fallback;
}

/** Coerce an unknown value to a record array from common envelope shapes. */
export function asList(body: unknown, keys: string[]): Array<Record<string, unknown>> {
  if (Array.isArray(body)) return body as Array<Record<string, unknown>>;
  for (const k of keys) {
    if (body && typeof body === "object" && Array.isArray((body as Record<string, unknown>)[k])) {
      return (body as Record<string, unknown>)[k] as Array<Record<string, unknown>>;
    }
  }
  return [];
}
