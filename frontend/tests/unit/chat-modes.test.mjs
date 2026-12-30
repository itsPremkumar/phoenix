// chat-modes.test.mjs — the execution-mode catalog is the single declaration
// of every mode the composer offers, and this retention test is what proves
// the extraction dropped, renamed or duplicated nothing.
//
// The catalog must keep:
//   * the static rows of the subagent select (the 10-option dropdown plus the
//     `off` answer mode) exactly as `delegation-mode-view.ts` builds them;
//   * every swarm topology exactly as `swarm-preference.ts` declares it, with
//     the same visible text the swarm selector renders today.
//
// The `type:*` worker rows are a runtime catalog read from the Gateway, so they
// cannot be enumerated statically; `delegation-mode-view.test.mjs` covers them.
// The two failure sentinels (`value=""`) are not modes either.
import assert from "node:assert/strict";
import test from "node:test";
import { moduleUrl } from "../support/test-modules.mjs";

const {
  CHAT_MODES,
  CHAT_MODE_GROUPS,
  chatModeById,
  chatModesByGroup,
  chatModeFromSubagentValue,
  subagentModeValue,
  availableChatModes,
  availableChatModeSections,
  executionChoiceAvailability,
  executionChoiceRows,
} = await import(moduleUrl("chat-modes"));

const { buildDelegationGroups, buildEngineGroups, engineValue } = await import(
  moduleUrl("delegation-mode-view")
);
const { SWARM_MODES } = await import(moduleUrl("swarm-preference"));

const GROUPS = ["answer", "delegate", "multi-agent", "swarm"];

const subagentValues = () => CHAT_MODES.map((mode) => subagentModeValue(mode.id));

// ---------------------------------------------------------------------------
// Retention: nothing the composer offers today may disappear
// ---------------------------------------------------------------------------

test("the catalog keeps every static subagent option exactly once", () => {
  const current = [
    ...buildDelegationGroups({ choices: null }).flatMap((group) =>
      group.options.map((option) => option.value),
    ),
    ...buildEngineGroups({ arenaEnabled: true })[0].rows.map(engineValue),
  ];
  // The 10-option dropdown plus the `off` answer mode. Pinned so a future
  // change to the sources cannot silently shrink what this test compares.
  assert.equal(current.length, 11);
  const values = subagentValues();
  for (const value of current) {
    assert.equal(
      values.filter((candidate) => candidate === value).length,
      1,
      `retention failed for ${value}`,
    );
  }
  // ...and nothing extra: the non-swarm catalog is exactly those options.
  assert.equal(CHAT_MODES.filter((mode) => mode.group !== "swarm").length, current.length);
});

test("the catalog keeps every swarm topology exactly once", () => {
  const swarm = CHAT_MODES.filter((mode) => mode.group === "swarm");
  assert.equal(swarm.length, SWARM_MODES.length);
  for (const [value] of SWARM_MODES) {
    assert.equal(
      swarm.filter((mode) => mode.value === value).length,
      1,
      `swarm topology dropped or duplicated: ${value}`,
    );
  }
});

test("no subagent label or row hint is renamed by the extraction", () => {
  const current = [
    ...buildDelegationGroups({ choices: null }).flatMap((group) => group.options),
    ...buildEngineGroups({ arenaEnabled: true })[0].rows.map((row) => ({
      value: engineValue(row),
      label: row.label,
      hint: row.hint,
    })),
  ];
  for (const option of current) {
    const mode = CHAT_MODES.find((candidate) => subagentModeValue(candidate.id) === option.value);
    assert.ok(mode, `no catalog mode for ${option.value}`);
    assert.equal(mode.label, option.label, `label renamed for ${option.value}`);
    assert.equal(mode.hint, option.hint, `row hint renamed for ${option.value}`);
  }
});

test("swarm labels keep the exact text the selector renders today", () => {
  // `SwarmModeControl` rendered `label.split(" — ")[0]`. Three tuples use a
  // plain hyphen, so their whole label is the visible text; normalising the
  // separator here would silently shorten three options.
  for (const [value, label] of SWARM_MODES) {
    const mode = CHAT_MODES.find(
      (candidate) => candidate.group === "swarm" && candidate.value === value,
    );
    assert.ok(mode, value);
    assert.equal(mode.label, label.split(" — ")[0], value);
  }
});

// ---------------------------------------------------------------------------
// Catalog shape
// ---------------------------------------------------------------------------

test("ids are unique", () => {
  const ids = CHAT_MODES.map((mode) => mode.id);
  assert.equal(new Set(ids).size, ids.length);
});

test("subagent values are unique", () => {
  const values = subagentValues();
  assert.equal(new Set(values).size, values.length);
});

test("every mode has a non-empty label and description", () => {
  for (const mode of CHAT_MODES) {
    assert.ok(mode.label.trim().length > 0, `empty label: ${mode.id}`);
    assert.ok(mode.description.trim().length > 0, `empty description: ${mode.id}`);
  }
});

test("modes live in exactly the four declared groups", () => {
  assert.deepEqual([...CHAT_MODE_GROUPS], GROUPS);
  assert.deepEqual([...new Set(CHAT_MODES.map((mode) => mode.group))].sort(), [...GROUPS].sort());
  for (const group of GROUPS) assert.ok(chatModesByGroup(group).length > 0, group);
});

test("grouping is complete and ordered answer → delegate → multi-agent → swarm", () => {
  const sections = chatModesByGroup();
  assert.deepEqual(
    sections.map((section) => section.group),
    GROUPS,
  );
  assert.equal(sections.flatMap((section) => section.modes).length, CHAT_MODES.length);
});

// ---------------------------------------------------------------------------
// Value mapping
// ---------------------------------------------------------------------------

test("the subagent value round-trips for every mode", () => {
  for (const mode of CHAT_MODES) {
    const value = subagentModeValue(mode.id);
    assert.equal(typeof value, "string", mode.id);
    assert.equal(chatModeFromSubagentValue(value), mode.id, mode.id);
  }
});

test("an unknown value or id resolves to null, never a guess", () => {
  for (const value of ["", "category:from-the-future", "engine:nope", "swarm:nope", "off "]) {
    assert.equal(chatModeFromSubagentValue(value), null, JSON.stringify(value));
  }
  assert.equal(chatModeById("nope"), null);
});

// ---------------------------------------------------------------------------
// Backend-reported availability
// ---------------------------------------------------------------------------
//
// The catalog is what this build knows; the settings payload is what the
// running backend exposes. Null is an explicit absence and hides the rows,
// undefined is "not reported" and hides nothing.

test("without a settings payload the whole catalog stays available", () => {
  assert.equal(availableChatModes(null).length, CHAT_MODES.length);
  assert.equal(availableChatModes(undefined).length, CHAT_MODES.length);
  assert.deepEqual(
    availableChatModeSections(null).flatMap((section) => section.modes.map((mode) => mode.id)),
    CHAT_MODES.map((mode) => mode.id),
  );
});

test("a choice the backend reports as absent hides its modes instead of disabling them", () => {
  const settings = { swarm_topology: null };
  const available = availableChatModes(settings);
  assert.equal(
    available.some((mode) => mode.group === "swarm"),
    false,
    "no swarm row may survive an absent swarm topology",
  );
  // The row is not rendered at all - a disabled control would still claim the
  // mode exists and is one toggle away.
  assert.equal(
    availableChatModeSections(settings).some((section) => section.group === "swarm"),
    false,
  );
  // Every other family is untouched.
  for (const group of ["answer", "delegate", "multi-agent"]) {
    assert.ok(
      available.some((mode) => mode.group === group),
      group,
    );
  }
});

test("an unreported choice is not an absence", () => {
  // `{}` means the backend said nothing, not that everything is off.
  assert.equal(availableChatModes({}).length, CHAT_MODES.length);
  // An empty string is a malformed value, not a verdict; nothing is hidden.
  assert.equal(availableChatModes({ swarm_topology: "" }).length, CHAT_MODES.length);
});

test("an effective choice keeps its modes", () => {
  const available = availableChatModes({ swarm_topology: "auto" });
  assert.equal(available.length, CHAT_MODES.length);
});

test("each effective choice reports its value and only its applicable limits", () => {
  const rows = executionChoiceRows({
    bot_mode: "fast",
    delegation_engine: "auto",
    swarm_topology: null,
    limits: { max_turns: 15, max_subagents: 6, swarm_concurrency: 4, max_runs_per_day: 100 },
  });
  const byId = Object.fromEntries(rows.map((row) => [row.id, row]));

  assert.equal(executionChoiceAvailability({ bot_mode: "fast" }, "bot_mode"), "effective");
  assert.equal(executionChoiceAvailability({ bot_mode: null }, "bot_mode"), "absent");
  assert.equal(executionChoiceAvailability({}, "bot_mode"), "not-reported");

  assert.equal(byId.bot_mode.value, "fast");
  assert.deepEqual(byId.bot_mode.limits, [{ label: "turns", value: "15" }]);

  assert.equal(byId.delegation_engine.value, "auto");
  assert.deepEqual(byId.delegation_engine.limits, [
    { label: "turns", value: "15" },
    { label: "subagents", value: "6" },
  ]);

  // Absent: no value and no limits, even though a swarm limit was reported.
  assert.equal(byId.swarm_topology.availability, "absent");
  assert.equal(byId.swarm_topology.value, null);
  assert.deepEqual(byId.swarm_topology.limits, []);

  // Not reported: no invented value.
  assert.equal(byId.automation_tier.availability, "not-reported");
  assert.equal(byId.automation_tier.value, null);
  assert.deepEqual(byId.automation_tier.limits, []);
});

test("a limit the backend did not send is never rendered as zero", () => {
  const rows = executionChoiceRows({ bot_mode: "fast", limits: { max_turns: null } });
  const botMode = rows.find((row) => row.id === "bot_mode");
  assert.deepEqual(botMode.limits, []);
});
