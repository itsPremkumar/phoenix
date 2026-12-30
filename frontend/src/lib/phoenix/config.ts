/**
 * Where the Phoenix backend lives, and how the browser reaches it.
 *
 * The Vite SPA applies contract transforms locally and fetches /api on the
 * origin that served it. Browser authentication uses the runtime's HttpOnly
 * session cookie. A machine token may be used by a Node-side relay, but must
 * never be injected into or read by the browser bundle.
 */

import { phoenixBaseUrl as configuredPhoenixBaseUrl } from "./endpoints";
import { REQUEST_ID_HEADER } from "./http-headers";

/** The Phoenix runtime's default listener, from the shared endpoint config. */
const DEFAULT_PHOENIX_BASE_URL = configuredPhoenixBaseUrl();

/** Read server-side configuration only; VITE_* must never carry credentials. */
function readEnv(key: string): string | undefined {
  if (typeof window !== "undefined") return undefined;
  if (typeof process !== "undefined" && process.env && process.env[key]) return process.env[key];
  return undefined;
}

/**
 * The Phoenix base URL the relay forwards to.
 *
 * `PHOENIX_API_URL` overrides it for a non-default port or a remote runtime.
 * The value is normalised to have no trailing slash so path joins stay exact.
 */
export function phoenixBaseUrl(): string {
  const raw =
    typeof window !== "undefined"
      ? window.location.origin
      : readEnv("PHOENIX_API_URL") || DEFAULT_PHOENIX_BASE_URL;
  const url = new URL(raw);
  if (
    !["http:", "https:"].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    url.pathname.replace(/\/+$/, "") !== ""
  ) {
    throw new Error("Phoenix HTTP transport requires a credential-free HTTP(S) origin");
  }
  return url.origin;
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
  const token = (readEnv("PHOENIX_API_TOKEN") || "").trim();
  return token ? token : null;
}

/** The request headers the relay copies from the browser to Phoenix. */
const FORWARDED_REQUEST_HEADERS = [
  "authorization",
  "origin",
  "cookie",
  "x-csrf-token",
  "accept",
  "content-type",
  "idempotency-key",
  REQUEST_ID_HEADER,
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
