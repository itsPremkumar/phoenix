// bot-detail-honesty.test.mjs - the bot hub's placeholder rows become words.
//
// The defect this pins: three ownership rows and the swarm card rendered a
// hand-written `value={null}`. The primitive painted "not reported" for it,
// but the row could not say WHY (route absent? read failed? server omitted the
// field?) and the placeholder could be dropped or changed without any test
// noticing. The hub now derives every row from `bot-hub-reads.ts`, which
// answers one of two things per row: a measurement, or an explicit
// "not reported"/"not available yet" sentence with its reason.
//
// Also pinned here: the plugins panel is fed by the real installation
// catalogue read (`GET /api/plugins`), and a failed catalogue read is shown as
// the failure it is - not as an empty "nothing offered" list - while the logs
// viewer stays disabled when the per-bot logs route is absent.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const hub = await import(moduleUrl("bot-hub-reads"));

// The logs client is a real module with one transport import, so its 404
// branch is exercised, not grepped.
const httpUrl = controllableHttpStubUrl();
const http = await import(httpUrl);
const logs = await import(moduleUrl("bot-logs", { stubs: { "./http": httpUrl } }));

const baseOwnership = {
  profileId: null,
  memory: null,
  skills: null,
  mcpServers: null,
  delegation: null,
};

/* ── Ownership rows ─────────────────────────────────────────────────────── */

test("ownership_rows_show_not_reported_not_null", () => {
  const rows = hub.ownershipRows({
    ...baseOwnership,
    learning: { state: "error", reason: "HTTP 503 from the learning store" },
  });

  assert.ok(rows.length >= 8, `expected every owned resource, read ${rows.length}`);
  for (const row of rows) {
    assert.equal(typeof row.value, "string", `${row.resource}: the value must be words`);
    assert.ok(
      row.value.trim().length > 0,
      `${row.resource}: absence must be a sentence, never a blank`,
    );
    assert.notEqual(
      row.value.trim(),
      "not reported",
      `${row.resource}: an unreported row must carry its reason, not only the label`,
    );
    assert.equal(typeof row.source, "string");
    assert.ok(row.source.trim().length > 0, `${row.resource}: every row names its read`);
  }

  // A resource with no route says so, and says why - never an empty policy.
  const sandbox = rows.find((row) => row.resource === "Sandbox policy");
  assert.ok(sandbox, "the sandbox row must exist");
  assert.match(sandbox.value, /not available yet/);
  assert.match(sandbox.value, /sandbox-policy/);
  assert.equal(sandbox.reported, false);

  // A failed route read is the failure, not an empty ledger.
  const learning = rows.find((row) => row.resource === "Learning ledger");
  assert.ok(learning, "the learning row must exist");
  assert.match(learning.value, /not reported/);
  assert.match(learning.value, /HTTP 503/);
  assert.equal(learning.reported, false);
});

test("a learning ledger that answered is summarized from its own lists", () => {
  const rows = hub.ownershipRows({
    ...baseOwnership,
    learning: {
      state: "ok",
      value: { proposals: [{ id: "p1" }], revisions: null, active: [{ skill: "s" }], timeline: [] },
    },
  });
  const learning = rows.find((row) => row.resource === "Learning ledger");
  assert.equal(learning.reported, true);
  assert.match(learning.value, /1 proposal/);
  assert.match(learning.value, /active/);
  assert.match(
    learning.value,
    /revisions not reported/,
    "an absent list stays absent inside the sentence",
  );
  assert.match(learning.value, /0 timeline/);

  // An unaddressed partition is explained by the id it would need.
  const unaddressed = hub
    .ownershipRows({ ...baseOwnership, learning: { state: "idle" } })
    .find((row) => row.resource === "Learning ledger");
  assert.match(unaddressed.value, /not reported/);
  assert.match(unaddressed.value, /record id/);
});

test("the hub renders the derived rows instead of hardcoded nulls", () => {
  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /<OwnershipCard/);
  assert.doesNotMatch(
    view,
    /resource="(?:Sandbox policy|Channel bindings|Learning ledger)"\s+value=\{null\}/,
    "a bare null placeholder is not a reading",
  );
  const card = read("../../src/components/bots/hub/OwnershipCard.tsx");
  assert.match(card, /ownershipRows\(/);
  assert.match(card, /fetchBotLearningLedger/, "the learning row uses the existing ledger route");
  assert.match(card, /enabled:/, "the ledger read is gated on having a record id");
});

/* ── Plugins catalog ────────────────────────────────────────────────────── */

test("plugins_catalog_failure_shows_the_error", () => {
  assert.deepEqual(
    hub.pluginCatalogueIds([{ id: "memory" }, { id: "browser" }, { id: "memory" }]),
    ["memory", "browser"],
    "the catalogue is a set of ids, in the server's order",
  );
  assert.deepEqual(hub.pluginCatalogueIds([]), []);

  const sentence = hub.pluginCatalogueFailure("HTTP 503");
  assert.match(sentence, /plugin catalogue could not be read/);
  assert.match(sentence, /HTTP 503/);
  assert.match(sentence, /none is assumed enabled/);

  // The view reads the real catalogue route and hands the failure down.
  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /fetchPluginInventory/);
  assert.match(view, /catalogueError=/);
  // The panel paints that failure instead of an empty catalogue.
  const panel = read("../../src/components/bots/settings/PluginsPanel.tsx");
  assert.match(panel, /catalogueError/);
  assert.match(panel, /pluginCatalogueFailure/);
  assert.match(panel, /role="alert"/);
});

/* ── Logs ───────────────────────────────────────────────────────────────── */

test("logs_panel_disabled_when_route_is_absent", async () => {
  http.setHttpHandler(async () => {
    throw new http.ApiError(404, "Not found");
  });
  const page = await logs.fetchBotLogs("quill");
  assert.deepEqual(
    page,
    { available: false, lines: [], next_cursor: null },
    "a missing route is not an empty log",
  );
  assert.equal(logs.logsUnavailableNotice(page), "Per-bot logs are not reported by this Gateway.");

  const panel = read("../../src/components/bots/settings/BotLogsPanel.tsx");
  assert.match(panel, /logsUnavailableNotice/, "the panel shows the route's absence");
  assert.match(
    panel,
    /\{!unavailable && \(/,
    "filters are not rendered for a viewer with nothing to show",
  );
  assert.match(panel, /\{page\?\.available &&/, "lines render only for an available page");
  const disabledControls = panel.match(/disabled=\{unavailable/g) ?? [];
  assert.ok(
    disabledControls.length >= 4,
    `every filter control must be disabled, found ${disabledControls.length}`,
  );
});

/* ── Swarms ─────────────────────────────────────────────────────────────── */

test("swarm_membership_not_reported_when_unread", () => {
  const unread = hub.swarmMembershipReading({ state: "error", reason: "HTTP 503 from /swarms" });
  assert.match(unread, /not reported/);
  assert.match(unread, /HTTP 503/);

  const loading = hub.swarmMembershipReading({ state: "loading" });
  assert.match(loading, /not reported/);

  const listed = hub.swarmMembershipReading({
    state: "ok",
    value: [{ id: "sw-1" }, { id: "sw-2" }],
  });
  assert.match(
    listed,
    /not reported/,
    "the list route carries no members, so membership is not reported",
  );
  assert.match(listed, /2 swarms/);
  assert.match(
    listed,
    /GET \/api\/swarms\/\{id\}/,
    "the sentence names the route that could answer",
  );
  assert.doesNotMatch(listed, /\bis a member\b|\bis not a member\b/, "no membership is claimed");

  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /<SwarmMembershipCard/);
  assert.doesNotMatch(view, /<Row label="Swarm membership" value=\{null\}/);
  const card = read("../../src/components/bots/hub/SwarmMembershipCard.tsx");
  assert.match(card, /swarmMembershipReading/);
  assert.match(card, /listSwarms/, "the existing swarm list route is the read");
});

/* ── The Access tab's sandbox card ──────────────────────────────────────── */

test("the access tab's sandbox card states the missing route instead of a null row", () => {
  const access = read("../../src/components/bots/BotAccessTab.tsx");
  assert.doesNotMatch(access, /<Row label="Per-bot sandbox policy" value=\{null\}/);
  assert.match(access, /not available yet/);
  assert.match(access, /no per-bot\s+sandbox-policy\s+read/);
});
