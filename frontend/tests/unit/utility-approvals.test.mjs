import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

// The old loader resolved every `./dep` of utilities recursively; its actual
// closure is utilities -> ./http -> ./api-client, so load http first via its
// own moduleUrl (which rewires ./api-client itself) and stub it into
// utilities. The tests stub globalThis.fetch, so the real transport chain
// must stay real — no stubbed transport is introduced here.
const client = await import(moduleUrl("utilities", { stubs: { "./http": moduleUrl("http") } }));
const row = {
  id: "apr_fixture",
  run_id: "run_fixture",
  thread_id: "thr_fixture",
  tool: "fs_write",
  call_id: "call_fixture",
  argument_digest: "a".repeat(64),
  risk: "mutating",
  state: "pending",
  reason: "Review this exact call",
  decision_scope: null,
  created_at: "2026-11-01T00:00:00Z",
  expires_at: null,
  decided_at: null,
  actor: null,
};

function runtime(t, response) {
  const original = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ path: String(url), init });
    return response(url, init);
  };
  t.after(() => {
    globalThis.fetch = original;
  });
  return calls;
}

test("review reads the continuation inventory rather than losing approved/denied calls", async (t) => {
  const calls = runtime(t, () =>
    Response.json({ data: [row, { ...row, id: "apr_decided", state: "approved" }] }),
  );
  const rows = await client.fetchApprovalReview();
  assert.equal(calls[0].path, "/api/approvals/review");
  assert.equal(rows.length, 2);
  assert.equal(client.canDecideApproval(rows[0]), true);
  assert.equal(client.canResumeApproval(rows[0]), false);
  assert.equal(client.canDecideApproval(rows[1]), false);
  assert.equal(client.canResumeApproval(rows[1]), true);
  assert.equal(client.canResumeApproval({ ...row, state: "denied" }), true);
  assert.equal(client.canResumeApproval({ ...row, state: "future_unknown" }), false);
});

test("missing or malformed review data is not fabricated as an empty success", async (t) => {
  runtime(t, () => Response.json({}));
  await assert.rejects(client.fetchApprovalReview(), /unreadable approval review/);
});

test("a mutation is applied only after the server confirms the exact decision", async (t) => {
  const calls = runtime(t, () => Response.json({ ...row, state: "approved", actor: "usr_owner" }));
  const applied = await client.decideApproval(row.id, true, "once", "Checked file");
  assert.equal(applied.state, "approved");
  assert.equal(calls[0].path, "/api/approvals/apr_fixture/decision");
  assert.deepEqual(JSON.parse(calls[0].init.body), {
    allow: true,
    scope: "once",
    note: "Checked file",
  });
});

test("an HTTP 200 without decision evidence cannot claim approval", async (t) => {
  runtime(t, () => Response.json({ ...row, state: "pending" }));
  await assert.rejects(client.decideApproval(row.id, true, "once"), /did not confirm/);
});

test("resume confirms both the exact continuation and its durable completed state", async (t) => {
  const calls = runtime(t, (path) =>
    String(path).endsWith("/resume")
      ? Response.json({
          id: "msg_fixture",
          run_id: row.run_id,
          thread_id: row.thread_id,
          role: "assistant",
        })
      : Response.json({ id: row.run_id, state: "completed" }),
  );
  assert.deepEqual(await client.resumeApproval(row.id), {
    run_id: row.run_id,
    thread_id: row.thread_id,
  });
  assert.deepEqual(
    calls.map((call) => call.path),
    ["/api/approvals/apr_fixture/resume", "/api/runs/run_fixture"],
  );
});

test("an unmeasured HTTP 200 resume never claims that a run completed", async (t) => {
  runtime(t, () => Response.json({}));
  await assert.rejects(client.resumeApproval(row.id), /no confirmed approval continuation/);
});

test("approval panel keeps review and continuation separate and refreshes authoritative state", () => {
  const source = readFileSync(
    new URL("../../src/components/sections/UtilitiesSection.tsx", import.meta.url),
    "utf8",
  );
  assert.match(source, /useListLoad\(fetchApprovalReview\)/);
  assert.match(source, /!canDecideApproval\(row\)/);
  assert.match(source, /!canResumeApproval\(row\)/);
  assert.match(source, /data-approval-id=\{row.id\}/);
  assert.match(source, /await resumeApproval\(row.id\);[\s\S]*?await load\(\);/);
});

test("a pause is confirmed by the exact run and owner-scoped review, without a mutation", async (t) => {
  const calls = runtime(t, (path) =>
    String(path).endsWith("/review")
      ? Response.json({ data: [row] })
      : Response.json({
          id: row.run_id,
          thread_id: row.thread_id,
          state: "awaiting_approval",
          cancel_requested: false,
        }),
  );
  assert.deepEqual(await client.confirmApprovalPause(row.thread_id, row.run_id), row);
  assert.deepEqual(
    calls.map((call) => [call.path, call.init.method]),
    [
      ["/api/approvals/review", "GET"],
      ["/api/runs/run_fixture", "GET"],
    ],
  );
});

test("a decided call can confirm a continuation pause, but cancelled or completed runs cannot", async () => {
  for (const state of ["approved", "denied"]) {
    const decided = { ...row, state };
    const read = async (path) =>
      path.endsWith("/review")
        ? { data: [decided] }
        : { id: row.run_id, thread_id: row.thread_id, state: "ready", cancel_requested: false };
    assert.equal((await client.confirmApprovalPause(row.thread_id, row.run_id, read)).state, state);
  }
  for (const state of ["completed", "cancelled", "paused", "future_unknown"]) {
    const read = async (path) =>
      path.endsWith("/review")
        ? { data: [row] }
        : { id: row.run_id, thread_id: row.thread_id, state, cancel_requested: false };
    assert.equal(await client.confirmApprovalPause(row.thread_id, row.run_id, read), null);
  }
});

test("revoke posts the trimmed reason and only claims the server's confirmation", async (t) => {
  const calls = runtime(t, () => Response.json({ id: row.id, revoked: true }));
  assert.deepEqual(await client.revokeApproval(row.id, "  operator withdrew it  "), {
    id: row.id,
    revoked: true,
  });
  assert.equal(calls[0].path, "/api/approvals/apr_fixture/revoke");
  assert.equal(calls[0].init.method, "POST");
  assert.deepEqual(JSON.parse(calls[0].init.body), { reason: "operator withdrew it" });
});

test("revoke refuses a blank reason before any request is made", async (t) => {
  const calls = runtime(t, () => Response.json({}));
  await assert.rejects(client.revokeApproval(row.id, "   "), /reason/i);
  assert.equal(calls.length, 0);
});

test("revoke never claims success from a mismatched or unconfirmed answer", async (t) => {
  runtime(t, () => Response.json({ id: "someone-else", revoked: true }));
  await assert.rejects(client.revokeApproval(row.id, "withdrawn"), /did not confirm/i);
  runtime(t, () => Response.json({ id: row.id, revoked: false }));
  await assert.rejects(client.revokeApproval(row.id, "withdrawn"), /did not confirm/i);
  runtime(t, () => Response.json(null));
  await assert.rejects(client.revokeApproval(row.id, "withdrawn"), /did not confirm/i);
});

test("expire posts to the expire route and requires the server's confirmation", async (t) => {
  const calls = runtime(t, () => Response.json({ id: row.id, expired: true }));
  assert.deepEqual(await client.expireApproval(row.id), { id: row.id, expired: true });
  assert.equal(calls[0].path, "/api/approvals/apr_fixture/expire");
  assert.equal(calls[0].init.method, "POST");
  runtime(t, () => Response.json({ id: row.id, expired: false }));
  await assert.rejects(client.expireApproval(row.id), /did not confirm/i);
});

test("an expiry that is not due yet surfaces the server's own conflict text", async (t) => {
  runtime(t, () => Response.json({ detail: "approval is not past its expiry" }, { status: 409 }));
  await assert.rejects(client.expireApproval(row.id), /not past its expiry/);
});

test("the approval panel offers revoke and expire beside every existing action", () => {
  const source = readFileSync(
    new URL("../../src/components/sections/UtilitiesSection.tsx", import.meta.url),
    "utf8",
  );
  assert.match(source, /revokeApproval\(/);
  assert.match(source, /expireApproval\(/);
  // Existing actions are not replaced.
  assert.match(source, /Allow once/);
  assert.match(source, /Allow for session/);
  assert.match(source, /Deny/);
  assert.match(source, /Resume run/);
});

test("the tools panel keeps a failed read distinct from an empty one", () => {
  const source = readFileSync(
    new URL("../../src/components/sections/UtilitiesSection.tsx", import.meta.url),
    "utf8",
  );
  // Three independent reads: one rejection must not blank the others.
  assert.match(
    source,
    /await Promise\.allSettled\(\[\s*fetchTools\(\),\s*fetchToolsets\(\),\s*fetchVisibleTools\(\),\s*\]\)/,
  );
  assert.match(source, /setCatalogueError\(errMsg\(catalogue\.reason\)\)/);
  assert.match(source, /setGroupsError\(errMsg\(groups\.reason\)\)/);
  assert.match(source, /setVisibleError\(errMsg\(view\.reason\)\)/);
  // A failed group read is not "No toolsets are defined".
  assert.match(
    source,
    /The toolset groups could not be read, so this list is unavailable - not empty\./,
  );
  // An unread visibility list is not "0 visible".
  assert.match(
    source,
    /visible\s*\?\s*`\$\{visible\.visible\.length\} visible to the model`\s*:\s*"visible tools not reported"/,
  );
  assert.match(
    source,
    /catalogueError \? "tool catalogue unavailable" : `\$\{tools\.length\} registered`/,
  );
});

test("missing, mismatched or unreadable pause evidence never invents a suspension", async () => {
  assert.equal(
    await client.confirmApprovalPause("foreign-thread", row.run_id, async () => ({ data: [row] })),
    null,
  );
  assert.equal(
    await client.confirmApprovalPause(row.thread_id, "foreign-run", async () => ({ data: [row] })),
    null,
  );
  assert.equal(
    await client.confirmApprovalPause(row.thread_id, row.run_id, async () => ({ data: [] })),
    null,
  );
  await assert.rejects(
    client.confirmApprovalPause(row.thread_id, row.run_id, async () => ({})),
    /unreadable approval review/,
  );
  await assert.rejects(
    client.confirmApprovalPause(row.thread_id, row.run_id, async (path) =>
      path.endsWith("/review")
        ? { data: [row] }
        : { id: "other-run", thread_id: row.thread_id, state: "awaiting_approval" },
    ),
    /exact run and thread/,
  );
});
