import assert from "node:assert/strict";

const DEFAULT_COOKIE = "other=value; csrf_token=test_token-123";

/** Record real createApiClient requests while the caller controls each response. */
export function createRecordedApiClient(module, factoryName, respond, options = {}) {
  const { baseUrl = "/api", cookie = DEFAULT_COOKIE } = options;
  const calls = [];
  const fetch = async (url, init) => {
    calls.push({ url, ...init });
    return respond(url, init);
  };
  const createClient = module[factoryName];
  if (typeof createClient !== "function") {
    throw new TypeError(`Expected ${factoryName} to be exported as a function`);
  }

  return {
    calls,
    client: createClient({ baseUrl, getCookie: () => cookie, fetch }),
    module,
  };
}

/** Assert the shared credential, redirect, and CSRF request contract. */
export function assertRecordedApiRequest(call, method, url) {
  assert.equal(call.url, url);
  assert.equal(call.method, method);
  assert.equal(call.credentials, "include");
  assert.equal(call.redirect, "error");
  assert.equal(call.headers.get("X-CSRF-Token"), method === "GET" ? null : "test_token-123");
}
