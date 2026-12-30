import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

/**
 * The panel is the only place a bot's own record is edited, so these pin the
 * three ways it could mislead: sending a rejected empty body, showing the
 * operator's draft instead of the server's answer, and letting an edited
 * measurement keep being described as a measurement.
 */

const bots = readFileSync(new URL("../../src/lib/bots.ts", import.meta.url), "utf8");
const panel = readFileSync(
  new URL("../../src/components/chat-shell/BotDetailPanel.tsx", import.meta.url),
  "utf8",
);
const presetControl = readFileSync(
  new URL("../../src/components/chat-shell/BotSubagentPresetControl.tsx", import.meta.url),
  "utf8",
);
const fieldSchema = readFileSync(new URL("../../src/lib/bot-fields.ts", import.meta.url), "utf8");
// The PATCH authority itself, not a copy of it: `BotPatch` is what the route
// deserializes, and it is `deny_unknown_fields`, so a key it lacks is a 422.
const patchAuthority = readFileSync(
  new URL("../../../crates/kernel/phoenix-core/src/workforce.rs", import.meta.url),
  "utf8",
);

test("the update client refuses an empty body, because the server rejects it", () => {
  assert.match(
    bots,
    /if \(Object\.keys\(patch\)\.length === 0\) \{[\s\S]{0,200}?throw new Error\(/,
    "an empty PATCH is a 422, so the client must refuse it rather than rely on callers",
  );
});

test("the client PATCHes the bot by name and re-reads the server's answer", () => {
  assert.match(bots, /apiFetch\(`\/bots\/\$\{encodeURIComponent\(name\)\}`/);
  assert.match(bots, /method: "PATCH"/);
  // A 2xx is a request accepted, not proof the registry now reads the way the
  // form claims, so the response must be mapped back rather than echoed.
  assert.match(bots, /await res\.json\(\)/, "the response must be parsed and normalized");
  assert.match(
    bots,
    /normalizeBot\(candidate\)/,
    "and mapped through the same normalizer as a read",
  );
});

test("the panel derives its fields from the schema, never from a local list", () => {
  assert.match(panel, /visibleBotFields\(\)/, "the field list must come from BOT_FIELDS");
  assert.match(panel, /collapsedBotFields\(\)/);
  assert.doesNotMatch(
    panel,
    /key: "(display_name|role|soul|model|capabilities|reputation_score)"/,
    "the panel must not restate field names; the schema owns them",
  );
});

test("the panel sends only changed keys and disables Save when there are none", () => {
  assert.match(panel, /changedBotFields\(original, draft\)/);
  assert.match(panel, /hasChanges\(patch\)/);
  assert.match(
    panel,
    /disabled=\{!dirty \|\| saving\}/,
    "Save must be disabled with nothing to send, and while a save is in flight",
  );
});

test("an absent value is rendered as absent, not as a blank cell", () => {
  // `model` is empty on the live roster. A blank input is indistinguishable
  // from a read that failed, so the placeholder says which one this is.
  assert.match(panel, /no model assigned/, "an empty model must be named as a real state");
  assert.match(panel, /not reported/, "other absent fields say the same");
  assert.match(
    panel,
    /const value = field\.key in draft \? draft\[field\.key\] : undefined;/,
    "an absent key must read as undefined, not as a leftover value",
  );
});

test("an operator-edited measurement is labelled, not still called a measurement", () => {
  assert.match(panel, /isOperatorSet\(field, original, draft\)/, "the distinction must be used");
  assert.match(panel, /set by operator/, "and shown in the UI");
  assert.match(
    panel,
    /title="An operator changed this\. It no longer reflects what the runtime measured\."/,
  );
});

test("a successful save shows the server's profile, not the draft", () => {
  assert.match(panel, /onSaved\?\.\(updated\)/, "the parent must be told to re-read");
  assert.match(
    panel,
    /setDraft\(\{ \.\.\.updated \}\)/,
    "and the draft must be reset from the server's answer",
  );
  assert.match(panel, /Showing the Gateway's answer\./);
});

test("a different bot resets the draft instead of showing the previous bot's values", () => {
  // The draft is state initialised from props: without an identity check the
  // second bot's panel shows the first bot's fields, and Save would PATCH them
  // onto the wrong bot.
  assert.match(panel, /draftBot !== bot\.name/);
  assert.match(panel, /setDraft\(\{ \.\.\.bot \}\)/);
  assert.match(panel, /setDraftBot\(bot\.name\)/);
});

test("the panel reads the profile without an any/unknown double cast", () => {
  assert.doesNotMatch(panel, /as unknown as/);
  assert.doesNotMatch(panel, /as any\b/);
});

test("a failed save surfaces the server's reason rather than a generic failure", () => {
  assert.match(panel, /setError\(errMsg\(err\)\)/);
  assert.match(panel, /<ErrorBox message=\{error\}/, "the reason must be rendered");
});

test("the existing bot editor mounts the plugin-owned subagent preset control", () => {
  assert.match(panel, /<BotSubagentPresetControl botId=\{bot\.name\} \/>/);
  assert.match(presetControl, /fetchSubagentPresets\(\)/);
  assert.match(presetControl, /fetchBotSubagentPreset\(botId\)/);
  assert.match(presetControl, /saveBotSubagentPreset\(/);
  assert.match(presetControl, /role="alert"/);
  assert.match(presetControl, /<output/);
});

/** The keys `BotPatch` deserializes - the only keys the update route accepts. */
function patchAcceptedFields() {
  const struct = patchAuthority.match(/pub struct BotPatch \{([\s\S]*?)\n\}/);
  assert.ok(struct, "BotPatch must exist in phoenix-core/src/workforce.rs");
  return [...struct[1].matchAll(/pub (\w+):/g)].map((match) => match[1]).sort();
}

/** The keys the panel's field schema renders. */
function schemaFields() {
  const block = fieldSchema.match(/export const BOT_FIELDS[\s\S]*?\] as const;/);
  assert.ok(block, "BOT_FIELDS must exist in lib/bot-fields.ts");
  return [...block[0].matchAll(/^\s+key: "(\w+)",$/gm)].map((match) => match[1]).sort();
}

/** The keys the panel declares the update route refuses. */
function rejectedFields() {
  const block = panel.match(/const REJECTED_BY_BOT_PATCH[^=]*= new Set\(\[([\s\S]*?)\]\);/);
  assert.ok(block, "the panel must declare which profile keys the update route refuses");
  return [...block[1].matchAll(/"(\w+)"/g)].map((match) => match[1]).sort();
}

test("a field the bot update route refuses is locked, never offered as editable", () => {
  // THE DEFECT. Ten controls (avatar, reports_to, succession_fallback,
  // responsibilities, routines, status, reputation_score, task_stats,
  // heartbeat, last_active) were editable, but BotPatch has no such fields and
  // the route is deny_unknown_fields: every save touching one was a 422.
  const accepted = new Set(patchAcceptedFields());
  const expected = schemaFields().filter((key) => !accepted.has(key));
  assert.deepEqual(
    rejectedFields(),
    expected,
    "the panel's locked set must equal exactly (schema fields - fields BotPatch accepts); " +
      "a BotPatch field added server-side must be unlocked here, and a schema field the " +
      "route refuses must not stay editable",
  );
  assert.ok(expected.length > 0, "the comparison must not be vacuous");
});

test("a locked field carries the reason, and a locked control cannot be edited", () => {
  assert.match(
    panel,
    /const rejectedByPatch = REJECTED_BY_BOT_PATCH\.has\(field\.key\);/,
    "the lock is decided per field from the declared set",
  );
  assert.match(
    panel,
    /const locked = disabled \|\| field\.readOnly === true \|\| rejectedByPatch;/,
    "every input kind is disabled through the one `locked` flag",
  );
  assert.match(
    panel,
    /The bot update route does not accept this field\./,
    "the reason is the honest one: the route, not the user, refuses the field",
  );
  assert.match(
    panel,
    /title=\{\s*rejectedByPatch\s*\?/,
    "the badge's tooltip must report the route refusal for these fields",
  );
});
