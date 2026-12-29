export class FakeApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

/** Record the frontend HTTP surface while returning each test's response. */
export function httpStub(calls, bodies, responder) {
  return {
    __esModule: true,
    ApiError: FakeApiError,
    errMsg: (error) => error?.message || "failed",
    get: async (path) => {
      calls.push(`GET ${path}`);
      return responder(path, undefined);
    },
    send: async (path, method, payload) => {
      calls.push(`${method} ${path}`);
      bodies.push(payload);
      return responder(path, payload);
    },
    asList: (body, keys) => {
      if (Array.isArray(body)) return body;
      for (const key of keys) {
        if (body && typeof body === "object" && Array.isArray(body[key])) return body[key];
      }
      return [];
    },
    pick: (object, keys, fallback) => {
      if (object && typeof object === "object") {
        for (const key of keys) {
          if (object[key] !== undefined && object[key] !== null) return object[key];
        }
      }
      return fallback;
    },
  };
}
