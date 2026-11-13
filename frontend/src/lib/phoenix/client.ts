/**
 * Client-side transport for the Phoenix relay.
 *
 * Under Next.js the relay lived in a server route handler. Under Vite (and
 * later Tauri) there is no Node server, so the same relay logic runs in the
 * browser: it forwards to the Rust runtime, applies the contract transforms in
 * `rules.ts` / `transform.ts`, and translates the chat stream. Nothing here
 * invents data; it is the same code path, just invoked from the client.
 */
import { relay } from "./proxy";
import { apiUrl } from "../api-client";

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
  const url = new URL(apiUrl(path, "http://phoenix-relay.local/api"));
  const runtimePath = url.pathname.slice("/api".length) || "/";
  const request = new Request(url, {
    ...init,
    method: (init.method || "GET").toUpperCase(),
    credentials: "include",
    redirect: "error",
  });
  return relay(request, runtimePath);
}
