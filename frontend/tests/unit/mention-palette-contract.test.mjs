// mention-palette-contract.test.mjs - the F7 @ palette contract.
//
// Four properties, each pinned where it can actually be observed:
//
//   1. A bot is offered at most ONCE per reason. A roster that repeats a
//      handle (a duplicate profile, or "Ada" beside "ada") must not render two
//      identical options under one key; the same bot may still hold one tag row
//      and one switch row because those are different actions with different
//      row text.
//   2. UX-21: insertion happens at the CARET's token, not at the end of the
//      draft - and the token span covers the whole token around the caret, so
//      replacing "@ali|ce" cannot leave "ce" behind.
//   3. Keyboard selection is carried by row id, not index, so a filter that
//      re-sorts the list (exact match first) never silently moves the highlight
//      to a different bot; the search itself folds case.
//   4. No dead rows: a refused row is a disclosure, never an option the
//      keyboard can land on.
//
// The pure readers are exercised directly; the composer wiring is pinned at the
// end because it has no DOM harness here (the same source-pin approach the
// collaboration suites use).

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const dataUrl = (code) => `data:text/javascript;base64,${Buffer.from(code).toString("base64")}`;

// ── the pure grammar module (no imports) ─────────────────────────────────────
const grammarSource = ts.transpileModule(
  readFileSync(new URL("../../src/lib/agent-mentions.ts", import.meta.url), "utf8"),
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } },
).outputText;

const m = {};
new Function("exports", "require", grammarSource)(m, (d) => {
  throw new Error(`agent-mentions must have no imports, found ${d}`);
});

function agent(handle, over = {}) {
  return {
    handle,
    displayName: over.displayName ?? handle[0].toUpperCase() + handle.slice(1),
    role: over.role ?? "Specialist",
    department: over.department ?? "engineering",
    status: over.status ?? "active",
    avatar: over.avatar ?? "",
    model: over.model ?? null,
    capabilities: over.capabilities ?? [],
  };
}

// ── the grouping module (.tsx: JSX runtime + icons stubbed as data URLs) ─────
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

const paletteSource = readFileSync(
  new URL("../../src/lib/mention-palette.tsx", import.meta.url),
  "utf8",
).replace('from "lucide-react"', `from "${lucide}"`);

const paletteCompiled = ts
  .transpileModule(paletteSource, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  })
  .outputText.replace('from "react/jsx-runtime"', `from "${jsxRuntime}"`);

const { mentionSections } = await import(dataUrl(paletteCompiled));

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

// ── 1. one row per bot per reason ────────────────────────────────────────────

test("a bot is offered once per reason even when the roster repeats its handle", () => {
  const rows = m.buildMentionRows({
    agents: [agent("ada"), agent("ada"), agent("Ada")],
    allowSwitch: true,
  });
  const ids = rows.map((r) => r.id);
  assert.equal(new Set(ids).size, ids.length, `duplicate rows: ${ids.join(", ")}`);
  assert.equal(rows.filter((r) => r.id === "bot:ada").length, 1);
  assert.equal(rows.filter((r) => r.id === "switch:ada").length, 1);
});

test("a bot's tag and switch rows are two explained actions, not one word twice", () => {
  const rows = m.buildMentionRows({ agents: [agent("ada")], allowSwitch: true });
  const tag = rows.find((r) => r.id === "bot:ada");
  const sw = rows.find((r) => r.id === "switch:ada");
  assert.ok(tag && sw, "the same bot may hold one row per reason");
  assert.notEqual(tag.subtitle, sw.subtitle, "the switch row must say what it does differently");
  assert.match(sw.subtitle, /agent for this chat/i);
  assert.notEqual(tag.badge, sw.badge);
  assert.match(sw.badge, /mode/i);
});

test("a bot repeated in the rows is rendered once under its heading", () => {
  const sections = mentionSections([row(), row()]);
  const tag = sections.find((s) => s.id === "tag");
  assert.equal(tag.rows.length, 1);
  assert.equal(tag.rows[0].index, 0, "the first occurrence keeps its flat index");
});

test("dedupe is per group: a tag row and a switch row for one bot both stay", () => {
  const sw = row({
    id: "switch:ada",
    mode: "switch",
    token: "@bot:ada",
    subtitle: "Make this the agent for this chat",
    badge: "bot mode",
  });
  const sections = mentionSections([row(), sw, { ...sw }]);
  const tag = sections.find((s) => s.id === "tag");
  const mode = sections.find((s) => s.id === "mode");
  assert.deepEqual(tag.rows.map(({ row: r }) => r.id), ["bot:ada"]);
  assert.deepEqual(mode.rows.map(({ row: r }) => r.id), ["switch:ada"], "the repeated switch row renders once");
  assert.match(mode.rows[0].row.subtitle, /agent for this chat/i);
});

// ── 2. UX-21: insertion at the caret ─────────────────────────────────────────

test("a caret inside a token replaces the whole token, not just the text before it", () => {
  const text = "ask @alice now";
  const start = text.indexOf("@alice");
  const caret = start + 4; // @ali|ce
  const trigger = m.findMentionAtCaret(text, caret);
  assert.ok(trigger);
  assert.equal(trigger.end, start + 6, "the token span reaches past the caret");
  const tag = m.buildMentionRows({ agents: [agent("alice")] }).find((r) => r.id === "bot:alice");
  const applied = m.applyMention(text, trigger, tag);
  assert.equal(applied.text, "ask @bot:alice  now");
});

test("insertion lands at the caret's token, never at the end of the draft", () => {
  const text = "one @ada two";
  const caret = text.indexOf("@ada") + 4; // the caret just after the token
  const trigger = m.findMentionAtCaret(text, caret);
  const tag = m.buildMentionRows({ agents: [agent("ada")] }).find((r) => r.id === "bot:ada");
  const applied = m.applyMention(text, trigger, tag);
  assert.equal(applied.text, "one @bot:ada  two", "the sentence after the token survives after it");
  assert.equal(applied.caret, "one @bot:ada ".length);
});

// ── 3. keyboard selection, by id ─────────────────────────────────────────────

test("the keyboard selection follows the bot id when the filter re-orders rows", () => {
  assert.equal(typeof m.activeMentionRow, "function", "activeMentionRow is the selection reader");
  const rows = m.buildMentionRows({ agents: [agent("ada"), agent("bo")] });
  const bo = rows.find((r) => r.id === "bot:bo");
  const ada = rows.find((r) => r.id === "bot:ada");
  assert.equal(m.activeMentionRow(rows, "bot:bo").row.id, "bot:bo");
  // A filter re-sorts: the exact match jumps to the top and every index moves.
  const reordered = [bo, ada];
  assert.equal(m.activeMentionRow(reordered, "bot:bo").index, 0);
  assert.equal(m.activeMentionRow(reordered, "bot:bo").row.id, "bot:bo");
  // The selected bot filtered out falls back to the first row, never to nothing.
  assert.equal(m.activeMentionRow([ada], "bot:bo").row.id, "bot:ada");
  assert.equal(m.activeMentionRow([], "bot:bo").row, undefined);
  assert.equal(m.activeMentionRow(rows, null).index, 0, "no selection starts at the top");
});

test("the search folds case without dropping the selected bot", () => {
  const rows = m.buildMentionRows({ agents: [agent("ada"), agent("bo")] });
  const q = (query) => m.filterMentionRows(rows, { start: 0, end: 0, kind: null, query });
  assert.deepEqual(
    q("BO").matched.map((r) => r.id),
    q("bo").matched.map((r) => r.id),
    "the query is case-insensitive",
  );
  const matched = q("BO").matched;
  assert.equal(matched.some((r) => r.id === "bot:bo"), true, "the matching bot is not dropped");
  assert.equal(m.activeMentionRow(matched, "bot:bo").row.id, "bot:bo");
});

// ── 4. no dead rows ─────────────────────────────────────────────────────────

test("a refused row is a disclosure, never an actionable option", () => {
  assert.equal(typeof m.actionableMentionRows, "function", "actionableMentionRows is the option reader");
  const many = Array.from({ length: 40 }, (_, i) => agent(`bot-${i}`));
  const rows = m.buildMentionRows({ agents: many });
  const everyone = rows.find((r) => r.id === "everyone");
  assert.notEqual(everyone.refusal, null, "over the ceiling this row cannot act");
  const actionable = m.actionableMentionRows(rows);
  assert.equal(actionable.some((r) => r.id === "everyone"), false, "a row that cannot act is not an option");
  assert.equal(actionable.length, rows.filter((r) => r.refusal === null).length);
  const small = m.actionableMentionRows(m.buildMentionRows({ agents: [agent("ada")] }));
  assert.equal(small.some((r) => r.id === "everyone"), true, "a resolvable @everyone is kept");
});

// ── wiring pins for the group composer (no DOM harness here) ────────────────

test("the group composer wires the keyboard, aria and no-dead-row contract", () => {
  const source = readFileSync(
    new URL("../../src/components/groups/MentionComposer.tsx", import.meta.url),
    "utf8",
  );
  assert.match(source, /actionableMentionRows/, "refused rows are filtered from the options");
  assert.match(source, /activeMentionRow/, "the highlight is derived from the selected id");
  assert.match(source, /ArrowDown/);
  assert.match(source, /ArrowUp/);
  assert.match(source, /Escape/);
  assert.match(source, /role="option"/);
  assert.match(source, /aria-selected/);
  assert.match(source, /aria-activedescendant/);
});
