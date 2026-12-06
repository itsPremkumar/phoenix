// workforce-war-room-contract.test.mjs — the Workforce view crashed on the
// war-room payload the Gateway actually sends.
//
// Measured in the live browser on 2026-12-06 (?view=workforce):
//
//   TypeError: Cannot read properties of undefined (reading 'length')
//     at WorkforceSection (WorkforceSection-*.js)
//
// The Gateway's GET /api/projects/{id}/war-room answers exactly:
//
//   { project_id, phase, open_conflicts, pending_handoffs, recent_events }
//
// verified against the live route. WarRoomSnapshot declared `members`,
// `active_locks` and `events` as required arrays, and the panels dereferenced
// them directly (`warRoom.data.members.length`, `.active_locks.length`,
// `.events.length`), so the first render after the read threw and the section
// replaced itself with the error boundary.
//
// The rule: "the Gateway did not report this list" and "the Gateway reported
// an empty list" are different facts. The first is not a measured zero, so it
// is disclosed as not reported; only a real array may render as empty.
//
// node --test tests/unit/workforce-war-room-contract.test.mjs
// No server, no browser, no DOM.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const httpUrl = controllableHttpStubUrl();
const { setHttpHandler } = await import(httpUrl);
const workforce = await import(moduleUrl("workforce", { stubs: { "./http": httpUrl } }));

const REAL_WAR_ROOM = {
  project_id: "prj_1",
  phase: "planning",
  open_conflicts: 0,
  pending_handoffs: 0,
  recent_events: [],
};

test("the real war-room payload's absent lists are not reported, never a measured empty", async () => {
  setHttpHandler((path) => {
    assert.equal(path, "/projects/prj_1/war-room");
    return REAL_WAR_ROOM;
  });
  const snapshot = await workforce.fetchWarRoomData("prj_1");
  for (const key of ["members", "active_locks", "events"]) {
    const list = workforce.reportedList(snapshot[key]);
    assert.equal(list.reported, false, `${key} was not in the Gateway response`);
    assert.deepEqual(list.items, []);
  }
});

test("a reported empty list stays a measured empty list", () => {
  const list = workforce.reportedList([]);
  assert.equal(list.reported, true);
  assert.deepEqual(list.items, []);
});

test("a reported list keeps every row", () => {
  const rows = [{ bot_name: "a" }, { bot_name: "b" }];
  const list = workforce.reportedList(rows);
  assert.equal(list.reported, true);
  assert.deepEqual(list.items, rows);
});

test("undefined and null are not reported", () => {
  assert.equal(workforce.reportedList(undefined).reported, false);
  assert.equal(workforce.reportedList(null).reported, false);
});

test("the workforce panels never dereference an unreported list", () => {
  const src = readFileSync(
    new URL("../../src/components/sections/WorkforceSection.tsx", import.meta.url),
    "utf8",
  );
  for (const field of ["members", "active_locks", "events"]) {
    assert.doesNotMatch(
      src,
      new RegExp(`warRoom\\.data\\.${field}\\.(length|map|slice)`),
      `${field} must go through reportedList`,
    );
  }
  assert.match(src, /reportedList\(/);
});

test("lists nested in optional payloads are guarded before map/length", () => {
  // The live meta-compiler lineage payload is
  // { project_id, active_revision, revisions, benchmarks, hotswaps } — it has
  // no pareto_frontier, so `metaLineage.data?.pareto_frontier.map` threw
  // "Cannot read properties of undefined (reading 'map')" on the rebuilt UI.
  const src = readFileSync(
    new URL("../../src/components/sections/WorkforceSection.tsx", import.meta.url),
    "utf8",
  );
  assert.doesNotMatch(src, /metaLineage\.data\?\.pareto_frontier\.map/);
  assert.doesNotMatch(src, /perpetualStatus\.data\?\.tasks\.map/);
  assert.doesNotMatch(src, /avoLineage\.pareto_frontier\.length/);
  assert.doesNotMatch(src, /avoLineage\.versions\.(length|slice)/);
});
