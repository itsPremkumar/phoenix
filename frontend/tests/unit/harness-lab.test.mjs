import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { rewriteLibImports } from "../support/transitive-import-stubs.mjs";

/*
 * Harness Lab client contract (`lib/harness-lab.ts`).
 *
 * Three things are pinned here, and all three are honesty rather than shape:
 *
 *  1. **Absent is `null`, never `0`, `""` or `false`, and a missing list is
 *     `null`, never `[]`.** The router refuses to answer an unreadable store
 *     with a body of zeros, so a mapper here that reached for `?? 0` would undo
 *     that from the other side and hand the view "nothing was recorded" when
 *     the truth is "we did not look".
 *  2. **The client calls the routes that exist.** Each recorded call is
 *     compared against the exact path and verb, including the query windows the
 *     router declares, so a renamed or repointed route fails here rather than
 *     at runtime.
 *  3. **Local refusals happen before a request.** A text out of bounds or an
 *     approval kind outside the privileged-kind vocabulary is refused locally
 *     with the bound named, and the recorded-call list proves nothing went out.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const toDataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;
const transpile = (source, extra = {}) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, ...extra },
  }).outputText;

/* ── Recorded transport ────────────────────────────────────────────────── */

const calls = [];
const responses = {};

/*
 * The stub reads its state off `globalThis` rather than closing over module
 * locals: a `data:` URL module has no importable binding for them, and a
 * closure over locals defined in *this* module would capture a different array
 * than the one the assertions read.
 *
 * `errMsg` mirrors the real helper's generic 401/403/404 sentences, so the
 * `failureText` tests can tell "kept the server's words" from "fell back to
 * the shared paraphrase".
 */
const httpStub = toDataUrl(`
export async function get(path, timeoutMs) {
  globalThis.__calls.push({ path, method: "GET", body: undefined });
  const entry = globalThis.__responses["GET " + path];
  if (!entry) throw new Error("no recorded response for GET " + path);
  if (entry.reject) throw new Error(entry.reject);
  return entry.body;
}
export async function send(path, method, payload) {
  globalThis.__calls.push({ path, method, body: payload });
  const entry = globalThis.__responses[method + " " + path];
  if (!entry) throw new Error("no recorded response for " + method + " " + path);
  if (entry.reject) throw new Error(entry.reject);
  return entry.body;
}
export function errMsg(err) {
  if (err instanceof Error) {
    const status = typeof err.status === "number" ? err.status : 0;
    if (status === 0) return err.message;
    if (status === 401) return "Not allowed — this action needs different permissions.";
    if (status === 403) return "Not allowed — this action needs admin rights or a feature flag.";
    if (status === 404) return "Not found — it may have been deleted.";
    return err.message;
  }
  return "Something went wrong.";
}
export const REASON_MIN_LENGTH = 1;
export const REASON_MAX_LENGTH = 2000;
export function failureText(err, options) {
  if (err instanceof Error) {
    const status = err.status;
    if (options && options.verbatimStatus === "http-error") {
      if (typeof status === "number" && status >= 400) return err.message;
    } else if (err.message && typeof status === "number") return err.message;
  }
  return errMsg(err);
}
export function clampLimit(limit, fallback, max) {
  if (typeof limit !== "number" || !Number.isFinite(limit)) return fallback;
  return Math.min(max, Math.max(1, Math.round(limit)));
}
export function assertReason(reason, options) {
  const label = (options && options.label) || "reason";
  const maxLength = options && options.maxLength !== undefined ? options.maxLength : REASON_MAX_LENGTH;
  const minLength = options && options.minLength !== undefined ? options.minLength : 0;
  if (minLength > 0) {
    if (reason.length < minLength || reason.length > maxLength) throw new Error(label + " must be " + minLength + "–" + maxLength + " characters (got " + reason.length + ")");
    return;
  }
  if (reason.length > maxLength) throw new Error(label + " must be at most " + maxLength + " characters (got " + reason.length + ")");
}
`);

const source = read("../../src/lib/harness-lab.ts");
const harnessUrl = toDataUrl(rewriteLibImports(transpile(source), { "./http": httpStub }));

globalThis.__calls = calls;
globalThis.__responses = responses;

const harness = await import(harnessUrl);

function record(key, outcome) {
  responses[key] = outcome;
}

function lastCall() {
  return calls[calls.length - 1];
}

function resetCalls() {
  calls.length = 0;
}

/** An `ApiError`-shaped failure: numeric status plus the server's own text. */
function apiFailure(status, message) {
  return Object.assign(new Error(message), { status });
}

/* ── Fixtures ──────────────────────────────────────────────────────────── */

// The real `GET /harness/status` envelope (parity harness router):
// `{backend, counts: {collection: n}, active_bundle: <bundle id or null>}`.
const STATUS = {
  backend: "surrealdb",
  counts: { harness_bundle: 4, harness_candidate: 2, harness_experience: 3, harness_run_control: 5 },
  active_bundle: "bundle_1",
};

const RUN_ROW = {
  run_id: "run_1",
  created_at: "2026-10-01T09:00:00+00:00",
  updated_at: "2026-10-01T09:05:00+00:00",
  stage: "blocked",
  mode: "sequential",
  created_by: "admin",
  task_fingerprint: "fp_1",
  task_type: "general",
  outcome: "improve retrieval",
  base_bundle_id: "",
  successor_bundle_id: null,
  blocked_reason: "no executor is wired",
  error: null,
  cancel_requested: false,
  resumable: true,
  counts: { checkpoints: 1, proposals: 0, validations: 0, accepted_validations: 0, probes: 0, contrasts: 0, experiences: 0 },
  notes: ["parked naming the missing collaborator"],
};

const RUN_RECORD = {
  run_id: "run_1",
  stage: "blocked",
  mode: "sequential",
  created_at: "2026-10-01T09:00:00+00:00",
  updated_at: "2026-10-01T09:05:00+00:00",
  created_by: "admin",
  base_bundle_id: "",
  successor_bundle_id: null,
  task: { task: "make retrieval better", outcome: "fewer retries", task_type: "general", task_fingerprint: "fp_1" },
  blocked_reason: "no executor is wired",
  cancel_reason: null,
  cancel_requested: false,
  error: null,
  notes: ["parked"],
  history: [{ event: "stage_blocked", stage: "blocked", at: "2026-10-01T09:05:00+00:00", reason: "no executor" }],
  checkpoints: { snapshotting: { stage_key: "k1" } },
  proposals: [{}],
  validations: [],
  probe_outcomes: [],
  contrasts: [],
  experiences: [],
  budget_state: { spent_model_calls: 0 },
  composition: {},
  deliverable: {},
  compatibility: { alpha_runtime_version: "1.0", tool_schema_version: "2", policy_version: "3" },
};

const JOURNAL_LINE = {
  event: "stage_blocked",
  at: "2026-10-01T09:05:00+00:00",
  stage: "blocked",
  reason: "no executor is wired",
  run_id: "run_1",
  candidate_id: "cand_1",
};

// One `record_json` bundle as the ledger stores it.
const BUNDLE_RAW = {
  id: "bundle_1",
  collection: "harness_bundle",
  state: "draft",
  version: 3,
  body: {
    label: "baseline",
    contents: { "prompts/agent.md": "be precise", "tools/list.json": { tools: ["search"] } },
    notes: null,
  },
  created_at: "2026-10-01T09:01:00+00:00",
  updated_at: "2026-10-01T09:02:00+00:00",
};

// The real `GET /harness/promotions` envelope: promoted bundle records, the
// active id and the activation history.
const PROMOTIONS = {
  promotions: [
    {
      id: "b1",
      collection: "harness_bundle",
      state: "promoted",
      version: 2,
      body: { label: "candidate", contents: {}, notes: null },
      created_at: "2026-10-01T09:00:00+00:00",
      updated_at: "2026-10-01T10:00:00+00:00",
    },
  ],
  count: 1,
  active: "b1",
  history: [{ bundle_id: "b0", replaced_by: "b1", at: "2026-10-01T10:01:00+00:00" }],
};

const EXPERIENCE_RAW = {
  experience_id: "e1",
  title: "tool guidance beats prompt text",
  lesson: "name the tool in the reminder rather than adding prose",
  finding: "benefit",
  scope: "task_type",
  task_type: "general",
  status: "active",
  domain_tags: ["retrieval"],
  component_kinds: ["prompt"],
  run_ids: ["run_1"],
  benefit: "fewer retries",
  counter_evidence: null,
  created_at: "2026-10-01T11:00:00+00:00",
  last_reviewed_at: null,
  review_condition: null,
  expires_at: null,
  superseded_by: null,
  staleness: [],
};

/* ── Routes and verbs ──────────────────────────────────────────────────── */

test("the approval-kind vocabulary is the server's two privileged kinds", () => {
  assert.deepEqual([...harness.HARNESS_APPROVAL_KINDS], ["scripts", "middleware"]);
});

test("status reads /harness/status", async () => {
  resetCalls();
  record("GET /harness/status", { body: STATUS });
  const mapped = await harness.fetchHarnessStatus();
  assert.equal(lastCall().path, "/harness/status");
  assert.equal(lastCall().method, "GET");
  assert.equal(lastCall().body, undefined);
  assert.equal(mapped.store.counts.bundles, 4);
  assert.equal(mapped.active_bundle.bundle_id, "bundle_1");
});

test("the unfiltered run list carries the server's default limit", async () => {
  resetCalls();
  record("GET /harness/runs?limit=50", { body: { runs: [RUN_ROW], unreadable: [], complete: true, durability: "d" } });
  const mapped = await harness.fetchHarnessRuns();
  assert.equal(lastCall().path, "/harness/runs?limit=50");
  assert.equal(lastCall().method, "GET");
  assert.equal(mapped.runs.length, 1);
});

test("a garbage run limit falls back to the server default; a bound is clamped onto the route's window", () => {
  assert.equal(harness.clampRunLimit(undefined), 50);
  assert.equal(harness.clampRunLimit(null), 50);
  assert.equal(harness.clampRunLimit(Number.NaN), 50);
  assert.equal(harness.clampRunLimit(0), 1, "ge=1 is the route's floor");
  assert.equal(harness.clampRunLimit(501), 500, "le=500 is the route's ceiling");
  assert.equal(harness.clampEventLimit(undefined), 500);
  assert.equal(harness.clampEventLimit(5000), 2000);
  assert.equal(harness.clampExperienceLimit(undefined), 100);
  assert.equal(harness.clampBudgetLimit(undefined), 200);
  assert.equal(harness.clampBudgetLimit(2001), 2000);
});

test("start POSTs the task contract, shaping only the fields that were provided", async () => {
  resetCalls();
  // The real `create_run` answer: the run-control ledger record, flat.
  record("POST /harness/runs", {
    body: {
      id: "run_1",
      collection: "harness_run_control",
      state: "running",
      version: 1,
      body: { run_id: "run_1", bundle_id: "b1", note: null },
      created_at: "2026-10-01T09:00:00+00:00",
      updated_at: "2026-10-01T09:00:00+00:00",
    },
  });
  const receipt = await harness.startHarnessRun({
    task: "make retrieval better",
    outcome: "fewer retries",
    domain_tags: ["retrieval"],
    task_type: "general",
  });
  assert.equal(lastCall().path, "/harness/runs");
  assert.equal(lastCall().method, "POST");
  assert.deepEqual(lastCall().body, {
    task: "make retrieval better",
    outcome: "fewer retries",
    domain_tags: ["retrieval"],
    task_type: "general",
  });
  assert.equal(receipt.run_id, "run_1");
  assert.equal(receipt.stage, "running");
  assert.equal(receipt.resumable, null, "the create route reports no resumable flag");
});

test("a caller cannot choose the task fingerprint the server salts", async () => {
  resetCalls();
  record("POST /harness/runs", { body: { id: "run_1", state: "running", body: { run_id: "run_1" } } });
  await harness.startHarnessRun({ task: "t", outcome: "o", task_fingerprint: "chosen" });
  assert.equal("task_fingerprint" in lastCall().body, false, "the fingerprint is server-computed; a caller-supplied one must not travel");
});

test("run detail reads one run by id, percent-encoded", async () => {
  resetCalls();
  record("GET /harness/runs/run_1", { body: { run: RUN_RECORD, events: [JOURNAL_LINE], unreadable_event_lines: [], resumable: true, next_stage: "baseline_running", durability: "d" } });
  const mapped = await harness.fetchHarnessRun("run_1");
  assert.equal(lastCall().path, "/harness/runs/run_1");
  assert.equal(lastCall().method, "GET");
  assert.equal(mapped.run.run_id, "run_1");
  assert.equal(mapped.events[0].extra.candidate_id, "cand_1");

  record("GET /harness/runs/weird%2Fid", { body: { run: null, events: [], unreadable_event_lines: [], resumable: null, next_stage: null, durability: null } });
  await harness.fetchHarnessRun("weird/id");
  assert.equal(lastCall().path, "/harness/runs/weird%2Fid");
});

test("the events route carries its own limit window", async () => {
  resetCalls();
  record("GET /harness/runs/run_1/events?limit=500", { body: { run_id: "run_1", run_record_present: true, stage: "blocked", events: [JOURNAL_LINE], unreadable: [], limit: 500 } });
  const mapped = await harness.fetchHarnessRunEvents("run_1");
  assert.equal(lastCall().path, "/harness/runs/run_1/events?limit=500");
  assert.equal(mapped.run_record_present, true);
  assert.equal(mapped.limit, 500);
});

test("resume POSTs an empty body and maps the flat ledger record", async () => {
  resetCalls();
  // The real answer: `record_with_events_json` - id/state/body at the top level, no `run` wrapper.
  record("POST /harness/runs/run_1/resume", {
    body: {
      id: "run_1",
      collection: "harness_run_control",
      state: "resumed",
      version: 4,
      body: { run_id: "run_1" },
      created_at: "2026-10-01T09:00:00+00:00",
      updated_at: "2026-10-01T09:06:00+00:00",
      events: [],
    },
  });
  const receipt = await harness.resumeHarnessRun("run_1");
  assert.equal(lastCall().path, "/harness/runs/run_1/resume");
  assert.equal(lastCall().method, "POST");
  assert.deepEqual(lastCall().body, {});
  assert.equal(receipt.run_id, "run_1");
  assert.equal(receipt.stage, "resumed", "the record state is the stage the route answered");
  assert.equal(receipt.resumable, null, "the route sends no resumable flag");
  assert.equal(receipt.next_stage, null, "the route sends no next stage");
});

test("cancel POSTs {} when no reason is given and {reason} when one is", async () => {
  resetCalls();
  record("POST /harness/runs/run_1/cancel", {
    body: {
      id: "run_1",
      collection: "harness_run_control",
      state: "cancelled",
      version: 5,
      body: { run_id: "run_1", cancel_reason: "operator request", cancelled_at: "2026-10-01T09:07:00+00:00" },
      created_at: "2026-10-01T09:00:00+00:00",
      updated_at: "2026-10-01T09:07:00+00:00",
      events: [],
    },
  });
  const receipt = await harness.cancelHarnessRun("run_1");
  assert.equal(lastCall().path, "/harness/runs/run_1/cancel");
  assert.equal(lastCall().method, "POST");
  assert.deepEqual(lastCall().body, {}, "an empty reason must not override the server's own default");
  assert.equal(receipt.run_id, "run_1");
  assert.equal(receipt.cancel_requested, true, "the record state is cancelled");
  assert.equal(receipt.applied_at_next_boundary, null, "the ledger route applies it immediately and reports no boundary flag");
  assert.match(receipt.note, /now cancelled \(reason: operator request\)/);

  resetCalls();
  // The no-op answer for an already cancelled record.
  record("POST /harness/runs/run_1/cancel", { body: { run_id: "run_1", state: "cancelled", changed: false } });
  const again = await harness.cancelHarnessRun("run_1", "operator is stopping the cycle");
  assert.deepEqual(lastCall().body, { reason: "operator is stopping the cycle" });
  assert.match(again.note, /already cancelled/);
});

test("bundles list and one bundle read their paths", async () => {
  resetCalls();
  record("GET /harness/bundles", { body: { bundles: [BUNDLE_RAW], count: 1 } });
  const list = await harness.fetchHarnessBundles();
  assert.equal(lastCall().path, "/harness/bundles");
  assert.equal(list.bundles[0].bundle_id, "bundle_1");
  assert.equal(list.bundles[0].promotion_state, "draft");
  assert.equal(list.bundles[0].component_count, 2);
  assert.equal(list.active_bundle, null, "the route sends no pointer; null is not an empty pointer");

  resetCalls();
  record("GET /harness/bundles/bundle_1", {
    body: { ...BUNDLE_RAW, events: [{ event_id: "e1", seq: 1, kind: "bundle_created", body: {}, at: "2026-10-01T09:02:00+00:00" }] },
  });
  const detail = await harness.fetchHarnessBundle("bundle_1");
  assert.equal(lastCall().path, "/harness/bundles/bundle_1");
  assert.equal(detail.bundle.bundle_id, "bundle_1");
  assert.equal(detail.components.length, 2, "the stored contents map is projected as component bodies");
  assert.equal(detail.components[0].component_id, "prompts/agent.md");
  assert.equal(detail.components[0].content, "be precise");
  assert.equal(detail.components[1].content, JSON.stringify({ tools: ["search"] }));
  assert.equal(detail.redactions, null, "the route redacts nothing and claims nothing");
  assert.equal(detail.note, null);
});

test("the diff path carries base and include_contents only when set", async () => {
  resetCalls();
  record("GET /harness/bundles/b1/diff", { body: { bundle_id: "b1", against: "b0", diff: { added: [], removed: [], changed: [] } } });
  await harness.fetchHarnessBundleDiff("b1");
  assert.equal(lastCall().path, "/harness/bundles/b1/diff");

  resetCalls();
  record("GET /harness/bundles/b1/diff?base=b0&include_contents=false", {
    body: { bundle_id: "b1", against: null, diff: { added: [{ key: "x", value: 1 }], removed: [], changed: [] }, note: "no active bundle; the diff is against an empty baseline" },
  });
  const detail = await harness.fetchHarnessBundleDiff("b1", { base: "b0", includeContents: false });
  assert.equal(lastCall().path, "/harness/bundles/b1/diff?base=b0&include_contents=false");
  assert.equal(detail.diff.base_bundle_id, null, "against:null is no baseline, not a fabricated id");
  assert.deepEqual(detail.diff.added, ["x"]);
  assert.equal(detail.note, "no active bundle; the diff is against an empty baseline");
});

test("an empty diff is still a valid answer, not a failure", async () => {
  resetCalls();
  record("GET /harness/bundles/b1/diff", {
    body: {
      bundle_id: "b1",
      against: "b0",
      diff: { added: [], removed: [], changed: [{ key: "c1", from: "a", to: "b" }] },
    },
  });
  const detail = await harness.fetchHarnessBundleDiff("b1");
  assert.deepEqual(detail.diff.added, []);
  assert.equal(detail.diff.modified[0].component_id, "c1");
  assert.equal(detail.diff.unchanged, null, "the route reports no unchanged list; [] would be a claim");
  assert.equal(detail.diff.base_bundle_id, "b0");
  assert.equal(detail.diff.candidate_bundle_id, "b1");
});

test("experience filters reach the query string and empties are omitted", async () => {
  resetCalls();
  record("GET /harness/experiences?limit=100", { body: { experiences: [], unreadable: [], complete: true, total: 0, limit: 100 } });
  await harness.fetchHarnessExperiences();
  assert.equal(lastCall().path, "/harness/experiences?limit=100");

  resetCalls();
  const path = harness.buildExperiencesPath({ task_type: "general", scope: "", status: "active", domain_tag: ["retrieval", ""], limit: 7 });
  assert.ok(!path.includes("scope="), "an empty filter is omitted, never sent as a bare key");
  const params = new URLSearchParams(path.slice(path.indexOf("?") + 1));
  assert.equal(params.get("task_type"), "general");
  assert.equal(params.get("status"), "active");
  assert.deepEqual(params.getAll("domain_tag"), ["retrieval"]);
  assert.equal(params.get("limit"), "7");
});

test("experience detail and promotions read their paths", async () => {
  resetCalls();
  record("GET /harness/experiences/e1", { body: { metadata: EXPERIENCE_RAW, markdown: "# lesson", staleness: ["expires_at passed"], redactions: [] } });
  const detail = await harness.fetchHarnessExperience("e1");
  assert.equal(lastCall().path, "/harness/experiences/e1");
  assert.equal(detail.experience.experience_id, "e1");
  assert.deepEqual(detail.staleness, ["expires_at passed"]);

  resetCalls();
  record("GET /harness/promotions", { body: PROMOTIONS });
  const promotions = await harness.fetchHarnessPromotions();
  assert.equal(lastCall().path, "/harness/promotions");
  assert.equal(promotions.ladder, null, "the route sends no ladder; the client never pins one");
  assert.equal(promotions.pointer.bundle_id, "b1");
  assert.equal(promotions.pointer.previous_bundle_id, "b0", "the previous pointer is the active bundle's last history entry");
  assert.equal(promotions.pointer.activated_at, "2026-10-01T10:01:00+00:00");
  assert.deepEqual(promotions.events.map((event) => event.event).sort(), ["activated", "promoted"]);
  assert.equal(promotions.events.find((event) => event.event === "promoted").bundle_id, "b1");
  assert.equal(promotions.events.find((event) => event.event === "activated").previous_bundle_id, "b0");
  assert.equal(promotions.events[0].granted, null, "the route records no granted approvals");
});

test("approve promotes through the real activation route and says so", async () => {
  resetCalls();
  // The real `activate` answer after a swap.
  record("POST /harness/active/b1/activate", { body: { active: "b1", previous: "b0" } });
  const receipt = await harness.approveHarnessCandidate("b1", { reason: "looks good", approvals: ["scripts"] });
  assert.equal(lastCall().path, "/harness/active/b1/activate", "the candidates collection has no creating route; activation is the bundle's promotion route");
  assert.equal(lastCall().method, "POST");
  assert.deepEqual(lastCall().body, { reason: "looks good" }, "activation reads only a reason");
  assert.equal(receipt.approved, true);
  assert.equal(receipt.bundle_id, "b1");
  assert.match(receipt.note, /Promotion applied, not merely recorded/);
  assert.match(receipt.note, /moved from b0 to b1/);
  assert.match(receipt.note, /scripts.*ignored/, "granted approvals are disclosed as not applied");

  resetCalls();
  record("POST /harness/active/b1/activate", { body: { active: "b1", changed: false } });
  const noop = await harness.approveHarnessCandidate("b1");
  assert.deepEqual(lastCall().body, {}, "an empty reason is omitted, not sent as an empty override");
  assert.equal(noop.approved, false);
  assert.match(noop.note, /already active/);
});

test("reject, activate and rollback map the routes' real answers", async () => {
  resetCalls();
  // `reject_candidate` answers with the candidate's ledger record.
  record("POST /harness/candidates/cand_1/reject", {
    body: {
      id: "cand_1",
      collection: "harness_candidate",
      state: "rejected",
      version: 2,
      body: { bundle_id: "b1" },
      created_at: "2026-10-01T09:00:00+00:00",
      updated_at: "2026-10-01T09:05:00+00:00",
    },
  });
  const rejection = await harness.rejectHarnessCandidate("cand_1", "not supported by the evidence");
  assert.equal(lastCall().path, "/harness/candidates/cand_1/reject");
  assert.deepEqual(lastCall().body, { reason: "not supported by the evidence" });
  assert.equal(rejection.rejected, true);
  assert.equal(rejection.bundle_id, "b1", "the bundle id is in the candidate record's body");
  assert.equal(rejection.promotion_state, "rejected", "the candidate state is shown verbatim");

  resetCalls();
  record("POST /harness/active/b1/activate", { body: { active: "b1", previous: "b0" } });
  const activation = await harness.activateHarnessBundle("b1", "operator activation");
  assert.equal(lastCall().path, "/harness/active/b1/activate");
  assert.deepEqual(lastCall().body, { reason: "operator activation" });
  assert.equal(activation.activated, true);
  assert.equal(activation.bundle_id, "b1");
  assert.equal(activation.previous_bundle_id, "b0");
  assert.match(activation.note, /moved from b0 to b1/);

  resetCalls();
  record("POST /harness/active/b1/rollback", { body: { active: "b0", rolled_back_from: "b1" } });
  const rollback = await harness.rollbackHarnessBundle("b1");
  assert.equal(lastCall().path, "/harness/active/b1/rollback");
  assert.deepEqual(lastCall().body, {}, "an empty reason must not override the server's own default");
  assert.equal(rollback.rolled_back, true);
  assert.equal(rollback.restored_bundle_id, "b0");
  assert.equal(rollback.from_bundle_id, "b1");
});

test("budgets project the recorded budget and keep every key the route sends", async () => {
  resetCalls();
  // The real configured answer: {configured, budget, record}.
  record("GET /harness/budgets?limit=200", {
    body: {
      configured: true,
      budget: { max_model_calls: 40 },
      record: { id: "budget", version: 3, updated_at: "2026-10-01T09:00:00+00:00" },
    },
  });
  const mapped = await harness.fetchHarnessBudgets();
  assert.equal(lastCall().path, "/harness/budgets?limit=200");
  assert.deepEqual(mapped.ceilings, { max_model_calls: 40 }, "the stored budget body is the ceilings");
  assert.equal(mapped.measured_model_calls, null, "the route sends no measured call count");
  assert.equal(mapped.ledger, null, "the route sends no ledger rows");
  assert.match(mapped.note, /version 3/);

  resetCalls();
  // The real unconfigured answer: {configured, reason, runs, detail}.
  record("GET /harness/budgets?run_id=run_1&limit=5", {
    body: {
      configured: false,
      reason: "no harness budget has been recorded for this owner",
      runs: 2,
      detail: "record a budget at collection `harness_budget` id `budget` to enforce one",
    },
  });
  const absent = await harness.fetchHarnessBudgets({ run_id: "run_1", limit: 5 });
  assert.equal(lastCall().path, "/harness/budgets?run_id=run_1&limit=5");
  assert.equal(absent.ceilings, null, "no budget recorded is not an empty ceiling set");
  assert.match(absent.note, /no harness budget has been recorded/);
  assert.match(absent.note, /2 run-control record/);
  assert.match(absent.note, /harness_budget/);
});

/* ── Mapping: absent is null, never zero and never [] ──────────────────── */

test("a run row maps every reported field verbatim", () => {
  const mapped = harness.mapRunRow(RUN_ROW);
  assert.equal(mapped.run_id, "run_1");
  assert.equal(mapped.stage, "blocked");
  assert.equal(mapped.resumable, true);
  assert.equal(mapped.blocked_reason, "no executor is wired");
  assert.equal(mapped.cancel_requested, false);
  assert.deepEqual(mapped.counts, RUN_ROW.counts);
  assert.deepEqual(mapped.notes, RUN_ROW.notes);
});

test("an absent field on a run row is null and an absent counts block is null", () => {
  const mapped = harness.mapRunRow({ run_id: "run_x", stage: "queued" });
  assert.equal(mapped.resumable, null, "false would claim the server answered 'no'");
  assert.equal(mapped.cancel_requested, null);
  assert.equal(mapped.counts, null, "{} would claim every counter was measured as zero");
  assert.equal(mapped.notes, null, "[] would claim the server sent an empty note list");
  assert.equal(mapped.task_type, null);
});

test("a counts block with one non-numeric value is unreadable, not partial", () => {
  assert.equal(harness.mapRunRow({ ...RUN_ROW, counts: { ...RUN_ROW.counts, probes: "two" } }).counts, null);
  assert.equal(harness.mapRunRow({ ...RUN_ROW, counts: [] }).counts, null);
});

test("an unknown stage string is preserved verbatim", () => {
  assert.equal(harness.mapRunRow({ ...RUN_ROW, stage: "teleported" }).stage, "teleported");
});

test("status maps the ledger counts and the active pointer from the real envelope", () => {
  const mapped = harness.mapStatus(STATUS);
  assert.equal(mapped.enabled, null, "the route reports no feature flag");
  assert.equal(mapped.capability, null, "the route sends no capability row");
  assert.equal(mapped.store.readable, true, "the route only answers after the store listed");
  assert.deepEqual(mapped.store.counts, {
    harness_bundle: 4,
    harness_candidate: 2,
    harness_experience: 3,
    harness_run_control: 5,
    bundles: 4,
    runs: 5,
    experiences: 3,
  }, "raw collection counts are kept and aliased onto the labels the view renders");
  assert.equal(mapped.active_bundle.bundle_id, "bundle_1");
  assert.equal(mapped.active_bundle.manifest, null, "the route sends no manifest");
  assert.equal(mapped.active_bundle.manifest_error, null);
  assert.equal(mapped.promotion_policy, null);
});

test("an absent half of status is null, never a default claim", () => {
  const mapped = harness.mapStatus({});
  assert.equal(mapped.enabled, null, "false would claim the operator's setting");
  assert.equal(mapped.capability, null, "a missing capability row is not 'wiring complete'");
  assert.equal(mapped.store, null, "a missing counts block is not an empty store");
  assert.equal(mapped.active_bundle, null, "a missing pointer is not an active bundle");
  assert.equal(mapped.ceilings, null);
});

test("a counts block with a non-numeric value is unreadable, not partial", () => {
  assert.equal(harness.mapStatus({ counts: { harness_bundle: 1, harness_candidate: "two" } }).store.counts, null);
  assert.equal(harness.mapStatus({ counts: { harness_bundle: 1, harness_candidate: "two" } }).store.readable, null);
});

test("a bundle row reads the ledger record's id, state and stored contents", () => {
  const mapped = harness.mapBundleRow(BUNDLE_RAW);
  assert.equal(mapped.bundle_id, "bundle_1");
  assert.equal(mapped.promotion_state, "draft");
  assert.equal(mapped.created_at, "2026-10-01T09:01:00+00:00");
  assert.equal(mapped.component_count, 2, "the stored contents map is counted, not invented");
  assert.equal(mapped.source_run_id, null, "the record carries no provenance");
});

test("an absent body on a bundle row is null, not a fabricated identity", () => {
  const mapped = harness.mapBundleRow({ id: "b1", state: "promoted" });
  assert.equal(mapped.bundle_id, "b1");
  assert.equal(mapped.promotion_state, "promoted");
  assert.equal(mapped.component_count, null);
  assert.equal(mapped.components, null);
  assert.equal(mapped.parent_bundle_id, null);
});

test("the run record maps its task, history and counts", () => {
  const mapped = harness.mapRunRecord(RUN_RECORD);
  assert.equal(mapped.task_text, "make retrieval better");
  assert.equal(mapped.task_outcome, "fewer retries");
  assert.equal(mapped.task_fingerprint, "fp_1");
  assert.deepEqual(mapped.checkpoint_stages, ["snapshotting"]);
  assert.equal(mapped.proposal_count, 1);
  assert.equal(mapped.validation_count, 0);
  assert.equal(mapped.probe_outcome_count, 0);
  assert.equal(mapped.history[0].stage, "blocked");
  assert.deepEqual(mapped.budget_state, { spent_model_calls: 0 });
});

test("an absent run record half maps to null rather than an empty claim", () => {
  const mapped = harness.mapRunRecord({ run_id: "run_x" });
  assert.equal(mapped.checkpoint_stages, null, "[] would claim no checkpoint was taken");
  assert.equal(mapped.proposal_count, null, "0 would claim no proposal was authored");
  assert.equal(mapped.history, null);
  assert.equal(mapped.notes, null);
});

test("a journal line keeps known fields out of extra and keeps the rest verbatim", () => {
  const mapped = harness.mapEventRow(JOURNAL_LINE);
  assert.equal(mapped.event, "stage_blocked");
  assert.equal(mapped.stage, "blocked");
  assert.deepEqual(mapped.extra, { candidate_id: "cand_1" });
  assert.equal(harness.mapEventRow({}).extra, null, "no extra keys is null, not {}");
});

test("receipts read the flat ledger record the routes answer with", () => {
  const receipt = harness.mapRunReceipt({ id: "run_1", state: "resumed", body: { run_id: "run_1" } });
  assert.equal(receipt.run_id, "run_1");
  assert.equal(receipt.stage, "resumed");
  assert.equal(harness.mapRunReceipt({}).resumable, null);
  const cancel = harness.mapCancelReceipt({ state: "cancelled", body: { cancel_reason: "stop" } });
  assert.equal(cancel.cancel_requested, true);
  assert.equal(cancel.applied_at_next_boundary, null, "the route reports no boundary flag");
  assert.equal(cancel.note, "The run-control record is now cancelled (reason: stop).");
});

test("an experience's staleness is preserved, including its absence", () => {
  assert.deepEqual(harness.mapExperience(EXPERIENCE_RAW).staleness, []);
  assert.equal(harness.mapExperience({ experience_id: "e2" }).staleness, null, "a missing staleness list is not 'not stale'");
});

/* ── Local refusals happen before a request ────────────────────────────── */

test("a reason over the server bound is refused locally, naming the bound", () => {
  resetCalls();
  assert.throws(() => harness.assertReason("x".repeat(2001)), /2000 characters/);
  assert.doesNotThrow(() => harness.assertReason("x".repeat(2000)));
  assert.equal(calls.length, 0, "a local refusal must not send a request");
});

test("an approval kind outside the privileged vocabulary is refused locally", () => {
  resetCalls();
  assert.throws(() => harness.assertApprovalKinds(["permissions"]), /unknown approval kind "permissions"/);
  assert.doesNotThrow(() => harness.assertApprovalKinds(["scripts", "middleware"]));
  assert.equal(calls.length, 0);
});

test("a start with an empty or over-long text is refused before any request", async () => {
  resetCalls();
  await assert.rejects(() => harness.startHarnessRun({ task: "", outcome: "o" }), /task must be 1–20000 characters/);
  await assert.rejects(() => harness.startHarnessRun({ task: "t", outcome: "" }), /outcome must be 1–4000 characters/);
  await assert.rejects(() => harness.startHarnessRun({ task: "x".repeat(20001), outcome: "o" }), /task must be 1–20000 characters/);
  await assert.rejects(() => harness.startHarnessRun({ task: "t", outcome: "o", run_id: "x".repeat(129) }), /run_id must be 1–128 characters/);
  assert.equal(calls.length, 0);
});

test("an approve with a foreign approval kind is refused before any request", async () => {
  resetCalls();
  await assert.rejects(() => harness.approveHarnessCandidate("b1", { approvals: ["permissions"] }), /unknown approval kind/);
  await assert.rejects(() => harness.approveHarnessCandidate("b1", { reason: "x".repeat(2001) }), /2000 characters/);
  assert.equal(calls.length, 0);
});

/* ── failureText keeps a refusal verbatim ──────────────────────────────── */

test("a refusal that carries a status keeps the server's own sentence", () => {
  const refusal = apiFailure(409, "no operator approval is recorded for this candidate; record one with POST /api/harness/candidates/b1/approve first");
  assert.equal(harness.failureText(refusal), refusal.message, "errMsg would swap a 403/404 detail for a generic sentence; a promotion refusal's words are the answer");
  assert.equal(harness.failureText(apiFailure(404, "no harness bundle 'b1' is stored")), "no harness bundle 'b1' is stored");
  assert.equal(harness.failureText(apiFailure(503, "Harness improvement is disabled (config.yaml -> harness_improvement.enabled: false).")), "Harness improvement is disabled (config.yaml -> harness_improvement.enabled: false).");
});

test("a failure without a status falls back to the shared helper", () => {
  assert.equal(harness.failureText("boom"), "Something went wrong.");
  assert.equal(harness.failureText(new Error("network down")), "network down");
});

test("the client reaches the Gateway only through the shared transport", () => {
  assert.doesNotMatch(source, /\bfetch\s*\(/, "the client must use get/send from ./http");
  assert.match(source, /from "\.\/http"/);
});
