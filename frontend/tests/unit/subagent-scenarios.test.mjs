import assert from "node:assert/strict";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();
const mod = await import(moduleUrl("subagent-scenarios", { stubs: { "./http": stubUrl } }));
const { setHandler } = await import(stubUrl);

test("the catalogue reads the shadow policy instead of assuming it", async () => {
  setHandler((path, method) => {
    assert.equal(path, "/subagents/scenarios");
    assert.equal(method, "GET");
    return {
      shadow_default: true,
      scenarios: [
        {
          id: "direct",
          title: "Direct",
          summary: "s",
          dispatch: "none",
          requirements: [],
          estimated_children: 0,
          engine: "",
        },
      ],
    };
  });
  const catalogue = await mod.getScenarioCatalogue();
  assert.equal(catalogue.shadowDefault, true);
  assert.equal(catalogue.scenarios[0].dispatch, "none");
});

test("a catalogue with no shadow_default reads false, not true", async () => {
  setHandler(() => ({ scenarios: [] }));
  const catalogue = await mod.getScenarioCatalogue();
  assert.equal(
    catalogue.shadowDefault,
    false,
    "an unreported policy must not read as the permissive one",
  );
  assert.deepEqual(catalogue.scenarios, []);
});

test("a malformed scenario row is dropped rather than half-rendered", async () => {
  setHandler(() => ({
    shadow_default: true,
    scenarios: [{ title: "no id" }, null, { id: "direct", dispatch: "none" }],
  }));
  const catalogue = await mod.getScenarioCatalogue();
  assert.equal(catalogue.scenarios.length, 1);
  assert.equal(catalogue.scenarios[0].id, "direct");
  assert.equal(catalogue.scenarios[0].summary, "", "an absent summary is empty, not invented");
});

test("the plan route sends only the count it reads", async () => {
  setHandler((path, method, payload) => {
    assert.equal(path, "/subagents/plan");
    assert.equal(method, "POST");
    assert.deepEqual(
      payload,
      {},
      "prompt, capabilities and budget are ignored by the route, so they are not sent",
    );
    return { planned: 3, spawned: false, roles: ["researcher", "coder", "reviewer"] };
  });
  await mod.previewExecutionPlan({
    prompt: "audit this",
    delegationEnabled: true,
    arena: true,
    council: false,
    workflow: null,
    childBudget: 4,
    scenario: "tournament",
  });
});

test("an explicit count is the one thing forwarded to the route", async () => {
  setHandler((_path, _method, payload) => {
    assert.deepEqual(payload, { count: 5 });
    return { planned: 5, spawned: false, roles: [] };
  });
  await mod.previewExecutionPlan({ count: 5 });
});

test("the fixed role plan is rendered from the fields the route sends", async () => {
  setHandler(() => ({ planned: 3, spawned: false, roles: ["researcher", "coder", "reviewer"] }));
  const plan = await mod.previewExecutionPlan({ prompt: "x", delegationEnabled: true });
  assert.equal(plan.scenario, "subagents");
  assert.equal(plan.dispatch, "subagents");
  assert.equal(plan.estimatedChildren, 3);
  assert.equal(plan.admittedChildren, 3);
  assert.equal(plan.planned, 3);
  assert.deepEqual(plan.roles, ["researcher", "coder", "reviewer"]);
  assert.match(plan.reason, /researcher, coder, reviewer/);
  assert.equal(plan.spawned, false);
  assert.equal(plan.shadow, true, "spawned:false means nothing executed, so the plan is a preview");
  assert.equal(plan.isExecutable, null, "spawned is not an executability claim");
});

test("a stub answer with no roles is never rendered as an empty preview", async () => {
  setHandler(() => ({ planned: 2, spawned: false }));
  const plan = await mod.previewExecutionPlan({});
  assert.equal(plan.reason, "no roles were reported");
  assert.ok(plan.degradations.includes(mod.STUB_PLAN_DISCLOSURE));
  assert.equal(mod.planIsNoteworthy(plan), true);
});

test("a count that disagrees with the role list is disclosed", async () => {
  setHandler(() => ({ planned: 1, spawned: false, roles: ["researcher", "coder", "reviewer"] }));
  const plan = await mod.previewExecutionPlan({ count: 1 });
  assert.ok(
    plan.degradations.some((line) => /3 roles for 1 planned subagent/.test(line)),
    "the mismatch is named rather than silently showing three roles for one child",
  );
});

test("an unrecognised plan body does not throw and still discloses the stub", async () => {
  setHandler(() => null);
  const plan = await mod.previewExecutionPlan({});
  assert.equal(plan.scenario, "direct");
  assert.equal(plan.reason, "");
  assert.equal(plan.planned, 0);
  assert.deepEqual(plan.roles, []);
  assert.equal(plan.spawned, null);
  assert.equal(plan.shadow, null, "an unsent spawned field is unknown, not false");
  assert.equal(mod.planIsNoteworthy(plan), true, "the stub disclosure is always worth showing");
});

test("the headline names the planned count", async () => {
  setHandler(() => ({ planned: 3, spawned: false, roles: ["researcher"] }));
  assert.equal(mod.planHeadline(await mod.previewExecutionPlan({})), "Planned: 3 subagents");
  setHandler(() => ({ planned: 1, spawned: false, roles: ["researcher"] }));
  assert.equal(mod.planHeadline(await mod.previewExecutionPlan({})), "Planned: 1 subagent");
  setHandler(() => ({ planned: 0, spawned: false, roles: [] }));
  assert.equal(mod.planHeadline(await mod.previewExecutionPlan({})), "No delegation planned");
});

// --- planIsNoteworthy: a regression for a bug found by a live browser check ---

const _plan = (over) => ({
  scenario: "direct",
  dispatch: "none",
  reason: "",
  estimatedChildren: 0,
  admittedChildren: 0,
  considered: [],
  degradations: [],
  shadow: null,
  isExecutable: null,
  perceivedTier: null,
  complexity: null,
  roles: [],
  planned: 0,
  spawned: null,
  ...over,
});

test("a plain direct plan is silence", () => {
  assert.equal(mod.planIsNoteworthy(_plan({})), false);
});

test("a resolved shape is always worth showing", () => {
  assert.equal(mod.planIsNoteworthy(_plan({ scenario: "tournament", dispatch: "arena" })), true);
});

test("a budget reduction is worth showing", () => {
  assert.equal(mod.planIsNoteworthy(_plan({ degradations: ["budget of 3"] })), true);
});

test("a SKIPPED scenario is worth showing even with no degradations", () => {
  // This is the bug a live browser check caught. A skipped scenario lands in
  // `considered`, and only an explicit request or a budget cut populates
  // `degradations` - so gating on `degradations` alone hid the single most
  // informative case: "you asked for a tournament, Arena could not be read,
  // this will run directly instead".
  const plan = _plan({
    considered: [
      {
        scenario: "tournament",
        why: "Arena could not be read, so it is unknown rather than absent",
      },
    ],
  });
  assert.equal(plan.degradations.length, 0, "precondition: the old gate would have hidden this");
  assert.equal(mod.planIsNoteworthy(plan), true);
});
