// slash-submit.test.mjs - D-24: a full "/command args" line is submitted, not
// swallowed by the palette.
//
// The defect: with the `/` palette open on `/bot:create helper-bot Helps with
// small tasks`, Enter "accepted" the highlighted `/bot:create` row and the
// composer became exactly `/bot:create ` - the arguments were discarded and
// nothing ran. The palette stays applicable while a draft carries arguments
// (it matches the leading tokens), so the Enter decision, not the filter, is
// what has to know the difference between completing a token and submitting a
// line. The predicates below are that decision; the source pins keep the
// composer and the send path wired to them.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { stubUrl } from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

const helperSource = read("../../src/components/chat/composer/slash-submit.ts");
const { normaliseSlashDraft, parseSlashDraft, hasSlashArguments } = await import(
  stubUrl(helperSource)
);

// ---------------------------------------------------------------------------
// parseSlashDraft: the command token and the untouched argument text
// ---------------------------------------------------------------------------

test("a full command line parses into command and arguments", () => {
  assert.deepEqual(parseSlashDraft("/bot:create helper-bot Helps with small tasks"), {
    command: "/bot:create",
    args: "helper-bot Helps with small tasks",
  });
});

test("the command token keeps its spelling - the server owns aliases", () => {
  // The registry row is `/bot:create` while the usage line says `/bot create`;
  // the composer must not normalise one into the other on its own.
  assert.equal(parseSlashDraft("/bot:create x").command, "/bot:create");
  assert.equal(parseSlashDraft("/bot create x").command, "/bot");
});

test("arguments after a multi-word command stay in the argument text", () => {
  assert.deepEqual(parseSlashDraft("/goal create ship the release"), {
    command: "/goal",
    args: "create ship the release",
  });
});

test("a bare command has empty arguments and a trailing space is not one", () => {
  assert.deepEqual(parseSlashDraft("/help"), { command: "/help", args: "" });
  assert.deepEqual(parseSlashDraft("/help   "), { command: "/help", args: "" });
});

test("whitespace runs and newlines collapse before parsing", () => {
  assert.deepEqual(parseSlashDraft("  /bot:create \n  helper  "), {
    command: "/bot:create",
    args: "helper",
  });
  assert.equal(normaliseSlashDraft(" /a   b\n c "), "/a b c");
});

test("a draft that is not a slash command parses to null", () => {
  // Otherwise "hello world" would count as a command with arguments and the
  // palette would treat a normal sentence as a command line.
  assert.equal(parseSlashDraft("hello world"), null);
  assert.equal(parseSlashDraft(""), null);
  assert.equal(parseSlashDraft("   "), null);
});

// ---------------------------------------------------------------------------
// hasSlashArguments: the Enter decision
// ---------------------------------------------------------------------------

test("D-24 regression: the reported line counts as a command line", () => {
  assert.equal(hasSlashArguments("/bot:create helper-bot Helps with small tasks"), true);
});

test("a draft still inside one command token is a completion, not a line", () => {
  assert.equal(hasSlashArguments("/"), false);
  assert.equal(hasSlashArguments("/bot"), false);
  assert.equal(hasSlashArguments("/bot:cre"), false);
  assert.equal(hasSlashArguments("/bot:create "), false, "a trailing space is not an argument");
});

test("arguments in any form mark the draft as a line", () => {
  assert.equal(hasSlashArguments("/help me"), true);
  assert.equal(hasSlashArguments("/bot create helper"), true);
  assert.equal(hasSlashArguments("/goal create ship it"), true);
});

test("non-command drafts never count as slash lines", () => {
  assert.equal(hasSlashArguments("please /help"), false);
  assert.equal(hasSlashArguments("hello world"), false);
});

// ---------------------------------------------------------------------------
// Wiring: the palette and the send path use the decision
// ---------------------------------------------------------------------------

const composer = read("../../src/components/Composer.tsx");
const chatView = read("../../src/components/ChatView.tsx");

test("the palette submits a command line instead of completing it", () => {
  assert.match(
    composer,
    /import \{ hasSlashArguments \} from "@\/components\/chat\/composer\/slash-submit"/,
  );
  // Enter on a draft with arguments goes to the host; Tab only closes.
  assert.match(
    composer,
    /if \(hasSlashArguments\(input\)\) \{\s*if \(e\.key === "Enter"\) onSubmit\(\);\s*else setIsDismissed\(true\);\s*return;/,
  );
});

test("completing a row can never rewrite a draft that carries arguments", () => {
  assert.match(
    composer,
    /const next = hasSlashArguments\(input\) \? input : `\$\{cmd\.command\} `/,
  );
});

test("slash Enter still reaches the host while a run is in flight", () => {
  // The Enter branch no longer filters on isLoading: a slash line must reach
  // the host so it can report the busy refusal it owns, and an ordinary
  // message is queued by the host instead of being swallowed here.
  assert.match(composer, /if \(input\.trim\(\)\) onSubmit\(\);/);
  assert.doesNotMatch(composer, /if \(input\.trim\(\) && \(!isLoading/);
});

test("runSlash reports a busy refusal instead of returning silently", () => {
  // The old guard was `if (activeRunRef.current || isLoading) return;` - the
  // exact silent drop the live repro hit after the palette stripped the args.
  assert.doesNotMatch(
    chatView,
    /if \(activeRunRef\.current \|\| isLoading\) return;/,
    "the silent guard must be gone",
  );
  assert.match(
    chatView,
    /if \(activeRunRef\.current \|\| isLoading\) \{[\s\S]*?flash\([\s\S]*?\);\s*return;/,
    "the guard names the reason",
  );
});
