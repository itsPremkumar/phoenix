// scheduled-preview-staleness.test.mjs — UX3-19: the cron preview stayed on
// screen after the expression or timezone was edited, so it described a
// schedule that was no longer in the form.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/ScheduledSection.tsx", import.meta.url),
  "utf8",
);

test("editing the cron expression clears the preview", () => {
  assert.match(
    section,
    /onChange=\{\(e\) => \{\s*setDraft\(\{ \.\.\.draft, cron: e\.target\.value \}\);\s*setPreview\(\[\]\);\s*\}\}/,
  );
});

test("editing the timezone clears the preview", () => {
  assert.match(
    section,
    /onChange=\{\(e\) => \{\s*setDraft\(\{ \.\.\.draft, timezone: e\.target\.value \}\);\s*setPreview\(\[\]\);\s*\}\}/,
  );
});
