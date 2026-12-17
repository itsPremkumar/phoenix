function normalizeGatewayBase(value: string): string {
  const trimmed = value.trim().replace(/\/+$/, "");
  if (!trimmed) return "/api";
  // Deployments commonly set NEXT_PUBLIC_GATEWAY_URL to the Gateway origin
  // (for example http://127.0.0.1:8001). API clients still address /api/*.
  if (/^https?:\/\//i.test(trimmed)) {
    try {
      const url = new URL(trimmed);
      if (!url.pathname.replace(/\/+$/, "").endsWith("/api")) url.pathname = `${url.pathname.replace(/\/+$/, "")}/api`;
      return url.toString().replace(/\/+$/, "");
    } catch {
      return trimmed;
    }
  }
  return trimmed.endsWith("/api") ? trimmed : `${trimmed}/api`;
}

// The SPA uses the origin that served it (Vite's development proxy or the Rust
// production server). Explicit baseUrl/fetch options remain available to tests.
export const GATEWAY_BASE = "/api";

export type ApiFailureKind = "http" | "network" | "stopped" | "timeout" | "response" | "route";

export class ApiClientError extends Error {
  readonly kind: ApiFailureKind;
  readonly status: number;
  /**
   * The server's own failure text when the response carried one (FastAPI
   * `detail`, or a legacy `error` string). Kept verbatim so the UI can show
   * the REAL reason — file + line for a corrupt journal, the matched policy
   * rule, a validation list — instead of a bare status sentence.
   */
  readonly detail: string | null;

  constructor(kind: ApiFailureKind, status = 0, detail: string | null = null) {
    const validStatus = Number.isInteger(status) && status >= 100 && status <= 599 ? status : 0;
    super(kind === "http"
      ? `Request failed${validStatus ? ` (HTTP ${validStatus})` : ""}.${detail ? ` ${detail}` : ""}`
      : kind === "stopped" ? "Request stopped locally."
      : kind === "timeout" ? "The request timed out. Try again."
      : kind === "response" ? "The server returned an unreadable response."
      : kind === "route" ? "Invalid API route."
      : "The request could not be completed. Check your connection.");
    this.name = "ApiClientError";
    this.kind = kind;
    this.status = validStatus;
    this.detail = detail;
  }
}

export function apiUrl(path: string, base = GATEWAY_BASE): string {
  if (!path.startsWith("/") || path.startsWith("//") || /[\\\r\n#]/.test(path)) {
    throw new ApiClientError("route");
  }
  let decoded: string;
  try {
    const queryStart = path.indexOf("?");
    decoded = decodeURIComponent(queryStart === -1 ? path : path.slice(0, queryStart));
  } catch {
    throw new ApiClientError("route");
  }
  if (decoded.split("/").some((part) => part === "." || part === "..") || /[\\\r\n]/.test(decoded)) {
    throw new ApiClientError("route");
  }
  const root = base.replace(/\/+$/, "");
  if (!root || (!/^https?:\/\//.test(root) && (!root.startsWith("/") || root.startsWith("//")))) {
    throw new ApiClientError("route");
  }
  const suffix = path === "/api" ? "" : path.startsWith("/api/") ? path.slice(4) : path;
  return `${root}${suffix}`;
}

/**
 * Reads the `csrf_token` cookie for the `X-CSRF-Token` request header.
 *
 * This is NOT what protects the Rust gateway from cross-site requests: the
 * backend never reads the header. Its browser-request defence is Origin
 * verification (`origin_allowed` in
 * `crates/hosts/phoenix-api-kernel/src/http_security.rs`), which rejects a
 * state-changing request whose Origin is not the served origin, a configured
 * CORS origin, or the public URL. The header is retained as harmless
 * defence-in-depth for a future double-submit check and because the shared
 * transport contract (and its tests) already send it; do not cite it as the
 * active CSRF protection.
 */
export function csrfToken(cookie: string): string | undefined {
  const value = cookie.split(";").map((part) => part.trim()).find((part) => part.startsWith("csrf_token="))?.slice(11);
  if (!value) return undefined;
  try {
    const token = decodeURIComponent(value);
    return /^[A-Za-z0-9_-]+$/.test(token) ? token : undefined;
  } catch {
    return undefined;
  }
}

/**
 * Opt-in knobs for the transport. Every field is optional: omitting `options`
 * (or any single field) keeps the historical `apiFetch` behaviour unchanged —
 * no timer, no retry, no message rewrites, no session callback.
 */
export interface ClientOptions {
  baseUrl?: string;
  fetch?: typeof fetch;
  request?: (path: string, init?: RequestInit) => Promise<Response>;
  getCookie?: () => string;
  /** Abort a request after this many ms. Omitted => no timer is created. */
  timeoutMs?: number;
  /** Exact sentences keyed by failure kind. Omitted => ApiClientError defaults. */
  errorText?: Partial<Record<'timeout' | 'http' | 'network' | 'response' | 'route' | 'stopped', string>>;
  /** Extra attempts after the first, and the pause between them. */
  retry?: { count: number; delayMs: number; timeoutMessage?: string };
  /** Called once when a response carries 401. Omitted => no callback. */
  onSessionExpired?: () => void;
  /** How an error body is read for `ApiClientError.detail`. */
  parseBody?: 'json' | 'text' | 'auto';
}

/** A reason whose `name` is `TimeoutError` is what marks a timeout (not "stopped"). */
function timeoutReason(): unknown {
  if (typeof DOMException === "function") return new DOMException("The request timed out.", "TimeoutError");
  return Object.assign(new Error("The request timed out."), { name: "TimeoutError" });
}

/** Abortable delay used between retry attempts; resolves early on caller abort. */
function pause(ms: number, signal?: AbortSignal | null): Promise<void> {
  return new Promise((resolve) => {
    if (signal?.aborted) return resolve();
    let timer: ReturnType<typeof setTimeout>;
    const done = () => {
      clearTimeout(timer);
      signal?.removeEventListener("abort", done);
      resolve();
    };
    timer = setTimeout(done, ms);
    signal?.addEventListener("abort", done, { once: true });
  });
}

function withErrorText(error: ApiClientError, text?: ClientOptions["errorText"]): ApiClientError {
  if (!text) return error;
  const override = text[error.kind];
  if (override !== undefined) error.message = override;
  return error;
}

/** Local cancellations and client-side mistakes are never retried. */
function isRetryable(error: unknown): boolean {
  if (!(error instanceof ApiClientError)) return false;
  if (error.kind === "stopped" || error.kind === "route") return false;
  if (error.kind === "http") return error.status === 408 || error.status === 429 || error.status >= 500;
  return true; // network / timeout / unreadable response
}

async function errorDetail(response: Response, mode?: ClientOptions["parseBody"]): Promise<string | null> {
  if (mode === "text") {
    try {
      const text = (await response.clone().text()).trim();
      return text || null;
    } catch {
      return null;
    }
  }
  // "auto", "json" and omitted keep the original JSON-first extraction.
  try {
    const data: unknown = await response.clone().json();
    if (data && typeof data === "object") {
      const record = data as Record<string, unknown>;
      const candidate = record.detail ?? record.error;
      if (typeof candidate === "string" && candidate !== "") return candidate;
      if (Array.isArray(candidate)) return candidate.map((item) => String(item)).join("; ");
    }
  } catch {
    // Unreadable or non-JSON body: keep the status sentence only.
  }
  return null;
}

export function createApiClient(options: ClientOptions = {}) {
  const timeoutMs = options.timeoutMs;
  const hasTimeout = typeof timeoutMs === "number" && Number.isFinite(timeoutMs) && timeoutMs > 0;
  const retryCount = options.retry && Number.isFinite(options.retry.count)
    ? Math.max(0, Math.floor(options.retry.count)) : 0;
  const retryDelay = options.retry?.delayMs ?? 0;
  const retryTimeoutMessage = options.retry?.timeoutMessage;
  const attempts = retryCount + 1;

  const attempt = async (path: string, init: RequestInit): Promise<Response> => {
    // Resolve the test/QA transport per request: callers install
    // `globalThis.__phoenixFetch__` after this module is imported.
    const phoenixFetch = (globalThis as { __phoenixFetch__?: (path: string, init?: RequestInit) => Promise<Response> }).__phoenixFetch__;
    const transport = options.request || phoenixFetch;
    const headers = new Headers(init.headers);
    const method = (init.method || "GET").toUpperCase();
    if (["POST", "PUT", "PATCH", "DELETE"].includes(method) && !headers.has("X-CSRF-Token")) {
      // The Rust gateway does not validate this header; its cross-site defence
      // is Origin verification. Kept for wire compatibility (see `csrfToken`).
      const cookie = options.getCookie ? options.getCookie() : typeof document === "undefined" ? "" : document.cookie;
      const token = csrfToken(cookie);
      if (token) headers.set("X-CSRF-Token", token);
    }

    // Only build a controller when a timeout was configured. With default
    // options the fetch init is identical to the pre-option implementation.
    let controller: AbortController | undefined;
    let signal = init.signal;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let onCallerAbort: (() => void) | undefined;
    if (hasTimeout) {
      controller = new AbortController();
      signal = controller.signal;
      timer = setTimeout(() => controller?.abort(timeoutReason()), timeoutMs!);
      if (init.signal) {
        onCallerAbort = () => controller?.abort();
        if (init.signal.aborted) onCallerAbort();
        else init.signal.addEventListener("abort", onCallerAbort, { once: true });
      }
    }

    let response: Response;
    try {
      const requestInit: RequestInit = { ...init, method, headers };
      if (controller) requestInit.signal = controller.signal;
      if (transport) {
        response = await transport(path, requestInit);
      } else {
        response = await (options.fetch || globalThis.fetch)(apiUrl(path, options.baseUrl), {
          ...requestInit,
          credentials: "include",
          redirect: "error",
        });
      }
    } catch {
      const reason = signal?.reason;
      const timedOut = reason && typeof reason === "object" && reason.name === "TimeoutError";
      throw withErrorText(new ApiClientError(signal?.aborted ? timedOut ? "timeout" : "stopped" : "network"), options.errorText);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
      if (init.signal && onCallerAbort) init.signal.removeEventListener("abort", onCallerAbort);
    }

    if (!response.ok) {
      if (response.status === 401) options.onSessionExpired?.();
      throw withErrorText(
        new ApiClientError("http", response.status, await errorDetail(response, options.parseBody)),
        options.errorText,
      );
    }
    return response;
  };

  return async (path: string, init: RequestInit = {}): Promise<Response> => {
    // Validate the path shape once, with the same rules as before.
    apiUrl(path, options.baseUrl);
    for (let attemptIndex = 0; attemptIndex < attempts; attemptIndex++) {
      if (attemptIndex > 0) {
        if (init.signal?.aborted) throw withErrorText(new ApiClientError("stopped"), options.errorText);
        if (retryDelay > 0) await pause(retryDelay, init.signal);
      }
      try {
        return await attempt(path, init);
      } catch (error) {
        const lastAttempt = attemptIndex === attempts - 1;
        if (lastAttempt || init.signal?.aborted || !isRetryable(error)) {
          if (lastAttempt && retryTimeoutMessage && error instanceof ApiClientError && error.kind === "timeout") {
            error.message = retryTimeoutMessage;
          }
          throw error;
        }
      }
    }
    // Unreachable: the final iteration always returns or throws.
    throw withErrorText(new ApiClientError("network"), options.errorText);
  };
}

/**
 * Wrap a fetch so the last error body per `METHOD url` survives the client.
 *
 * `createApiClient` reads a failure body for `ApiClientError.detail` and then
 * throws, so a structured payload (`{message, issues}`, `{message, violations}`)
 * is gone by the time the caller catches the error. A caller that needs it wraps
 * its fetch with this and `take`s the body for the request that just failed.
 *
 * Each instance owns its map, so two panels cannot read each other's 422s.
 */
export function createErrorBodyCapture(fetchImpl?: typeof fetch): {
  fetch: (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;
  take: (method: string, url: string) => unknown;
} {
  const netFetch = (input: RequestInfo | URL, init?: RequestInit): Promise<Response> =>
    fetchImpl ? fetchImpl(input, init) : globalThis.fetch(input, init);
  const errorBodies = new Map<string, unknown>();
  const keyOf = (method: string, url: string) => `${(method || "GET").toUpperCase()} ${url}`;

  const capturingFetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const response = await netFetch(input, init);
    const key = keyOf(init?.method || "GET", String(input));
    if (response.ok) {
      errorBodies.delete(key);
      return response;
    }
    try {
      errorBodies.set(key, await response.clone().json());
    } catch {
      errorBodies.set(key, null);
    }
    return response;
  };

  return {
    fetch: capturingFetch,
    take: (method, url) => {
      const key = keyOf(method, url);
      const body = errorBodies.get(key);
      errorBodies.delete(key);
      return body;
    },
  };
}

export interface ConfiguredFetchTimeoutOptions {
  /** Primary ceiling — mirrors `api.ts`'s 30s page request. */
  timeoutMs?: number;
  /** Shorter second ceiling after a timeout — the extra 2s that makes 32s. */
  retryTimeoutMs?: number;
  errorText?: ClientOptions["errorText"];
  baseUrl?: string;
  fetch?: typeof fetch;
  request?: ClientOptions["request"];
}

/**
 * The `api.ts` 30s / 32s timeout policy as an opt-in factory. `api.ts` itself is
 * untouched; callers may migrate to this one at their own pace. The returned
 * function accepts a per-call timeout override, just like `fetchWithTimeout`.
 */
export function configuredFetchWithTimeout(options: ConfiguredFetchTimeoutOptions = {}) {
  const primaryMs = options.timeoutMs ?? 30_000;
  const retryMs = options.retryTimeoutMs ?? 2_000;
  const makeClient = (ms: number, sentence: string) => createApiClient({
    ...(options.baseUrl !== undefined ? { baseUrl: options.baseUrl } : {}),
    ...(options.fetch !== undefined ? { fetch: options.fetch } : {}),
    ...(options.request !== undefined ? { request: options.request } : {}),
    timeoutMs: ms,
    errorText: { timeout: sentence, ...options.errorText },
  });
  const primary = makeClient(primaryMs, `Request timed out after ${Math.round(primaryMs / 1000)} seconds.`);
  const retry = retryMs > 0
    ? makeClient(retryMs, `Request timed out after ${Math.round((primaryMs + retryMs) / 1000)} seconds.`)
    : null;

  return async (path: string, init: RequestInit = {}, timeoutOverrideMs?: number): Promise<Response> => {
    const firstMs = typeof timeoutOverrideMs === "number" && timeoutOverrideMs > 0 ? timeoutOverrideMs : primaryMs;
    const first = firstMs === primaryMs
      ? primary
      : makeClient(firstMs, `Request timed out after ${Math.round(firstMs / 1000)} seconds.`);
    try {
      return await first(path, init);
    } catch (error) {
      if (!retry || !(error instanceof ApiClientError) || error.kind !== "timeout") throw error;
      return retry(path, init);
    }
  };
}

export const apiFetch = createApiClient();
