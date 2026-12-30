/** Record calls made through a controllable HTTP stub and return a fixed answer. */
export function createHttpAnswerHarness(setHttpHandler) {
  const calls = [];

  function serve(answer) {
    calls.length = 0;
    setHttpHandler((path, method) => {
      calls.push({ path, method });
      if (answer instanceof Error) throw answer;
      return answer;
    });
  }

  return { calls, serve };
}

export function asList(body, keys) {
  if (Array.isArray(body)) return body;
  for (const key of keys)
    if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
  return [];
}

export function pick(body, keys, fallback) {
  if (body && typeof body === "object") {
    for (const key of keys) {
      if (body[key] !== undefined && body[key] !== null) return body[key];
    }
  }
  return fallback;
}

/** Record full request arguments while a test supplies dynamic handler results. */
export function createHttpHandlerHarness(setHttpHandler) {
  const calls = [];

  function respond(handler) {
    calls.length = 0;
    setHttpHandler((path, method, payload, timeoutMs) => {
      calls.push({ path, method, payload, timeoutMs });
      return handler(path, method, payload);
    });
  }

  return { calls, respond };
}

/** Build a direct client HTTP stub that records route, verb, and payload. */
export function createRecordingHttpClientStub(responder, extraExports = {}) {
  const calls = [];
  const http = {
    get: async (path) => {
      calls.push({ method: "GET", path });
      return responder(path);
    },
    send: async (path, method, payload) => {
      calls.push({ method, path, payload });
      return responder(path, payload);
    },
    ...extraExports,
  };

  return { calls, http };
}

/** Build the shared get/req/send transport used by frontend client tests. */
export function createRecordingApiClientStub(overrides = {}) {
  const calls = [];
  const http = {
    async get(path) {
      calls.push({ path, method: "GET" });
      if (overrides.get) return overrides.get(path, calls.length);
      return {};
    },
    async req(path, init) {
      calls.push({ path, method: init?.method ?? "GET", signal: init?.signal });
      if (overrides.req) return overrides.req(path, init, calls.length);
      return {};
    },
    async send(path, method, payload) {
      calls.push({ path, method, payload });
      if (overrides.send) return overrides.send(path, method, payload, calls.length);
      return {};
    },
    asList,
    pick,
  };

  return { calls, http };
}

/** Build a read-only client stub from explicit route answers. */
export function createReadOnlyRouteHttpStub(routes) {
  const { http } = createRecordingApiClientStub({
    get: async (path) => {
      if (Object.hasOwn(routes, path)) return routes[path];
      throw new Error(`unexpected GET ${path}`);
    },
    send: async () => {
      throw new Error("send must not be used");
    },
  });
  return http;
}

/** Build the route-map transport used by pure client tests. */
export function createRouteMapHttpStub(routes, { allowSend = false } = {}) {
  const answer = (key, missingMessage) => {
    if (!Object.hasOwn(routes, key)) throw new Error(missingMessage);
    const body = routes[key];
    if (body instanceof Error) throw body;
    return body;
  };

  return {
    get: async (url) => answer(url, `unexpected GET ${url}`),
    send: async (url, method, payload) => {
      if (!allowSend) throw new Error("send must not be used");
      return answer(`${method} ${url}`, `unexpected ${method} ${url} ${JSON.stringify(payload)}`);
    },
    asList,
    errMsg: (error) => (error instanceof Error ? error.message : String(error)),
    pick,
  };
}

/** Create an oversized error body and expose whether its stream was cancelled. */
export function createOversizedErrorResponse(status, statusText) {
  let cancelled = false;
  const body = new ReadableStream({
    pull(controller) {
      controller.enqueue(new Uint8Array(16 * 1024).fill(120));
    },
    cancel() {
      cancelled = true;
    },
  });
  return {
    response: new Response(body, { status, statusText }),
    wasCancelled: () => cancelled,
  };
}
