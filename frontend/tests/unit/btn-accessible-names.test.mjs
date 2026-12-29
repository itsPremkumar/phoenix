// btn-accessible-names.test.mjs — the shared `Btn` never silently drops a name.
//
// `Btn` forwards its own `ariaLabel` prop as `aria-label`; it does not spread
// arbitrary props. A call site that writes `<Btn ... aria-label>` therefore
// renders a button with no accessible name at all. These pins keep the two
// spellings from splitting again, and keep the two reviewed label-in-name
// regressions (a name that replaces the visible text) from coming back.
//
// node --test tests/unit/*.test.mjs — no server, no browser, no DOM shim.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (rel) => readFileSync(new URL(rel, import.meta.url), "utf8");

const UI = read("../../src/components/ui.tsx");

const SECTIONS = [
  "CompletionSection",
  "EffectsSection",
  "IntelligenceSection",
  "ModsSection",
  "SentinelSection",
  "SystemSection",
  "SettingsSection",
  "ForgeSection",
];

const sectionSource = (name) =>
  read(`../../src/components/sections/${name}.tsx`);

/**
 * Every `<Tag ...>` in `source`, with nested `{...}` expressions and string
 * literals skipped so a `>` inside `onClick={() => ...}` does not end the tag.
 * Good enough for these JSX files; it is a source pin, not a parser.
 */
function jsxTags(source, tag) {
  const tags = [];
  const re = new RegExp(`<${tag}\\b`, "g");
  let match = re.exec(source);
  while (match) {
    let i = match.index + match[0].length;
    let depth = 0;
    let quote = null;
    let inTemplateExpr = 0;
    for (; i < source.length; i++) {
      const ch = source[i];
      if (quote === "`") {
        if (ch === "$" && source[i + 1] === "{") {
          inTemplateExpr++;
          i++;
        } else if (inTemplateExpr > 0) {
          if (ch === "{") inTemplateExpr++;
          else if (ch === "}") inTemplateExpr--;
        } else if (ch === "`") {
          quote = null;
        }
        continue;
      }
      if (quote !== null) {
        if (ch === "\\") i++;
        else if (ch === quote) quote = null;
        continue;
      }
      if (ch === '"' || ch === "'" || ch === "`") quote = ch;
      else if (ch === "{") depth++;
      else if (ch === "}") depth--;
      else if (ch === ">" && depth === 0) break;
    }
    tags.push(source.slice(match.index, i + 1));
    re.lastIndex = i + 1;
    match = re.exec(source);
  }
  return tags;
}

test("no <Btn> call site passes the dropped aria-label spelling", () => {
  for (const name of SECTIONS) {
    const offenders = jsxTags(sectionSource(name), "Btn").filter((tag) =>
      /\baria-label=/.test(tag),
    );
    assert.deepEqual(
      offenders,
      [],
      `${name} must pass ariaLabel to <Btn>, not aria-label`,
    );
  }
});

test("the Btn doc states the ARIA truth about ariaLabel", () => {
  assert.doesNotMatch(
    UI,
    /ignored when the button has text/,
    "aria-label is not ignored: it overrides the visible text",
  );
  assert.match(UI, /overrides the visible text/);
  assert.match(UI, /never contradict a visible label/);
});

test("the model chip keeps its visible text as the name", () => {
  const source = sectionSource("SettingsSection");
  const at = source.indexOf("selectModel(dm.id, dm.name)");
  assert.ok(at > 0, "expected the model chip's click handler");
  const open = source.lastIndexOf("<button", at);
  const close = source.indexOf("</button>", at);
  assert.ok(open > 0 && close > open, "expected the chip's full <button> element");
  assert.doesNotMatch(
    source.slice(open, close),
    /aria-label=/,
    `Click to activate \${dm.name} replaced the truncated model id the user sees`,
  );
});

test("the effect verdict submit keeps Record verdict as the name", () => {
  const source = sectionSource("EffectsSection");
  const at = source.indexOf("onClick={props.onSubmit}");
  assert.ok(at > 0, "expected the verdict submit button");
  const tag = source.slice(source.lastIndexOf("<Btn", at), source.indexOf(">", at));
  assert.doesNotMatch(
    tag,
    /ariaLabel/,
    "Record the verdict replaced the visible Record verdict / Recording…",
  );
});

test("the workshop rollback confirm is destructive, the promote confirm is not", () => {
  const source = sectionSource("ForgeSection");
  const start = source.indexOf("const onRollback");
  assert.ok(start > 0, "expected the workshop rollback handler");
  const rollback = source.slice(start, source.indexOf("};", start));
  assert.match(rollback, /destructive: true/);

  const promoteStart = source.indexOf("const onPromote");
  const promote = source.slice(promoteStart, source.indexOf("};", promoteStart));
  assert.doesNotMatch(promote, /destructive/);

  // One dialog serves both actions, so the flag has to come from the action.
  assert.match(source, /<PendingActionDialog/);
  const dialog = readFileSync(new URL("../../src/components/primitives/overlays/ConfirmDialog.tsx", import.meta.url), "utf8");
  assert.match(dialog, /destructive=\{props\.forceDestructive === true \|\| pending\?\.destructive === true\}/);
});
