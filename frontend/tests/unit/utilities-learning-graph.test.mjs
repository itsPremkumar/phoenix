// utilities-learning-graph.test.mjs — an omitted count is not a measured zero.
//
// The learning-graph tiles printed `String(stats.x ?? 0)`. `stats` is a
// Record<string, number> from the Gateway: a key the server omitted is
// `undefined` at runtime, and `?? 0` painted that as a real zero - "the agent
// learned nothing" instead of "the server did not report it".
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/UtilitiesSection.tsx", import.meta.url),
  "utf8",
);

test("an omitted learning count renders the shared not-reported marker", () => {
  // The marker is the one exported by the shared UI module, not a local string.
  assert.match(section, /import \{[^}]*NOT_REPORTED[^}]*\} from "@\/components\/ui"/);
  assert.match(
    section,
    /function countText\(value: number \| undefined\): string \{\s*return value === undefined \? NOT_REPORTED : String\(value\);\s*\}/,
  );
});

test("every learning-graph tile goes through countText", () => {
  for (const key of ["nodes", "edges", "linked_nodes", "agent_created", "categories"]) {
    assert.match(
      section,
      new RegExp(`<StatCard label="[^"]+" value=\\{countText\\(stats\\.${key}\\)\\} />`),
      `${key} must not be defaulted to 0`,
    );
  }
  assert.doesNotMatch(section, /stats\.\w+ \?\? 0/);
});
