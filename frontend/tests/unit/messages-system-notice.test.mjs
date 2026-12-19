// messages-system-notice.test.mjs - system/ack rows in the transcript.
//
// A `system_ack` row is the host acknowledging a mention, not a participant
// speaking. It stays in the transcript (a search hit can land on it) but
// renders as one compact notice with no bubble and no per-message actions.
//
// The classification is pure (components/messages/system-notice.ts), so it is
// driven for real here by transpiling the shipped source; the JSX wiring is
// pinned from the modules, the same contract style the other Messages suites
// use.
//
// node --test tests/unit/messages-system-notice.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const requireFromHere = createRequire(import.meta.url);
const ts = requireFromHere("@typescript/typescript6");

const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const MODULES = readdirSync(MESSAGES_DIR)
  .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
  .sort()
  .map((file) => [file, readFileSync(new URL(file, MESSAGES_DIR), "utf8")]);
const moduleSource = (name) =>
  MODULES.find(([file]) => file === name)?.[1] ?? "";

const NOTICE_RULES = moduleSource("system-notice.ts");
const TRANSCRIPT = moduleSource("RoomTranscript.tsx");

const compiled = ts.transpileModule(NOTICE_RULES, {
  compilerOptions: {
    module: ts.ModuleKind.CommonJS,
    target: ts.ScriptTarget.ES2022,
  },
}).outputText;
const moduleShim = { exports: {} };
const requireThatThrows = () => {
  throw new Error("system-notice.ts must stay dependency-free");
};
new Function("require", "module", "exports", compiled)(
  requireThatThrows,
  moduleShim,
  moduleShim.exports,
);
const { isSystemNotice } = moduleShim.exports;

test("the host's own kinds are notices, participant messages are not", () => {
  assert.equal(isSystemNotice({ kind: "system_ack" }), true);
  assert.equal(isSystemNotice({ kind: "system" }), true);
  assert.equal(
    isSystemNotice({ kind: " SYSTEM_ACK " }),
    true,
    "case and surrounding space do not matter",
  );
  assert.equal(isSystemNotice({ kind: "discussion" }), false);
  assert.equal(isSystemNotice({ kind: "decision" }), false);
  assert.equal(isSystemNotice({ kind: "" }), false);
  assert.equal(isSystemNotice({ kind: null }), false);
  assert.equal(isSystemNotice({}), false, "an absent kind is not a system claim");
});

/** The notice branch of the transcript, from its guard to the next local. */
const noticeBranch = TRANSCRIPT.slice(
  TRANSCRIPT.indexOf("if (isSystemNotice(m))"),
  TRANSCRIPT.indexOf("const isEditing"),
);

test("a system row renders one compact notice instead of a bubble", () => {
  assert.ok(noticeBranch.length > 0, "the transcript branches on the notice rule");
  assert.match(noticeBranch, /data-system-notice/);
  assert.match(noticeBranch, /role="note"/);
  assert.match(
    noticeBranch,
    /data-message-id=\{m\.id\}/,
    "the row keeps its id so a search hit can still land on it",
  );
  assert.match(noticeBranch, /truncate/, "the notice is a single line");
  assert.match(noticeBranch, /\{cleanContent\}/);
});

test("the notice carries no message action toolbar", () => {
  for (const action of [
    "BubbleAction",
    "setReplyTo",
    "setReactingTo",
    "setEditing",
    "setForwarding",
    "setDeletingMsg",
    "onCopy",
  ]) {
    assert.ok(
      !noticeBranch.includes(action),
      `${action} must not be offered for a system notice`,
    );
  }
});

test("a run that starts with a notice draws no author avatar", () => {
  assert.match(
    TRANSCRIPT,
    /run\.items\[0\]\.sender !== OPERATOR\s*&&\s*!isSystemNotice\(run\.items\[0\]\)/,
  );
});
