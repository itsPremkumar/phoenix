// sentinel-view.test.mjs -- the Sentinel surface is reachable and honest.
//
// Two separate contracts, tested together because they fail together:
//
//  1. **Reachability.** A section that is not in the view registry is dead
//     code. Since Wave 7.1 one registry entry in lib/workspace-view.ts
//     carries the union membership, the tab row, the routable id and the
//     section loader ChatView renders from.
//
//  2. **Honesty against the Rust routes.** Every Sentinel route answers
//     ledger records (`{ id, state, body, created_at, updated_at }`) or the
//     analytics grouping `{ signals, by_kind, by_severity, escalations }`.
//     The client is loaded from its real TypeScript source with only
//     `./http` stubbed, so the mappers under test are the production ones:
//     a blank id, a 0 that should be "not reported", or a reversed list
//     would fail here.
//
// Pure Node test (node --test): no server, no browser, no DOM shim.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const viewIds = read("../../src/lib/workspace-view.ts");
const sectionLoaders = read("../../src/lib/workspace-registry.ts");
const chatView = read("../../src/components/chat/WorkspaceSections.tsx");
const section = read("../../src/components/sections/SentinelSection.tsx");
const sectionShell = read("../../src/components/sections/sentinelFormat.tsx");
const sectionTabs = read("../../src/components/sections/section-tabs.tsx");
const panelFrame = read("../../src/components/sections/SectionTabPanel.tsx");
const client = read("../../src/lib/sentinel.ts");

const httpUrl = controllableHttpStubUrl(`
export function failureText(err, options) {
  if (err instanceof Error) {
    const status = err.status;
    if (options?.verbatimStatus === "http-error" && typeof status === "number" && status >= 400) return err.message;
    if (err.message && typeof status === "number") return err.message;
  }
  return err instanceof Error ? err.message : "Something went wrong.";
}
`);
const sentinel = await import(moduleUrl("sentinel", { stubs: { "./http": httpUrl } }));
const http = await import(httpUrl);

const calls = [];
function respond(handler) {
  calls.length = 0;
  http.setHttpHandler((path, method, payload, timeoutMs) => {
    calls.push({ path, method, payload, timeoutMs });
    return handler(path, method, payload);
  });
}

/** Wave 7.1: the single registry in lib/workspace-view.ts (see
 *  workspace-view-registry.test.mjs). Reachability pins read it instead of
 *  the four hand lists this file used to check separately. */
const registryBlock = viewIds.slice(
  viewIds.indexOf("export const VIEW_REGISTRY"),
  viewIds.indexOf("] as const"),
);
const registryEntries = [...registryBlock.matchAll(/\bid: "([a-z][a-z-]*)",([\s\S]*?)(?=\bid: "[a-z][a-z-]*",|\s*$)/g)].map(
  (m) => ({ id: m[1], chunk: m[2] }),
);
const registryIds = registryEntries.map((e) => e.id);
const entryChunk = (id) => registryEntries.find((e) => e.id === id)?.chunk ?? "";

/* ── Reachability: four places, or nowhere ─────────────────────────────── */

test("the view id exists in the workspace union", () => {
  // The registry keeps the former union order: `reliability` stays the
  // terminal member, and `sentinel` -> `effects` -> `reliability` stay
  // three adjacent members.
  const at = (id) => registryIds.indexOf(id);
  assert.equal(at("effects"), at("sentinel") + 1);
  assert.equal(at("reliability"), at("effects") + 1);
  assert.equal(registryIds.at(-1), "reliability");
});

test("the tab is declared exactly once, with a label and a blurb", () => {
  const entries = registryBlock.match(/\bid: "sentinel",/g) ?? [];
  assert.equal(entries.length, 1, "a duplicated entry renders twice");
  const chunk = entryChunk("sentinel");
  assert.match(chunk, /label: "Sentinel"/);
  assert.match(chunk, /blurb: "[^"]+"/);
  assert.match(chunk, /category: "system"/, "the tab belongs to the system group");
});

test("the routable view list declares the id", () => {
  // Without this entry `?view=sentinel` falls back to `chat` while the nav
  // still shows an active "Sentinel" label -- the defect `run-inspector` and
  // `reliability` each shipped with. VIEW_IDS derives from the registry.
  assert.ok(registryIds.includes("sentinel"), "sentinel is a registry (hence routable) id");
});

test("the section is lazy-imported and rendered for its view id", () => {
  assert.match(
    sectionLoaders,
    /import\("@\/components\/sections\/SentinelSection"\)\.then\(\(m\) => \(\{ default: m\.SentinelSection \}\)\)/,
  );
  assert.match(chatView, /VIEW_REGISTRY/);
  assert.match(chatView, /SECTION_COMPONENTS\[view\]/);
  assert.match(chatView, /<RegistrySection id=\{view\} \/>/);
});

test("the section is not reachable from another view's registry", () => {
  // A second mount would be a second, silently diverging copy of the panel.
  assert.equal((section.match(/export function SentinelSection/g) ?? []).length, 1);
});

test("the page opens with PageHeader and groups its domains in PageTabs", () => {
  // The shared skeleton every migrated page uses: one h1 from PageHeader, the
  // domain strip from PageTabs, and one labelled tabpanel per domain.
  assert.match(section, /import\s*\{[^}]*SectionShell[^}]*\}\s*from\s*"\.\/sentinelFormat"/);
  assert.match(section, /<SectionShell[\s\S]*?title="Sentinel"/);
  assert.match(sectionShell, /<PageHeader\b[\s\S]*?title=\{props\.title\}/);
  assert.match(sectionShell, /<PageTabs\b[\s\S]*?id=\{props\.tabsBaseId\}/);
  assert.match(sectionShell, /items=\{props\.tabIds\.map\(\(id\) => \(\{ id, label: props\.tabLabels\[id\] \}\)\)\}/);
  assert.match(sectionShell, /getPanelId=\{\(tabId\) => pageTabIds\(props\.tabsBaseId, tabId\)\.panel\}/);
  assert.match(section, /<SectionTabPanels<SentinelTab>/);
  assert.match(sectionTabs, /<SectionTabPanel key=\{item\.id\} id=\{item\.id\} active=\{props\.activeId === item\.id\} baseId=\{props\.baseId\}>/);
  assert.match(panelFrame, /role="tabpanel"/);
  assert.match(panelFrame, /const ids = pageTabIds\(props\.baseId, props\.id\);/);
  assert.match(panelFrame, /id=\{ids\.panel\}/);
  assert.match(panelFrame, /labelledBy=\{ids\.tab\}/);
  assert.match(panelFrame, /aria-labelledby=\{props\.labelledBy\}/);
});

test("every tab panel stays mounted and is hidden, not unmounted, when inactive", () => {
  // The five panels own the independent reads. Unmounting on tab switch
  // would delay those reads until a tab is opened and drop in-progress state
  // (repair-mode toggle, pending handoff decision, observed signals).
  for (const tab of ["overview", "kinds", "handoffs", "passes", "signals"]) {
    assert.ok(
      new RegExp(`id: "${tab}",\\s*children:`).test(section),
      `expected the ${tab} panel to stay mounted`,
    );
  }
  assert.ok(sectionTabs.includes("props.items.map((item) => ("), "the shared panel list renders every panel");
  assert.ok(panelFrame.includes("hidden={!props.active}"), "inactive tabs must be hidden, not unmounted");
  assert.doesNotMatch(section, /\{tab === "[a-z]+" && \(/, "a tab must not conditionally mount its panel");
});

/* ── Analytics: the grouping the route really sends ───────────────────── */

test("analytics maps {signals, by_kind, by_severity, escalations} verbatim", async () => {
  respond(() => ({
    signals: 7,
    by_kind: { queue_starvation: 3, record_failed: 4 },
    by_severity: { high: 5, medium: 2 },
    escalations: { total: 4, open: 1, acknowledged: 2, resolved: 1 },
  }));
  const analytics = await sentinel.getSentinelAnalytics();
  assert.equal(calls[0].path, "/autonomy/sentinel/analytics");
  assert.equal(calls[0].method, "GET");
  assert.deepEqual(analytics, {
    signals: 7,
    by_kind: { queue_starvation: 3, record_failed: 4 },
    by_severity: { high: 5, medium: 2 },
    escalations: { total: 4, open: 1, acknowledged: 2, resolved: 1 },
  });
});

test("an empty grouping maps to empty, and explicit zeros stay zeros", async () => {
  respond(() => ({ signals: 0, by_kind: {}, by_severity: {}, escalations: {} }));
  const analytics = await sentinel.getSentinelAnalytics();
  assert.equal(analytics.signals, 0, "0 signals is the route's own measurement");
  assert.deepEqual(analytics.by_kind, {});
  assert.deepEqual(analytics.escalations, { total: 0, open: 0, acknowledged: 0, resolved: 0 });
});

test("the health word is derived from the real counters, with its reason", () => {
  const base = {
    signals: 4,
    by_kind: {},
    by_severity: {},
    escalations: { total: 2, open: 0, acknowledged: 0, resolved: 2 },
  };
  assert.equal(sentinel.analyticsHealthView({ ...base, signals: 0, by_kind: {}, escalations: { total: 0, open: 0, acknowledged: 0, resolved: 0 } }).label, "no signals on record");
  assert.equal(sentinel.analyticsHealthView({ ...base, by_severity: { high: 2 } }).label, "high-severity signals");
  const waiting = sentinel.analyticsHealthView({ ...base, escalations: { total: 2, open: 1, acknowledged: 0, resolved: 1 } });
  assert.equal(waiting.tone, "red");
  assert.match(waiting.reason, /1 of 2 escalation/);
  // An unrecognised severity word stays neutral, never green.
  assert.equal(sentinel.severityTone("mystery"), "gray");
  assert.equal(sentinel.severityTone(null), "gray");
});

test("the overview error names the read, and an empty grouping is not a success claim", () => {
  assert.match(section, /Sentinel analytics unavailable/);
  assert.match(section, /No signal kinds on record/);
  assert.match(section, /not a claim that nothing failed/);
});

/* ── Fault kinds: detail, and no invented repair claim ────────────────── */

test("kind rows map the server's detail and never claim a missing repair", async () => {
  respond(() => ({
    kinds: [
      { kind: "queue_starvation", detail: "an active scheduled job is past its next run time" },
      { kind: "record_failed" },
    ],
    count: 2,
  }));
  const kinds = await sentinel.getSentinelKinds();
  assert.equal(calls[0].path, "/autonomy/sentinel/kinds");
  assert.deepEqual(kinds.kinds, [
    { kind: "queue_starvation", detail: "an active scheduled job is past its next run time" },
    { kind: "record_failed", detail: null },
  ]);
  // The route declares no repair posture; the panel must not say "none".
  assert.doesNotMatch(section, /Repair strategy/);
  assert.match(section, /entry\.detail \?\?/);
});

/* ── Handoffs: ledger record state + body ──────────────────────────────── */

test("handoff rows read the ledger record's id, state and body", async () => {
  respond(() => ({
    escalations: [
      {
        id: "escalation_01",
        collection: "sentinel_escalation",
        state: "resolved",
        version: 3,
        body: {
          kind: "record_failed",
          subject: "group_run/run-1",
          detail: "state is failed",
          signal_id: "signal_01",
          report_id: "report_01",
          raised_at: "2026-12-18T09:00:00Z",
          state: "resolved",
          updated_at: "2026-12-18T10:00:00Z",
        },
        created_at: "2026-12-18T09:00:00Z",
        updated_at: "2026-12-18T10:00:00Z",
      },
    ],
    count: 1,
  }));
  const rows = await sentinel.getSentinelEscalations();
  assert.equal(calls[0].path, "/autonomy/sentinel/escalations?limit=50");
  assert.equal(rows.escalations.length, 1);
  const row = rows.escalations[0];
  assert.equal(row.escalation_id, "escalation_01", "the id is the ledger record id, not a blank");
  assert.equal(row.state, "resolved");
  assert.equal(row.kind, "record_failed");
  assert.equal(row.subject, "group_run/run-1");
  assert.equal(row.detail, "state is failed");
  assert.equal(row.signal_id, "signal_01");
  assert.equal(row.created_at, "2026-12-18T09:00:00Z");
  assert.equal(row.updated_at, "2026-12-18T10:00:00Z");
});

test("the handoff table keys by id and offers a decision only for a live row", () => {
  assert.match(section, /rowKey=\{\(row\) => row\.escalation_id\}/);
  assert.match(section, /row\.state === "open" \?/);
  assert.match(section, /row\.state === "acknowledged" \?/);
  assert.match(section, /handoffStateTone\(row\.state\)/);
  // A decided row is never said to have been decided by nobody.
  assert.doesNotMatch(section, /nobody yet/);
});

test("Cancel in the resolution prompt records nothing", () => {
  // `?? ""` turned a cancelled prompt into an empty-but-real resolution.
  assert.match(section, /if \(answer === null\) return;/);
  assert.doesNotMatch(section, /window\.prompt\([^)]*\)\s*\?\?\s*""/);
});

test("a decision re-reads the list and never paints its own click", () => {
  assert.match(section, /await load\(\);/);
  assert.doesNotMatch(section, /setRows\(\[.*resolved/);
  assert.match(section, /setPending\(`\$\{verb\}:\$\{escalation\.escalation_id\}`\)/);
  assert.match(section, /disabled=\{pending !== null\}/, "a double-click cannot record two decisions");
});

test("a decision maps the returned record and names its state", async () => {
  respond(() => ({
    id: "escalation_02",
    collection: "sentinel_escalation",
    state: "acknowledged",
    version: 2,
    body: { kind: "queue_starvation" },
    created_at: "2026-12-18T09:00:00Z",
    updated_at: "2026-12-18T09:30:00Z",
  }));
  const decision = await sentinel.acknowledgeSentinelEscalation("escalation_02");
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/autonomy/sentinel/escalations/escalation_02/acknowledge");
  assert.equal(decision.escalation.escalation_id, "escalation_02");
  assert.equal(decision.escalation.state, "acknowledged");
  assert.equal(decision.applied, true);
  assert.match(decision.note, /acknowledged/);
});

test("the resolve note the operator typed reaches the server", async () => {
  // The Rust route persists an optional note (trimmed, <= 2000 chars). The
  // client used to post `{}` after validating the note, so the operator's
  // sentence was silently dropped.
  respond(() => ({ id: "escalation_03", state: "resolved", body: {} }));
  await sentinel.resolveSentinelEscalation("escalation_03", "  Restarted the worker.  ");
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/autonomy/sentinel/escalations/escalation_03/resolve");
  assert.deepEqual(calls[0].payload, { note: "Restarted the worker." }, "the note is sent, trimmed as the server trims it");
});

test("acknowledge sends no note, and an over-long note is refused before any call", async () => {
  respond(() => ({ id: "escalation_04", state: "acknowledged", body: {} }));
  await sentinel.acknowledgeSentinelEscalation("escalation_04");
  assert.deepEqual(calls[0].payload, {}, "acknowledge carries no note");

  calls.length = 0;
  await assert.rejects(
    () => sentinel.resolveSentinelEscalation("escalation_04", "x".repeat(2001)),
    /2000/,
  );
  assert.equal(calls.length, 0, "an over-long note is refused before it is sent");

  // The server counts characters (Unicode scalars), not UTF-16 units: 2000
  // astral-plane code points are within the bound even though they are 4000
  // UTF-16 units long.
  respond(() => ({ id: "escalation_04", state: "resolved", body: {} }));
  await sentinel.resolveSentinelEscalation("escalation_04", "😀".repeat(2000));
  assert.equal([...calls[0].payload.note].length, 2000);
});

test("a refused decision keeps the server's own words", () => {
  // `errMsg` paraphrases a 403, which is right for an incidental read and
  // wrong for the answer to a deliberate write.
  assert.match(section, /failureText\(e\)/);
  assert.doesNotMatch(section, /errMsg\(e\)/);
  // Wave 7.2: the >= 400 guard moved into the shared failureText in
  // lib/http.ts; sentinel selects it via verbatimStatus: "http-error"
  // (behaviour pinned in shared-http-helpers.test.mjs).
  assert.match(client, /sharedFailureText\(err, \{ verbatimStatus: "http-error" \}\)/);
});

test("authorisation is never inferred client-side", () => {
  // There is no role check: the buttons appear for every caller and a member's
  // 403 is rendered through `failureText`.
  assert.doesNotMatch(section, /is_admin|isAdmin|role ===/);
});

/* ── Passes: the run ledger body, in store order ──────────────────────── */

const passRecord = (id, body, updated) => ({
  id,
  collection: "sentinel_report",
  state: "completed",
  version: 1,
  body,
  created_at: "2026-12-18T09:00:00Z",
  updated_at: updated,
});

test("pass history maps the ledger body and keeps the store's order", async () => {
  respond(() => ({
    reports: [
      passRecord(
        "report_2",
        {
          signals: 2,
          escalations: 1,
          by_kind: { queue_starvation: 2 },
          signal_ids: ["signal_1", "signal_2"],
          escalation_ids: ["escalation_1"],
          checked: { scheduled_jobs: true, peer_repository: false },
          finished_at: "2026-12-18T10:00:00Z",
        },
        "2026-12-18T10:00:00Z",
      ),
      passRecord("report_1", { signals: 0, escalations: 0 }, "2026-12-18T09:00:00Z"),
    ],
    count: 2,
  }));
  const reports = await sentinel.getSentinelReports();
  assert.equal(calls[0].path, "/autonomy/sentinel/reports?limit=50");
  assert.deepEqual(reports.reports.map((entry) => entry.id), ["report_2", "report_1"], "store order is preserved");
  const first = reports.reports[0];
  assert.equal(first.signals, 2);
  assert.equal(first.escalations, 1);
  assert.deepEqual(first.by_kind, { queue_starvation: 2 });
  assert.deepEqual(first.signal_ids, ["signal_1", "signal_2"]);
  assert.deepEqual(first.checked, { scheduled_jobs: true, peer_repository: false });
  assert.equal(first.finished_at, "2026-12-18T10:00:00Z");
  // An absent count stays absent; it is not read as 0.
  assert.equal(reports.reports[1].finished_at, null);
  assert.equal(reports.reports[1].by_kind.queue_starvation, undefined);
});

test("the history caption matches the order actually rendered", () => {
  // The store answers newest-first (ORDER BY updated_at DESC). The table used
  // to reverse that while the caption said "newest first".
  assert.doesNotMatch(section, /\.reverse\(\)/);
  assert.match(section, /in the order the store returned it/);
  assert.match(section, /Pass history: one row per recorded pass, in the order the store returned them/);
});

test("the run result reads the created record's body, not flat RunReport fields", async () => {
  respond(() =>
    passRecord(
      "report_9",
      {
        signals: 3,
        escalations: 2,
        by_kind: { record_failed: 2, record_blocked: 1 },
        signal_ids: ["s1", "s2", "s3"],
        escalation_ids: ["e1", "e2"],
        checked: { scheduled_jobs: true, peer_repository: true },
        finished_at: "2026-12-18T11:00:00Z",
      },
      "2026-12-18T11:00:00Z",
    ),
  );
  const report = await sentinel.runSentinelPass(true);
  assert.equal(calls[0].method, "POST");
  assert.equal(calls[0].path, "/autonomy/sentinel/run");
  assert.deepEqual(calls[0].payload, { auto_heal: true }, "auto_heal is always explicit");
  assert.equal(report.id, "report_9");
  assert.equal(report.signals, 3);
  assert.equal(report.escalations, 2);
  assert.deepEqual(report.by_kind, { record_failed: 2, record_blocked: 1 });
  assert.equal(report.finished_at, "2026-12-18T11:00:00Z");
  // The panel renders the body fields, not a summary the route never sent.
  assert.match(section, /signals \{report\.signals \?\? "not reported"\}/);
  assert.match(section, /finished \{report\.finished_at \?\? "not reported"\}/);
});

test("no repair control is offered: the server refuses auto_heal and runs observe-only", () => {
  // POST /sentinel/run answers 422 for auto_heal=true: "this server runs
  // observe-only Sentinel passes and performs no repair, verification or
  // revert". A toggle that can only produce that refusal is not a mode, so
  // the panel offers no repair control and always runs the observe pass.
  assert.doesNotMatch(section, /Run repair pass/);
  assert.doesNotMatch(section, /Repair mode/);
  assert.doesNotMatch(section, /setAutoHeal/);
  assert.match(section, /Run Sentinel pass \(observe-only\)/);
  assert.match(section, /await runSentinelPass\(false\)/);
});

test("the safety model states observe-only: no repair, verification or revert", () => {
  assert.match(section, /performs no repair, verification or revert/);
  assert.match(section, /escalated, never guessed at/);
  // The old paragraph promised a checkpoint/bounded-fix/verify/revert cycle
  // the server does not have.
  assert.doesNotMatch(section, /checkpoints the files/);
  assert.doesNotMatch(section, /reverts anything that comes back red/);
  assert.doesNotMatch(section, /An observe pass registers no repair\s+strategy at all/);
});

test("the page never claims a repair happened", () => {
  assert.doesNotMatch(section, /autonomous repair loop/i);
  assert.doesNotMatch(section, /what it repaired/);
  assert.doesNotMatch(section, /reports what it actually repaired/);
  assert.match(section, /observe-only/);
});

/* ── Signals: same ledger-record shape ───────────────────────────────── */

test("signal rows read the ledger body", async () => {
  respond(() => ({
    signals: [
      {
        id: "signal_01",
        collection: "sentinel_signal",
        state: "open",
        version: 1,
        body: { kind: "queue_starvation", severity: "high", subject: "job_1", detail: "next_run_at is in the past", report_id: "report_1", at: "2026-12-18T09:00:00Z" },
        created_at: "2026-12-18T09:00:00Z",
        updated_at: "2026-12-18T09:00:00Z",
      },
    ],
    count: 1,
  }));
  const signals = await sentinel.getSentinelSignals();
  assert.equal(calls[0].path, "/autonomy/sentinel/signals");
  assert.equal(signals.count, 1);
  assert.equal(signals.signals[0].id, "signal_01");
  assert.equal(signals.signals[0].state, "open");
  assert.equal(signals.signals[0].kind, "queue_starvation");
  assert.equal(signals.signals[0].severity, "high");
  assert.equal(signals.signals[0].detail, "next_run_at is in the past");
});

/* ── Every read fails alone ───────────────────────────────────────────── */

test("no single Promise.all blanks a panel that answered", () => {
  // Six panels, independent loads. One Promise.all would let one unreadable
  // store present itself as an entirely empty plane.
  const panels = section.match(/function \w+Panel\(/g) ?? [];
  assert.ok(panels.length >= 5, `expected the panels to load independently, found ${panels.length}`);
  assert.doesNotMatch(section, /Promise\.all\(/);
  assert.doesNotMatch(section, /Promise\.allSettled\(\[/);
});

test("each read names itself when it fails", () => {
  assert.match(section, /Sentinel analytics unavailable/);
  assert.match(section, /Fault-kind registry unavailable/);
  assert.match(section, /Sentinel handoffs unavailable/);
  assert.match(section, /Sentinel report journal unreadable/);
  assert.match(section, /Signal collection failed/);
});

test("an unreadable store is never rendered as an empty queue", () => {
  // The shared ledger boundary treats a missing value plus an error as an
  // unavailable read before the queue's empty state can render.
  assert.match(
    section,
    /<LedgerPanel[\s\S]*?value=\{rows\}[\s\S]*?error=\{error\}[\s\S]*?unavailableMessage=\{\(e\) => `Sentinel handoffs unavailable: \$\{e\}`\}/,
  );
  assert.match(section, /Nothing is waiting on a human/);
  assert.match(sectionShell, /error=\{!props\.value && props\.error \? props\.unavailableMessage\(props\.error\) : null\}/);
});

/* ── Nothing is painted optimistically ────────────────────────────────── */

test("no panel writes state from a click without a server round-trip", () => {
  assert.match(section, /const result =\s*verb === "acknowledge"/);
  assert.match(section, /props\.onNotice\(result\.note/);
  assert.match(section, /await load\(\)/);
});

test("the client's only writes are the run pass and the handoff decision", () => {
  assert.equal((client.match(/send</g) ?? []).length, 2, "exactly two write call sites");
  assert.match(client, /send<Record<string, unknown>>\("\/autonomy\/sentinel\/run"/);
  assert.match(
    client,
    /send<Record<string, unknown>>\(\s*`\/autonomy\/sentinel\/escalations\/\$\{encodeURIComponent\(escalationId\)\}\/\$\{verb\}`/,
  );
});

test("the panel is otherwise read-only", () => {
  // It observes, it runs a pass, and it records a human decision. It does not
  // cancel, resume or replay a run.
  for (const forbidden of ["cancelRun", "resumeRun", "replayRun", "deleteThread"]) {
    assert.doesNotMatch(section, new RegExp(forbidden));
  }
});

test("the panel's claims come from the client's helpers, not a second copy", () => {
  for (const helper of [
    "analyticsHealthView",
    "kindEvidenceLine",
    "severityTone",
    "handoffStateTone",
    "failureText",
  ]) {
    assert.match(section, new RegExp(`${helper}\\(`), `the section must call ${helper}`);
  }
});
