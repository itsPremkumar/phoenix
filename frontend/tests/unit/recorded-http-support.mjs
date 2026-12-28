import { readFileSync } from "node:fs";
import ts from "@typescript/typescript6";
import { rewriteLibImports } from "../support/transitive-import-stubs.mjs";

const read = (relative, base) => readFileSync(new URL(relative, base), "utf8");
const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, ...extra },
  }).outputText;

/*
 * The stub reads its state off `globalThis` rather than closing over module
 * locals: a `data:` URL module has no importable binding for them, and a
 * closure over locals defined in *this* module would capture a different array
 * than the one the assertions read.
 *
 * `errMsg` mirrors the real helper's generic 401/403/404 sentences, so the
 * `failureText` tests can tell "kept the server's words" from "fell back to
 * the shared paraphrase".
 */
const httpStub = toDataUrl(`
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
`);

export async function loadRecordedHttpModule(sourceRelative, base) {
  const calls = [];
  const responses = {};
  const source = read(sourceRelative, base);
  const url = toDataUrl(rewriteLibImports(transpile(source), { "./http": httpStub }));
  globalThis.__calls = calls;
  globalThis.__responses = responses;
  const mod = await import(url);
  const record = (key, outcome) => {
    responses[key] = outcome;
  };
  const lastCall = () => calls[calls.length - 1];
  const resetCalls = () => {
    calls.length = 0;
  };
  return { mod, calls, responses, record, lastCall, resetCalls, source };
}

/** An `ApiError`-shaped failure: numeric status plus the server's own text. */
export function apiFailure(status, message) {
  return Object.assign(new Error(message), { status });
}
