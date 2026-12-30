// war-room-rfc-labels.test.mjs — UX3-25: the RFC title and proposal fields had
// placeholders only, so a screen reader announced two unlabelled fields.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const section = readFileSync(
  new URL("../../src/components/sections/WarRoomSection.tsx", import.meta.url),
  "utf8",
);

test("the RFC title and proposal inputs carry accessible names", () => {
  assert.match(section, /aria-label="RFC title"/);
  assert.match(section, /aria-label="Technical proposal and rationale"/);
});

test("the labels sit on the inputs that submit the proposal", () => {
  const form = section.slice(
    section.indexOf("<form onSubmit={(e) => void handleCreateRfc(e)}"),
    section.indexOf("</form>", section.indexOf("<form onSubmit={(e) => void handleCreateRfc(e)}")),
  );
  assert.ok(form.length > 0);
  assert.match(form, /aria-label="RFC title"/);
  assert.match(form, /aria-label="Technical proposal and rationale"/);
});
