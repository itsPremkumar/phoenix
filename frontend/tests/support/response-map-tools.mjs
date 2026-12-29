const responseMapHttpStubSource = `
export async function get(path, timeoutMs) {
  globalThis.__calls.push({ path, method: "GET", body: undefined });
  const entry = globalThis.__responses["GET " + path];
  if (!entry) throw new Error("no recorded response for GET " + path);
  if (entry.reject) throw new Error(entry.reject);
  return entry.body;
}
export async function send(path, method, payload) {
  globalThis.__calls.push({ path, method, body: payload });
  const entry = globalThis.__responses[method + " " + path];
  if (!entry) throw new Error("no recorded response for " + method + " " + path);
  if (entry.reject) throw new Error(entry.reject);
  return entry.body;
}
export function errMsg(err) {
  if (err instanceof Error) {
    const status = typeof err.status === "number" ? err.status : 0;
    if (status === 0) return err.message;
    if (status === 401) return "Not allowed — this action needs different permissions.";
    if (status === 403) return "Not allowed — this action needs admin rights or a feature flag.";
    if (status === 404) return "Not found — it may have been deleted.";
    return err.message;
  }
  return "Something went wrong.";
}
export const REASON_MIN_LENGTH = 1;
export const REASON_MAX_LENGTH = 2000;
export function failureText(err, options) {
  if (err instanceof Error) {
    const status = err.status;
    if (options && options.verbatimStatus === "http-error") {
      if (typeof status === "number" && status >= 400) return err.message;
    } else if (err.message && typeof status === "number") return err.message;
  }
  return errMsg(err);
}
export function clampLimit(limit, fallback, max) {
  if (typeof limit !== "number" || !Number.isFinite(limit)) return fallback;
  return Math.min(max, Math.max(1, Math.round(limit)));
}
export function assertReason(reason, options) {
  const label = (options && options.label) || "reason";
  const maxLength = options && options.maxLength !== undefined ? options.maxLength : REASON_MAX_LENGTH;
  const minLength = options && options.minLength !== undefined ? options.minLength : 0;
  if (minLength > 0) {
    if (reason.length < minLength || reason.length > maxLength) throw new Error(label + " must be " + minLength + "–" + maxLength + " characters (got " + reason.length + ")");
    return;
  }
  if (reason.length > maxLength) throw new Error(label + " must be at most " + maxLength + " characters (got " + reason.length + ")");
}
`;

/** Build the response map, calls journal, and HTTP stub used by inline client tests. */
export function createResponseMapTools(wrapStub) {
  const calls = [];
  const responses = {};
  const httpStub = wrapStub(responseMapHttpStubSource);

  globalThis.__calls = calls;
  globalThis.__responses = responses;

  function record(key, outcome) {
    responses[key] = outcome;
  }

  function lastCall() {
    return calls[calls.length - 1];
  }

  function resetCalls() {
    calls.length = 0;
  }

  function apiFailure(status, message) {
    return Object.assign(new Error(message), { status });
  }

  return { calls, httpStub, record, lastCall, resetCalls, apiFailure };
}
