// projects-section-refresh.test.mjs - the project list's background refresh.
//
// The 15s poll used to call the same load() as the first read, which sets
// teamLoading for every project. shapeOf() answers "unknown" while a roster
// read is in flight, so every row flipped to "crew unknown" / "not reported",
// the summary tiles blanked, and an active Crew filter emptied the list.
//
// A background re-read is a convenience, not a new claim: it keeps the roster
// already on screen, says separately that it is refreshing, and a failure is
// disclosed without wiping the last read.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const section = read("../../src/components/sections/ProjectsSection.tsx");
const detailPanel = read("../../src/components/projects/project-detail-panel.tsx");
const crewPanel = read("../../src/components/projects/ProjectCrewPanel.tsx");

test("background refresh is its own state, apart from the first read", () => {
  assert.match(
    section,
    /const \[refreshing, setRefreshing\] = useState\(false\)/,
    "the poll needs a state of its own instead of reusing loading",
  );
  assert.match(
    section,
    /const background = options\?\.background === true/,
    "load() distinguishes a background re-read from an explicit one",
  );
  // The poll (and the workspace-refresh event) pass the flag; the explicit
  // Refresh button stays a foreground read.
  assert.match(section, /void load\(\{ background: true \}\)/);
  assert.match(section, /onClick=\{\(\) => void load\(\)\}/);
  // The summary and the rows key on `loading`, never on `refreshing`: a
  // background poll must not blank the tiles it is only refreshing.
  assert.match(section, /crew: loading \|\| listUnread \? null/);
});

test("a background roster read keeps the previous crew instead of setting teamLoading", () => {
  const team = section.slice(
    section.indexOf("const refreshTeam = useCallback"),
    section.indexOf("const refreshThreads"),
  );
  assert.match(
    team,
    /async \(projectId: string, options\?: \{ background\?: boolean \}\)/,
    "refreshTeam takes the background flag",
  );
  assert.match(
    team,
    /if \(!background\) \{\s*setTeamLoading/,
    "only a foreground read may flip the rows to loading",
  );
  assert.match(
    team,
    /if \(background\) \{[\s\S]*?setRefreshError\(/,
    "a failed background read is disclosed, not silently dropped",
  );
  assert.match(
    team,
    /else \{\s*setTeamErrors/,
    "a failed foreground read keeps its per-project reason",
  );
});

test("a filter keeps rows whose shape is only pending, never one that settled unknown", () => {
  const filter = section.slice(
    section.indexOf("const visibleProjects"),
    section.indexOf("const shapeCounts"),
  );
  assert.match(
    filter,
    /const shapePending = Boolean\(teamLoading\[project\.id\]\) \|\| refreshing/,
    "a read in flight is not a shape claim",
  );
  assert.match(
    filter,
    /if \(shape === "unknown"\) \{\s*if \(!shapePending\) return false;/,
    "only an unknown that settled is excluded from a crew filter",
  );
});

test("the empty crew text points at a control that actually exists", () => {
  // It used to say: Use "Add bots" above — and no such control was rendered.
  assert.doesNotMatch(crewPanel, /Add bots/, "the phantom control is gone");
  assert.match(
    crewPanel,
    /No agents are attached to this project yet\./,
    "the empty crew says what it measured",
  );
  assert.match(
    crewPanel,
    /props\.onAddAgent &&/,
    "the action renders only where the host can perform it",
  );
  assert.match(
    detailPanel,
    /onAddAgent=\{\(\) => \{\s*setDetailTab\("crew"\);\s*staffing\.setAddAgentOpen\(true\);/,
    "the hub wires the real Crew tab / Add agent control",
  );
});
