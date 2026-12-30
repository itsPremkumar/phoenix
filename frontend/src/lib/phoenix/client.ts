/**
 * Client-side transport for the Phoenix relay.
 *
 * Under Next.js the relay lived in a server route handler. Under Vite (and
 * later Tauri) there is no Node server, so the same relay logic runs in the
 * browser: it forwards to the Rust runtime, applies the contract transforms in
 * `rules.ts` / `transform.ts`, and translates the chat stream. Nothing here
 * invents data; it is the same code path, just invoked from the client.
 */

import { apiUrl, GATEWAY_BASE } from "../api-client";
import { debugLog } from "../debug-log";
import { REQUEST_ID_FALLBACK_HEADER, REQUEST_ID_HEADER } from "./http-headers";
import { relay } from "./proxy";

/** The only shape an API failure summary may carry into the debug log. */
interface ApiFailureSummary {
  method: string;
  /** Origin + path only: never a query string, fragment or userinfo. */
  path: string;
  status: number;
  request_id?: string;
}

/** A caller-side cancellation is not a failure; a deadline abort still is. */
function isLocalAbort(error: unknown, signal?: AbortSignal | null): boolean {
  if (!signal?.aborted) return false;
  const isTimeout = (value: unknown): boolean =>
    !!value && typeof value === "object" && (value as { name?: unknown }).name === "TimeoutError";
  if (isTimeout(error)) return false;
  return !isTimeout((signal as AbortSignal & { reason?: unknown }).reason);
}

function requestIdFromHeaders(response: Response): string | undefined {
  try {
    const value =
      response.headers.get(REQUEST_ID_HEADER) ?? response.headers.get(REQUEST_ID_FALLBACK_HEADER);
    const trimmed = value?.trim();
    return trimmed ? trimmed : undefined;
  } catch {
    return undefined;
  }
}

function requestIdFromEnvelope(value: unknown): string | undefined {
  if (!value || typeof value !== "object") return undefined;
  const record = value as Record<string, unknown>;
  const direct = record["request_id"] ?? record["requestId"];
  if (typeof direct === "string" && direct.trim()) return direct.trim();
  // One nested level covers `{ error: { request_id, … } }` envelopes. Only
  // that single field is read; the rest of the body is never logged.
  const nested = record["error"];
  if (nested && typeof nested === "object") {
    const inner =
      (nested as Record<string, unknown>)["request_id"] ??
      (nested as Record<string, unknown>)["requestId"];
    if (typeof inner === "string" && inner.trim()) return inner.trim();
  }
  return undefined;
}

async function requestIdFromBody(response: Response): Promise<string | undefined> {
  try {
    // A live event stream must not be drained just to look for an id.
    if (response.headers.get("content-type")?.includes("text/event-stream")) return undefined;
    return requestIdFromEnvelope(await response.clone().json());
  } catch {
    return undefined;
  }
}

/** Record one failure summary. Logging must never alter transport behaviour. */
function recordApiFailure(level: "warn" | "error", summary: ApiFailureSummary): void {
  try {
    if (level === "error") debugLog.error("API request failed", summary);
    else debugLog.warn("API request failed", summary);
  } catch {
    // The redacted log is best-effort diagnostics, never a failure path.
  }
}

/**
 * Fetch one `/api/*` path through the Phoenix relay, client-side.
 *
 * `path` is the Alpha-style path the UI already uses (it may include a query
 * string). The relay maps it to the Phoenix path, applies request/response
 * transforms, and translates the chat stream.
 */
export async function phoenixFetch(path: string, init: RequestInit = {}): Promise<Response> {
  // The envelope is never fetched. Validate/normalize the UI path, then pass
  // only the part below /api to the rule table; the backend adds /api once.
  const url = new URL(apiUrl(path, `http://phoenix-relay.local${GATEWAY_BASE}`));
  const runtimePath = url.pathname.slice(GATEWAY_BASE.length) || "/";
  const method = (init.method || "GET").toUpperCase();
  const request = new Request(url, {
    ...init,
    method,
    credentials: "include",
    redirect: "error",
  });
  // Origin + pathname: the query (which may carry credentials) is dropped.
  const summaryPath = `${url.origin}${url.pathname}`;
  let response: Response;
  try {
    response = await relay(request, runtimePath);
  } catch (error) {
    if (!isLocalAbort(error, init.signal)) {
      recordApiFailure("error", { method, path: summaryPath, status: 0 });
    }
    throw error;
  }
  if (!response.ok) {
    const requestId = requestIdFromHeaders(response) ?? (await requestIdFromBody(response));
    const summary: ApiFailureSummary = { method, path: summaryPath, status: response.status };
    if (requestId !== undefined) summary.request_id = requestId;
    recordApiFailure(response.status >= 500 ? "error" : "warn", summary);
  }
  return response;
}
