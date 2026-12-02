
let live = null;
export function __set(v) { live = v; }
export async function get(p) { if (p === "/channels") return live.channels; if (p === "/channels/providers") return live.providers; return {}; }
export async function send() { return {}; }
export function asList(b, k) { if (Array.isArray(b)) return b; for (const x of k) if (b && Array.isArray(b[x])) return b[x]; return []; }
export function pick(o, k, f) { for (const x of k) if (o && o[x] !== undefined && o[x] !== null) return o[x]; return f; }
export function errMsg(e) { return e instanceof Error ? e.message : String(e); }
