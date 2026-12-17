// message-item-assistant-label.test.mjs - who an assistant row is attributed to.
//
// The transcript row printed the fixed branding label for every assistant
// message, so a specialist bot's answer was attributed to the default
// assistant. `assistantLabel` lets the caller name the active bot, with the
// central branding label as the fallback when there is none.
//
// The label is chosen inline in JSX, so the shipped source is pinned here the
// same way the other component-contract suites do it.
//
// node --test tests/unit/message-item-assistant-label.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(
  new URL("../../src/components/MessageItem.tsx", import.meta.url),
  "utf8",
);
const branding = readFileSync(
  new URL("../../src/lib/branding.ts", import.meta.url),
  "utf8",
);

test("the assistant label is an optional prop, not a required one", () => {
  assert.match(source, /assistantLabel\?: string;/);
  assert.match(
    source,
    /^\s*assistantLabel,$/m,
    "destructured without a fabricated default",
  );
});

test("an assistant row prefers the caller's label and falls back to branding", () => {
  assert.match(
    source,
    /assistantLabel\?\.trim\(\) \|\| branding\.assistantLabel/,
  );
  assert.match(source, /import \{ branding \} from "@\/lib\/branding";/);
  assert.match(branding, /assistantLabel:/);
});

test("sender envelopes and user rows keep their own attribution", () => {
  const start = source.indexOf("text-xs font-semibold");
  assert.ok(start >= 0, "the attribution label exists");
  const label = source.slice(start, source.indexOf("</span>", start));
  // The order is the contract: You, then a DM sender, then a group sender,
  // and only the plain assistant row reads the bot label.
  assert.ok(label.indexOf('"You"') < label.indexOf("isA2A"));
  assert.ok(label.indexOf("isA2A") < label.indexOf("isGroupChat"));
  assert.ok(label.indexOf("isGroupChat") < label.indexOf("assistantLabel"));
});
