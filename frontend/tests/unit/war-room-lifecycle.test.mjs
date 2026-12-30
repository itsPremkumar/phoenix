/**
 * War Room lifecycle: create, contribute and close.
 *
 * The client half runs the real `src/lib/war-room.ts` against a controllable
 * `./http` stub, so it asserts the exact route, verb and payload of every
 * write. The view half is source-pinned like branding.test.mjs: the component
 * imports React and the UI primitives, which plain Node cannot render, so the
 * wiring (not the pixels) is what is checked here.
 *
 * node --test tests/unit/war-room-lifecycle.test.mjs
 */

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const { setHttpHandler } = await import(httpUrl);
const modelUrl = moduleUrl("war-room-model");
const client = await import(
  moduleUrl("war-room", { stubs: { "@/lib/http": httpUrl, "./war-room-model": modelUrl } })
);

const roomRecord = (id, state) => ({
  id,
  question: "Should we ship?",
  policy: "majority",
  state,
  rounds: state === "closed" ? 2 : 0,
  created_at: "2026-01-01T00:00:00Z",
  closed_at: state === "closed" ? "2026-01-01T00:05:00Z" : null,
});

// ── lifecycle model ──────────────────────────────────────────────────────────

test("only states the store writes map to a lifecycle", () => {
  assert.equal(client.lifecycleFromState("open"), "open");
  assert.equal(client.lifecycleFromState("running"), "open");
  assert.equal(client.lifecycleFromState("closed"), "closed");
  assert.equal(client.lifecycleFromState("agreed"), "closed");
  assert.equal(client.lifecycleFromState("succeeded"), "closed");
  // Not "closed": a state this UI does not know must not hide the room as
  // finished when the server may still accept contributions.
  assert.equal(client.lifecycleFromState("failed"), "unknown");
  assert.equal(client.lifecycleFromState(undefined), "unknown");
});

test("a valid contribution draft has no problems", () => {
  assert.deepEqual(
    client.contributionProblems({ author: "operator", stance: "supports", body: "I agree." }),
    [],
  );
});

test("contribution problems mirror the server's bounds", () => {
  assert.match(
    client.contributionProblems({ author: "  ", stance: "supports", body: "x" })[0],
    /author/i,
  );
  assert.match(
    client.contributionProblems({ author: "a", stance: "supports", body: "   " })[0],
    /body/i,
  );
  assert.match(
    client.contributionProblems({
      author: "a",
      stance: "supports",
      body: "x".repeat(32 * 1024 + 1),
    })[0],
    /32 KiB/,
  );
  // The server counts bytes, not characters: 200 multibyte characters exceed
  // the 256-byte author limit and must be refused before the round trip.
  assert.match(
    client.contributionProblems({ author: "é".repeat(200), stance: "supports", body: "x" })[0],
    /author/i,
  );
});

test("the close confirmation names the room and the consequence", () => {
  const named = client.closeRoomConfirmation("Adopt Postgres", "room-1");
  assert.match(named, /Adopt Postgres/);
  assert.match(named, /refuses further contributions/);
  assert.match(client.closeRoomConfirmation(undefined, "room-1"), /room-1/);
});

// ── reads ──────────────────────────────────────────────────────────────────

test("the list and analytics reads never send a room scope", async () => {
  // A war room has no room-scope field: the server never narrowed by `room`,
  // so echoing or sending one made every-room numbers look scoped. The extra
  // arguments are ignored by the client now; before the fix they were
  // serialized into the query string.
  const seen = [];
  setHttpHandler((path, method) => {
    seen.push({ path, method });
    return { data: [] };
  });
  await client.fetchWarRooms({ room: "alpha", limit: 5 });
  await client.fetchWarRoomAnalytics("alpha");
  assert.deepEqual(seen, [
    { path: "/api/war-rooms?limit=5", method: "GET" },
    { path: "/api/war-rooms/analytics", method: "GET" },
  ]);
});

// ── lifecycle writes ───────────────────────────────────────────────────────

test("createWarRoom posts the question and policy, then maps the record", async () => {
  let seen = null;
  setHttpHandler((path, method, payload) => {
    seen = { path, method, payload };
    return { data: roomRecord("room-1", "open") };
  });
  const created = await client.createWarRoom("Should we ship?", "majority");
  assert.deepEqual(seen, {
    path: "/api/war-rooms",
    method: "POST",
    payload: { question: "Should we ship?", policy: "majority" },
  });
  assert.equal(created.run_id, "room-1");
  assert.equal(created.lifecycle, "open");
  assert.equal(created.status, "running");
});

test("createWarRoom refuses to invent a room when the server sends no record", async () => {
  setHttpHandler(() => ({}));
  await assert.rejects(() => client.createWarRoom("Should we ship?"), /no record/);
});

test("contributeToWarRoom posts the draft and reports the quorum outcome", async () => {
  let seen = null;
  setHttpHandler((path, method, payload) => {
    seen = { path, method, payload };
    return { data: { id: "c1", round: 2 }, room: roomRecord("room-1", "open"), agreed: false };
  });
  const receipt = await client.contributeToWarRoom("room-1", {
    author: "operator",
    stance: "opposes",
    body: "Not yet.",
  });
  assert.deepEqual(seen, {
    path: "/api/war-rooms/room-1/contributions",
    method: "POST",
    payload: { author: "operator", stance: "opposes", body: "Not yet." },
  });
  assert.deepEqual(receipt, { id: "c1", round: 2, agreed: false, roomState: "open" });
});

test("a round badge reports no per-round status instead of stamping the room's state", async () => {
  // The stored-room route records contributions (author, stance, round, time)
  // and the room's own state - never a per-round verdict. A closed room used
  // to stamp every round "succeeded", an open one stamped them all "running".
  setHttpHandler(() => ({
    data: roomRecord("room-1", "closed"),
    contributions: [
      { id: "c1", author: "alice", stance: "supports", body: "yes", round: 1 },
      { id: "c2", author: "bob", stance: "opposes", body: "no", round: 2 },
    ],
    tally: { supports: 1, opposes: 1, unsure: 0 },
  }));
  const run = await client.fetchWarRoom("room-1");
  assert.equal(run.status, "succeeded", "the room's own state stays on the run header");
  assert.deepEqual(
    run.stages.map((stage) => stage.name),
    ["round_1", "round_2"],
  );
  for (const stage of run.stages) {
    assert.equal(stage.status, "not reported", "no per-round verdict exists on the wire");
  }
});

test("closeWarRoom posts the close route and maps the closed record", async () => {
  let seen = null;
  setHttpHandler((path, method) => {
    seen = { path, method };
    return { data: roomRecord("room-1", "closed") };
  });
  const closed = await client.closeWarRoom("room-1");
  assert.deepEqual(seen, { path: "/api/war-rooms/room-1/close", method: "POST" });
  assert.equal(closed.lifecycle, "closed");
  assert.equal(closed.status, "succeeded");
});

// ── view wiring ────────────────────────────────────────────────────────────

const view = readFileSync(
  new URL("../../src/components/sections/WarRoomRunsSection.tsx", import.meta.url),
  "utf8",
);

test("the war room view wires every lifecycle write", () => {
  for (const call of ["createWarRoom(", "contributeToWarRoom(", "closeWarRoom("]) {
    assert.ok(view.includes(call), `missing lifecycle call: ${call}`);
  }
  assert.doesNotMatch(
    view,
    /window\.confirm\(/,
    "a native blocking confirm is not the app's confirmation standard",
  );
  assert.match(view, /<ConfirmDialog/, "closing is confirmed through the shared dialog");
  assert.match(view, /closeRoomConfirmation\(/, "the confirm must name the room and consequence");
});

test("the lifecycle controls carry busy states", () => {
  for (const label of ["Opening…", "Contributing…", "Closing…"]) {
    assert.ok(view.includes(label), `missing busy label: ${label}`);
  }
});

test("close and contribute are only offered for a room known to be open", () => {
  assert.match(view, /lifecycle === "open"/);
  // An unknown lifecycle must not be treated as open: the write would be a
  // guess about a room whose state the server did not report.
  assert.doesNotMatch(view, /lifecycle !== "closed"/);
});

test("every pre-existing war room action is kept", () => {
  for (const kept of [
    "fetchWarRooms(",
    "fetchWarRoom(",
    "fetchWarRoomTranscript(",
    "fetchWarRoomAnalytics(",
    "fetchTriggerPolicy(",
    "evaluateWarRoom(",
  ]) {
    assert.ok(view.includes(kept), `existing action was dropped: ${kept}`);
  }
});
