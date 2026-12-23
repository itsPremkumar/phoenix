/**
 * The relay: the browser's `/api/*` request, answered by the Phoenix runtime.
 *
 * The SPA and Node-side callers share the contract transforms. The SPA fetches
 * its own origin with session cookies; only a Node-side caller can use a
 * configured machine credential.
 *
 * What the relay guarantees:
 *
 *  - a route the runtime does not have answers `501` with a reason, never an
 *    empty success that a surface would render as "there is nothing here";
 *  - a route the runtime has answers with the runtime's own body, its own
 *    status and its own `detail` on a failure;
 *  - a failure inside the runtime answers with the runtime's reason, not
 *    with a generic sentence.
 */

import {
  phoenixApiToken,
  phoenixBaseUrl,
  pickRequestHeaders,
  pickResponseHeaders,
} from "./config";
import {
  jsonResponse,
  matchRule,
  phoenixPath,
  type RelayBackend,
  type RelayContext,
  type RelayRequest,
  type RouteRule,
} from "./rules";
import { translateRunStream } from "./sse";

/** The reason a surface that the runtime does not implement is given. */
const NOT_IMPLEMENTED_DETAIL =
  "This surface is not implemented by the Phoenix runtime. The request was relayed to the " +
  "local Phoenix server and the server does not serve this route.";

/** Bound the lookahead needed to classify a whitespace-only route miss. */
const NOT_FOUND_BODY_LOOKAHEAD_LIMIT_BYTES = 64 * 1024;

interface InspectedNotFoundBody {
  routeMissing: boolean;
  body: ReadableStream<Uint8Array> | null;
}

function replayNotFoundBody(
  prefix: Uint8Array[],
  reader: ReadableStreamDefaultReader<Uint8Array>,
  upstreamDone = false,
): ReadableStream<Uint8Array> {
  let prefixIndex = 0;
  return new ReadableStream<Uint8Array>({
    async pull(controller) {
      const chunk = prefix[prefixIndex];
      if (chunk !== undefined) {
        controller.enqueue(chunk);
        prefixIndex += 1;
        return;
      }
      if (upstreamDone) {
        controller.close();
        return;
      }

      try {
        const next = await reader.read();
        if (next.done) controller.close();
        else controller.enqueue(next.value);
      } catch (error) {
        controller.error(error);
      }
    },
    async cancel(reason) {
      await reader.cancel(reason);
    },
  });
}

/**
 * Distinguish the runtime's empty route-miss response without buffering a
 * resource error body. Whitespace-only bodies retain the old route-miss
 * behavior below the lookahead limit; larger bodies are passed through.
 */
async function inspectNotFoundBody(response: Response): Promise<InspectedNotFoundBody> {
  const reader = response.body?.getReader();
  if (!reader) return { routeMissing: true, body: null };

  const prefix: Uint8Array[] = [];
  const decoder = new TextDecoder();
  let prefixBytes = 0;

  while (true) {
    const result = await reader.read();
    if (result.done) {
      if (decoder.decode().trim()) {
        return { routeMissing: false, body: replayNotFoundBody(prefix, reader, true) };
      }
      return { routeMissing: true, body: null };
    }

    prefix.push(result.value);
    prefixBytes += result.value.byteLength;
    const decoded = decoder.decode(result.value, { stream: true });
    if (decoded.trim() || prefixBytes >= NOT_FOUND_BODY_LOOKAHEAD_LIMIT_BYTES) {
      return { routeMissing: false, body: replayNotFoundBody(prefix, reader) };
    }
  }
}

/** Build the backend that talks to the Phoenix runtime. */
function createBackend(requestHeaders: Headers, signal?: AbortSignal): RelayBackend {
  const token = phoenixApiToken();
  return {
    async send(path: string, init: RelayRequest): Promise<Response> {
      const headers = new Headers(init.headers);
      if (!headers.has("authorization")) {
        const forwarded = requestHeaders.get("authorization");
        if (forwarded) headers.set("authorization", forwarded);
        else if (token) headers.set("authorization", `Bearer ${token}`);
      }
      if (!headers.has("cookie")) {
        const cookie = requestHeaders.get("cookie");
        if (cookie) headers.set("cookie", cookie);
      }
      if (init.body !== undefined && !headers.has("content-type")) {
        headers.set("content-type", "application/json");
      }
      const url = new URL(`${phoenixBaseUrl()}/api${path}`);
      if (init.query) {
        for (const [key, value] of init.query) url.searchParams.append(key, value);
      }
      const forwardedSignal = init.signal ?? signal;
      return fetch(url, {
        method: init.method,
        headers,
        ...(init.raw !== undefined
          ? { body: init.raw }
          : init.body === undefined
            ? {}
            : { body: JSON.stringify(init.body) }),
        cache: "no-store",
        credentials: "include",
        redirect: "error",
        ...(forwardedSignal ? { signal: forwardedSignal } : {}),
      });
    },
  };
}

/** A request body, parsed when it is JSON and kept verbatim when it is not. */
interface ParsedBody {
  /** The parsed body, or `undefined` when there was none. */
  parsed: unknown;
  /** The body verbatim, when it was not JSON. */
  raw?: BodyInit;
}

/** Read the request body, tolerating an empty or non-JSON body. */
async function readBody(request: Request): Promise<ParsedBody> {
  if (request.method === "GET" || request.method === "HEAD") return { parsed: undefined };
  const contentType = request.headers.get("content-type")?.split(";")[0]?.trim().toLowerCase() ?? "";
  if (contentType && !contentType.startsWith("text/") && !contentType.includes("json")) {
    // Multipart boundaries and non-UTF8 uploads must survive byte-for-byte.
    return { parsed: undefined, raw: await request.arrayBuffer() };
  }
  const raw = await request.text();
  if (!raw) return { parsed: undefined };
  try {
    return { parsed: JSON.parse(raw) };
  } catch {
    // A body the relay cannot parse is forwarded verbatim, so a multipart
    // upload or a form post is not silently dropped or mangled into JSON.
    return { parsed: undefined, raw };
  }
}

/**
 * Relay one request to the Phoenix runtime.
 *
 * `path` is the part of the URL below `/api`; it is what the rules match on
 * and what the runtime's own route table is addressed by.
 */
export async function relay(request: Request, path: string): Promise<Response> {
  const url = new URL(request.url);
  const query = url.searchParams;
  const { parsed: body, raw: rawBody } = await readBody(request);
  const requestHeaders = pickRequestHeaders(request.headers);
  const backend = createBackend(requestHeaders, request.signal);

  const matched = matchRule(request.method, path);
  const context: RelayContext = {
    method: request.method.toUpperCase(),
    path,
    params: matched?.params ?? {},
    query,
    body,
  };

  if (matched?.rule.handle) {
    return matched.rule.handle(context, backend);
  }

  const rule: RouteRule | undefined = matched?.rule;
  // The backend adds the `/api` prefix itself, so the path it is given is
  // the path below it.
  const target = rule ? phoenixPath(rule, matched?.params ?? {}) : path;
  // A body the relay could not parse is forwarded verbatim, so a request
  // transform — which reads a parsed body — is not applied to it. Applying it
  // would replace the body with a shape the caller never sent.
  const forwardedBody =
    rawBody === undefined && rule?.request ? rule.request(body, context) : body;

  const response = await backend.send(target, {
    method: context.method,
    query,
    body: forwardedBody,
    ...(rawBody !== undefined ? { raw: rawBody } : {}),
    headers: requestHeaders,
  });

  if (rule?.stream === "chat") {
    if (!response.ok || !response.body) return response;
    const headers = pickResponseHeaders(response.headers);
    headers.set("Content-Type", "text/event-stream");
    headers.set("Cache-Control", "no-cache");
    headers.set("X-Accel-Buffering", "no");
    return new Response(translateRunStream(response.body, context.params["id"] ?? ""), {
      status: response.status,
      headers,
    });
  }

  if (response.status === 404) {
    // The runtime answers a route it does not have with an empty body, and
    // a resource it does have with a reason. An empty 404 is a routing
    // miss, and it is reported as such rather than as "not found". Inspect
    // only a bounded prefix so a large resource error stays streaming.
    const inspected = await inspectNotFoundBody(response);
    if (inspected.routeMissing) {
      return jsonResponse({ detail: NOT_IMPLEMENTED_DETAIL }, 501);
    }
    return new Response(inspected.body, {
      status: response.status,
      headers: pickResponseHeaders(response.headers),
    });
  }

  if (!rule?.response) {
    return new Response(response.body, {
      status: response.status,
      headers: pickResponseHeaders(response.headers),
    });
  }

  if (!response.ok) {
    // Keep the runtime's failure stream intact. The relay does not transform
    // it, so reading the complete body here would only add an unbounded buffer.
    return new Response(response.body, {
      status: response.status,
      headers: pickResponseHeaders(response.headers),
    });
  }
  const text = await response.text();
  let parsed: unknown;
  try {
    parsed = text ? JSON.parse(text) : null;
  } catch {
    return new Response(text, {
      status: response.status,
      headers: pickResponseHeaders(response.headers),
    });
  }
  const transformed = rule.response(parsed, context);
  return new Response(JSON.stringify(transformed), {
    status: response.status,
    headers: pickResponseHeaders(response.headers),
  });
}
