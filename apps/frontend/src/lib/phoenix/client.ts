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

/**
 * Fetch one `/api/*` path through the Phoenix relay, client-side.
 *
 * `path` is the Alpha-style path the UI already uses (it may include a query
 * string). The relay maps it to the Phoenix path, applies request/response
 * transforms, and translates the chat stream.
 */
export async function phoenixFetch(path: string, init: RequestInit = {}): Promise<Response> {
  const [pathname, search] = path.split("?", 2);
  const requestUrl = `http://phoenix-relay.local${pathname}${search ? `?${search}` : ""}`;
  const request = new Request(requestUrl, {
    method: (init.method || "GET").toUpperCase(),
    headers: init.headers,
    body: init.body,
    signal: init.signal,
    credentials: "include",
    redirect: "error",
  });
  return relay(request, pathname);
}