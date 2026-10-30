/**
 * Where the Phoenix backend lives, and how the browser reaches it.
 *
 * The operator UI is a client of the Phoenix runtime, not of the Alpha
 * gateway it was written against. Every request the browser makes leaves this
 * app at `/api/*` and is relayed by the route handler in
 * `src/app/api/[...path]/route.ts` to the Rust server below.
 *
 * The base URL is read on the SERVER only. The browser never learns it: the
 * relay is the boundary, so the browser cannot be pointed at another host by
 * a client-side environment variable.
 */

/** The Phoenix runtime's default listener, from `phoenix.toml.example`. */
export const DEFAULT_PHOENIX_BASE_URL = "http://127.0.0.1:8181";

/**
 * The Phoenix base URL the relay forwards to.
 *
 * `PHOENIX_API_URL` overrides it for a non-default port or a remote runtime.
 * The value is normalised to have no trailing slash so path joins stay exact.
 */
export function phoenixBaseUrl(): string {
  const raw = (process.env.PHOENIX_API_URL || DEFAULT_PHOENIX_BASE_URL).trim();
  const withoutTrailingSlash = raw.replace(/\/+$/, "");
  return withoutTrailingSlash || DEFAULT_PHOENIX_BASE_URL;
}

/**
 * The machine credential for the Phoenix runtime, when one is configured.
 *
 * `phoenix.toml` accepts `server.api_token`, and a single-operator install
 * can require it for every `/api/*` route. When the token is set the relay
 * presents it; when it is not, the runtime's own auth rules apply (an
 * `auth.enabled` install wants a real session, not a static token).
 */
export function phoenixApiToken(): string | null {
  const token = (process.env.PHOENIX_API_TOKEN || "").trim();
  return token ? token : null;
}

/** The request headers the relay copies from the browser to Phoenix. */
const FORWARDED_REQUEST_HEADERS = [
  "authorization",
  "cookie",
  "x-csrf-token",
  "accept",
  "content-type",
  "idempotency-key",
  "x-request-id",
  "last-event-id",
];

/** The response headers the relay copies from Phoenix back to the browser. */
const FORWARDED_RESPONSE_HEADERS = [
  "content-type",
  "cache-control",
  "content-location",
  "x-accel-buffering",
  "etag",
  "last-modified",
];

/** Copy the headers that must survive the relay, and nothing else. */
export function pickRequestHeaders(source: Headers): Headers {
  const headers = new Headers();
  for (const name of FORWARDED_REQUEST_HEADERS) {
    const value = source.get(name);
    if (value) headers.set(name, value);
  }
  return headers;
}

/** Copy the response headers that must survive the relay, and nothing else. */
export function pickResponseHeaders(source: Headers): Headers {
  const headers = new Headers();
  for (const name of FORWARDED_RESPONSE_HEADERS) {
    const value = source.get(name);
    if (value) headers.set(name, value);
  }
  // A session *is* a cookie. Dropping `set-cookie` made login answer "session"
  // and then leave the browser unauthenticated on the very next request, which
  // reads as a broken login rather than a missing header. `getSetCookie` keeps
  // multiple cookies distinct; `get` would fold them into one comma-joined value
  // the browser cannot parse.
  const cookies = typeof source.getSetCookie === "function" ? source.getSetCookie() : [];
  for (const cookie of cookies) headers.append("set-cookie", cookie);
  return headers;
}
