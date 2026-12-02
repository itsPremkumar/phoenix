
export class ApiClientError extends Error {}
export async function apiFetch() { return { ok: true, status: 200, json: async () => ({}) }; }
