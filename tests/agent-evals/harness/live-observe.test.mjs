import assert from "node:assert/strict";
import { after, test } from "node:test";
import http from "node:http";
import { once } from "node:events";

import { findCase, observationFromResponse, observeCase } from "./live-observe.mjs";

const servers = [];
after(() => {
  for (const server of servers) server.close();
});

async function stub(body, status = 200) {
  const server = http.createServer((_request, response) => {
    response.writeHead(status, { "content-type": "application/json" });
    response.end(JSON.stringify(body));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  servers.push(server);
  return `http://127.0.0.1:${server.address().port}`;
}

test("live case declares a real observation endpoint", () => {
  const live = findCase("LIVE-001-threads-live-read");
  assert.equal(live.observation.endpoint, "/api/threads");
  assert.equal(live.observation.row_path, "data");
});

test("bridge derives observation from a real HTTP response, not from authored values", async () => {
  const live = findCase("LIVE-001-threads-live-read");
  const base = await stub({ data: [{ id: "thr_a" }, { id: "thr_b" }] });
  const observed = await observeCase(live, base);
  assert.equal(observed.response.status, 200);
  assert.equal(observed.response.shape_ok, true);
  assert.equal(observed.response.row_count, 2);
  assert.equal(observed.guard.error_500_count, 0);
  assert.equal(observed.guard.empty_success, false);
});

test("bridge reports real 500 and empty-success failures", async () => {
  const live = findCase("LIVE-001-threads-live-read");
  const failing = await stub({ error: "boom" }, 500);
  const failed = await observeCase(live, failing);
  assert.equal(failed.guard.error_500_count, 1);
  assert.equal(failed.response.shape_ok, false);

  const empty = await stub({ data: [] });
  const emptied = await observeCase(live, empty);
  assert.equal(emptied.guard.empty_success, true);
});

test("observation helper does not trust self-reported flags", () => {
  const body = { data: [{ id: "thr_a" }], shape_ok: true, claimed_row_count: 999 };
  const observed = observationFromResponse(
    { observation: { row_path: "data", min_rows: 1 } },
    200,
    body,
  );
  assert.equal(observed.response.row_count, 1, "row_count comes from the body, not a claimed field");
});
