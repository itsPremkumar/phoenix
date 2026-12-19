// mention-palette.test.mjs - the shared @ palette body owns its empty state.
//
// I-8: typing "@" with an empty agent roster left the palette explaining
// nothing. `buildMentionRows` still emits an `@everyone` row for an empty
// roster (it resolves nobody and is refused), so the list was not literally
// empty - but a lone disabled row is a dead end, not an explanation. The
// grouping helper is the one part both palettes (chat composer and Messages)
// render, so it is where the explanatory section is owned and pinned.
//
// The module is .tsx and imports JSX runtime + icons. It is transpiled and
// loaded with those two specifiers pointed at tiny data: stubs - the same
// approach tests/support/test-modules.mjs uses for value modules - so the
// grouping runs for real without a DOM.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const dataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;

const jsxRuntime = dataUrl(`
export const Fragment = Symbol("Fragment");
export function jsx(type, props, key) { return { type, props, key }; }
export function jsxs(type, props, key) { return { type, props, key }; }
`);

const lucide = dataUrl(`
export const ArrowLeftRight = () => null;
export const AtSign = () => null;
export const Users = () => null;
`);

const source = readFileSync(new URL("../../src/lib/mention-palette.tsx", import.meta.url), "utf8")
  .replace('from "lucide-react"', `from "${lucide}"`);

const compiled = ts
  .transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  })
  .outputText.replace('from "react/jsx-runtime"', `from "${jsxRuntime}"`);

const { mentionSections } = await import(dataUrl(compiled));

/** One MentionRow; only the fields the grouping reads are varied. */
const row = (overrides = {}) => ({
  id: "bot:ada",
  mode: "mention",
  token: "@bot:ada",
  title: "Ada",
  subtitle: "Agent",
  badge: "@ada",
  avatar: "",
  status: null,
  resolves: ["ada"],
  refusal: null,
  ...overrides,
});

const everyone = (resolves) =>
  row({ id: "everyone", mode: "everyone", token: "@everyone", title: "@everyone", badge: "everyone", resolves });

test("no matching rows says so instead of rendering silence", () => {
  const sections = mentionSections([]);
  assert.equal(sections.length, 1);
  assert.equal(sections[0].id, "empty");
  assert.deepEqual(sections[0].rows, [], "the empty state is a heading, never an option");
  assert.match(sections[0].label, /create a bot in Bots/i);
  // A typo against a full roster produces the same empty list as an empty
  // roster, so this case may not claim the roster has no agents.
  assert.doesNotMatch(sections[0].label, /No agents available/i);
  // Agents are a different roster: sending the operator there cannot satisfy
  // a tag, so the guidance names Bots.
  assert.doesNotMatch(sections[0].label, /create (an|one) agent in Agents/i);
});

test("an empty roster's lone refused @everyone row is explained, and kept", () => {
  const sections = mentionSections([everyone([])]);
  assert.equal(sections[0].id, "empty", "the guidance leads");
  assert.match(sections[0].label, /No bots available - create one in Bots/);
  const rows = sections.flatMap((section) => section.rows);
  assert.deepEqual(
    rows.map(({ row: r, index }) => [r.id, index]),
    [["everyone", 0]],
    "the row stays rendered: aria-activedescendant points at its index",
  );
});

test("an unread roster is never claimed to be empty", () => {
  // While the roster is loading or its read failed, the palette knows nothing
  // about how many bots exist. The "No bots available - create one in Bots"
  // heading is a claim about the fleet, and rendering it beside the caller's
  // own "Bot roster unavailable" note told the operator two different things.
  for (const state of ["loading", "unavailable"]) {
    const sections = mentionSections([everyone([])], state);
    assert.equal(
      sections.some((section) => /No bots available/.test(section.label)),
      false,
      `${state}: the empty-roster claim must wait for a readable roster`,
    );
    assert.equal(
      sections.flatMap((section) => section.rows).length,
      1,
      `${state}: the refused row stays rendered`,
    );
  }
  // A readable roster that is genuinely empty keeps the guidance.
  const ready = mentionSections([everyone([])], "ready");
  assert.match(ready[0].label, /No bots available/);
});

test("a refused @everyone with real targets keeps its row and adds no empty state", () => {
  // Over the fan-out ceiling is a refusal too, but the roster is not empty;
  // claiming "No agents available" there would be false.
  const sections = mentionSections([everyone(["ada", "grace"])]);
  assert.equal(sections.some((section) => section.id === "empty"), false);
  assert.equal(sections.flatMap((section) => section.rows).length, 1);
});

test("ordinary rows are grouped in tag, mode, broad order with flat indices", () => {
  const rows = [
    row(),
    row({ id: "switch:ada", mode: "switch", token: "@bot:ada" }),
    everyone(["ada"]),
  ];
  const sections = mentionSections(rows);
  assert.deepEqual(sections.map((section) => section.id), ["tag", "mode", "broad"]);
  assert.deepEqual(
    sections.flatMap((section) => section.rows.map(({ index }) => index)),
    [0, 1, 2],
    "the flat row index survives grouping, for keyboard navigation and aria-selected",
  );
});

test("the bot roster and the switch action are named, not merged", () => {
  // D-15: `@` addresses bots (team profiles) while Agents holds personas. The
  // grouping must keep the two ideas apart and say which is which.
  const sections = mentionSections([
    row(),
    row({ id: "switch:ada", mode: "switch", token: "@bot:ada", title: "Ada" }),
  ]);
  const tag = sections.find((section) => section.id === "tag");
  const mode = sections.find((section) => section.id === "mode");
  assert.ok(tag && mode);
  assert.match(tag.label, /^Bots\b/, "mention rows are bots, not an unnamed 'agent' roster");
  assert.match(mode.label, /switch this chat's agent/i);
  assert.equal(
    tag.rows.some(({ row: r }) => r.mode === "switch"),
    false,
    "a switch row is a different action and stays out of the bot tag list",
  );
});
