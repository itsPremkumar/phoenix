import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

/**
 * `archiveBot` is additive beside the hard delete: `POST /api/bots/{id}/archive`
 * keeps the profile for history while `DELETE` removes it. The pins here are the
 * honesty rules the route's answer is read under:
 *
 *  - only the exact route (encoded id, POST, optional trimmed reason) is called;
 *  - the archived profile is unwrapped from whichever envelope the server used
 *    (`{data}`, `{bot}` or bare) and mapped by the one normalizer;
 *  - a 200 without `archived: true` is NOT an archive, and
 *  - the server's refusal text travels verbatim instead of being replaced.
 */

const stubUrl = controllableHttpStubUrl(`
export async function apiFetch(path, init = {}) {
  const response = await handler(path, (init.method || "GET").toUpperCase(), init.body ? JSON.parse(init.body) : undefined, init);
  if (!response.ok) {
    let detail = "";
    try {
      const body = await response.json();
      detail = body.detail ?? body.error ?? "";
    } catch {}
    throw new Error(detail || "HTTP " + response.status);
  }
  return response;
}
`);

const bots = await import(moduleUrl("bots", { stubs: { "./api-client": stubUrl } }));
const { setHttpHandler } = await import(stubUrl);

function respond(body, status = 200) {
  const calls = [];
  setHttpHandler((path, method, payload, init) => {
    calls.push({ path, method, payload, init });
    return {
      ok: status >= 200 && status < 300,
      status,
      json: async () => body,
    };
  });
  return calls;
}

test("archiveBot posts to the archive route and maps the archived profile", async () => {
  const calls = respond({
    archived: true,
    data: { name: "quill", display_name: "Quill", state: "archived" },
  });
  const result = await bots.archiveBot("quill");
  assert.deepEqual(
    calls.map((c) => [c.method, c.path]),
    [["POST", "/bots/quill/archive"]],
  );
  assert.deepEqual(calls[0].payload, {});
  assert.equal(result.archived, true);
  assert.equal(result.bot.name, "quill");
  assert.equal(result.bot.display_name, "Quill");
});

test("archiveBot sends a trimmed reason only when one was given", async () => {
  const calls = respond({ archived: true, data: { name: "quill" } });
  await bots.archiveBot("quill", "  audit cleanup  ");
  assert.deepEqual(calls[0].payload, { reason: "audit cleanup" });
  await bots.archiveBot("quill", "   ");
  assert.deepEqual(calls[1].payload, {});
});

test("archiveBot encodes the bot id in the path", async () => {
  const calls = respond({ archived: true, data: { name: "a/b" } });
  await bots.archiveBot("a/b");
  assert.equal(calls[0].path, "/bots/a%2Fb/archive");
});

test("archiveBot tolerates the profile under data, bot, or bare", async () => {
  respond({ archived: true, data: { name: "under-data" } });
  assert.equal((await bots.archiveBot("under-data")).bot.name, "under-data");
  respond({ archived: true, bot: { name: "under-bot" } });
  assert.equal((await bots.archiveBot("under-bot")).bot.name, "under-bot");
  respond({ archived: true, name: "bare" });
  assert.equal((await bots.archiveBot("bare")).bot.name, "bare");
});

test("a 200 without archived:true is never reported as an archive", async () => {
  respond({ data: { name: "quill", state: "archived" } });
  await assert.rejects(bots.archiveBot("quill"), /did not confirm/i);
  respond({ archived: false, data: { name: "quill" } });
  await assert.rejects(bots.archiveBot("quill"), /did not confirm/i);
});

test("archiveBot propagates the server's own refusal text", async () => {
  respond({ detail: "bot not found" }, 404);
  await assert.rejects(bots.archiveBot("missing"), /bot not found/);
});
