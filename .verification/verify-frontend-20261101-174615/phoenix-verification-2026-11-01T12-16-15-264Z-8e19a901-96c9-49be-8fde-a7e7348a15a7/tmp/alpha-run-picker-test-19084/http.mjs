
export function setHttpHandler() {}
export async function get(path) { throw new Error("the picker filter makes no request, but " + path + " was fetched"); }
export async function send(path) { throw new Error("the picker filter makes no request, but " + path + " was sent"); }
export class ApiError extends Error { constructor(status, message) { super(message); this.status = status; } }
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export function pick(obj, keys, fallback) { return fallback; }
export function asList(body) { return Array.isArray(body) ? body : []; }
export const DEFAULT_TIMEOUT_MS = 60000;
export const GATEWAY_BASE = "/api";
