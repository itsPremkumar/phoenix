// subagents-catalog-rows.test.mjs - the rows GET /api/subagents really sends.
//
// The Rust host's `list_subagents` answers `ManagedSubagentRow` values through
// `subagent_json` (crates/hosts/phoenix-api-company-workforce/src/
// company_workforce.rs): id/subagent_id, name, role, objective, status,
// parent_agent_id, a nested contract {objective, role, instructions,
// timeout_seconds}, bot_name, parent_run_id, state, checkpoint, result,
// last_heartbeat_at, created_at.
//
// The client was still written against the retired Python Gateway's
// definition shape (display_name, description, system_prompt, tools, ...), so
// every real row mapped to empty strings: all of them grouped under "source
// not reported", and selection keyed on `source::name` could not tell two rows
// apart. These tests drive the exact wire rows, and keep the legacy shape
// readable beside them rather than trading one wrong reading for another.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();
const subagents = await import(
  moduleUrl("subagents", { stubs: { "./http": stubUrl } })
);
const catalogView = await import(moduleUrl("subagent-catalog-view"));
const { setHttpHandler } = await import(stubUrl);

/** One exact `subagent_json` row; a test overrides only the field it drives. */
const managedRow = (over = {}) => ({
  id: "msub_alpha",
  subagent_id: "msub_alpha",
  name: "worker-a",
  role: "researcher",
  objective: "Map the pricing pages",
  status: "running",
  parent_agent_id: "run-9",
  contract: {
    objective: "Map the pricing pages",
    role: "researcher",
    instructions: null,
    timeout_seconds: 120,
  },
  bot_name: "scout",
  parent_run_id: "run-9",
  state: "active",
  checkpoint: {},
  result: {},
  last_heartbeat_at: "2026-12-18T00:00:00Z",
  created_at: "2026-12-17T00:00:00Z",
  ...over,
});

const section = readFileSync(
  new URL(
    "../../src/components/sections/SubagentsSection.tsx",
    import.meta.url,
  ),
  "utf8",
);

test("a managed row maps the fields it carries instead of the retired definition fields", async () => {
  setHttpHandler(() => ({ data: [managedRow()] }));
  const [d] = await subagents.listSubagentCatalog();

  // Identity: the record id, which selection keys on.
  assert.equal(d.id, "msub_alpha");
  assert.equal(d.managed, true);
  assert.equal(d.name, "worker-a");
  assert.equal(d.role, "researcher");
  assert.equal(d.objective, "Map the pricing pages");
  // The stored state and the status mirror are both kept, verbatim.
  assert.equal(d.state, "active");
  assert.equal(d.status, "running");
  assert.equal(d.botName, "scout");
  assert.equal(d.parentAgentId, "run-9");
  assert.equal(d.createdAt, "2026-12-17T00:00:00Z");
  assert.equal(d.lastHeartbeatAt, "2026-12-18T00:00:00Z");
  // The nested contract is read as a contract, not flattened away.
  assert.deepEqual(d.contract, {
    objective: "Map the pricing pages",
    role: "researcher",
    instructions: null,
    timeoutSeconds: 120,
  });
  // The row's purpose reaches the description slot the panel renders.
  assert.equal(d.description, "Map the pricing pages");
  assert.equal(d.timeoutSeconds, 120);
  // The route lists the managed-subagent repository, so the source is known.
  assert.equal(d.source, "managed");
});

test("real rows no longer collapse into one 'source not reported' group", async () => {
  setHttpHandler(() => ({
    data: [
      managedRow(),
      managedRow({
        id: "msub_beta",
        subagent_id: "msub_beta",
        name: "worker-b",
        state: "completed",
        status: "completed",
        contract: null,
      }),
    ],
  }));
  const rows = await subagents.listSubagentCatalog();
  const groups = catalogView.groupBySource(rows);
  assert.deepEqual(
    groups.map((g) => g.source),
    ["managed"],
    "every row this route lists is a managed subagent",
  );
  assert.equal(groups[0].items.length, 2);
});

test("two rows with the same name keep distinct selection keys", async () => {
  setHttpHandler(() => ({
    data: [
      managedRow(),
      managedRow({ id: "msub_beta", subagent_id: "msub_beta" }),
    ],
  }));
  const [a, b] = await subagents.listSubagentCatalog();
  assert.equal(a.name, b.name, "the collision needs a shared name");
  assert.notEqual(a.id, b.id);
  assert.notEqual(
    subagents.catalogRowKey(a),
    subagents.catalogRowKey(b),
    "source::name alone selected whichever row came first for both",
  );
});

test("the legacy definition envelope stays readable beside the managed rows", async () => {
  setHttpHandler(() => ({
    subagents: [
      {
        name: "scout",
        description: "Research helper.",
        enabled: true,
        model: "inherit",
        source: "builtin",
        tools: ["read_file"],
      },
    ],
  }));
  const [d] = await subagents.listSubagentCatalog();
  assert.equal(d.id, "");
  assert.equal(d.managed, false);
  assert.equal(d.name, "scout");
  assert.equal(d.description, "Research helper.");
  assert.equal(d.enabled, true);
  assert.equal(d.model, "inherit");
  assert.equal(d.source, "builtin");
  assert.deepEqual(d.tools, ["read_file"]);
  assert.equal(d.objective, null);
  assert.equal(d.state, "");
});

test("an absent contract value stays absent, never a measured zero or empty list", async () => {
  setHttpHandler(() => ({
    data: [
      managedRow({
        objective: null,
        contract: {
          objective: null,
          role: "researcher",
          instructions: null,
          timeout_seconds: null,
        },
      }),
    ],
  }));
  const [d] = await subagents.listSubagentCatalog();
  assert.equal(d.objective, null);
  assert.equal(d.contract?.instructions, null, "withheld instructions are not an empty prompt");
  assert.equal(d.timeoutSeconds, null, "an absent timeout is not 0 seconds");
  assert.equal(d.systemPrompt, null);
});

test("the catalog selects by record id, not by source::name", () => {
  assert.match(section, /catalogRowKey\(/);
  assert.doesNotMatch(section, /\$\{c\.source\}::\$\{c\.name\}/);
  assert.doesNotMatch(section, /\$\{selectedDef\.source\}::\$\{selectedDef\.name\}/);
});

test("a managed record's detail reads its contract, not the retired definition blocks", () => {
  const detail = section.slice(
    section.indexOf("function ManagedSubagentDetail"),
    section.indexOf("function Detail("),
  );
  assert.ok(detail.length > 0, "the managed detail is present");
  assert.match(detail, /def\.contract\?\.instructions/);
  assert.match(detail, /def\.state/);
  assert.match(detail, /def\.role/);
  assert.doesNotMatch(
    detail,
    /promptDisclosure/,
    "the admin-gate sentence belongs to the legacy prompt, not to this route",
  );
  // The list row shows the record's lifecycle instead of a capability line
  // built from tool/skill lists this route never sends.
  assert.match(section, /c\.managed[\s\S]{0,800}rowCapabilityLine\(c\)/);
});
