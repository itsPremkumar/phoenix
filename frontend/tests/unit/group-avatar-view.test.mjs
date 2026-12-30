// group-avatar-view.test.mjs — the group picture is actually wired into both
// group surfaces in Messages, and is labelled there rather than only in the
// helper. A helper nobody renders is not a feature.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

// The Messages workspace is a shell plus its panel modules; these pins span
// them, so they read the whole workspace.
const MESSAGES_DIR = new URL("../../src/components/messages/", import.meta.url);
const messages = [
  read("../../src/components/sections/MessagesSection.tsx"),
  ...readdirSync(MESSAGES_DIR)
    .filter((file) => file.endsWith(".ts") || file.endsWith(".tsx"))
    .sort()
    .map((file) => readFileSync(new URL(file, MESSAGES_DIR), "utf8")),
].join("\n");

test("the conversation row draws the group's picture", () => {
  assert.match(messages, /groupAvatarEmoji\(c\.title\.slice\(2\)\)/);
});

test("the open group's header draws the same picture", () => {
  assert.match(messages, /groupAvatarEmoji\(sel\.name\)/);
});

test("both group pictures carry the generated label", () => {
  const labels = messages.match(/GROUP_AVATAR_GENERATED_TITLE/g) ?? [];
  // One import + two call sites; the point is that it reaches the DOM, so at
  // least two sites must pass it through.
  assert.ok(
    labels.length >= 3,
    `expected the label imported and passed at both group sites, found ${labels.length} references`,
  );
});

test("the generic group icon survives as the nameless-room fallback", () => {
  // A room with no name to derive from must keep the plain group icon rather
  // than a picture that stands for nothing.
  assert.match(messages, /<Users className="size-4" \/>/);
});

test("an agent's own picture is never replaced by a group picture", () => {
  // The group branch is chosen by `kind`, so a direct thread keeps the agent
  // avatar lookup instead.
  assert.match(messages, /avatarByName\[activeTitle\]/);
});

// ── the details pane lists people, so it must draw the same pictures ─────────

test("the details pane receives the picture map", () => {
  assert.match(messages, /<DetailsPane[\s\S]{0,200}?avatars=\{avatarByName\}/);
});

test("every member list in the details pane passes it on", () => {
  // Direct presence rows and the shared membership-presence row cover the
  // direct, inherited and rule-matched lists without three copied call sites.
  const rows = messages.match(/<MemberRow[\s\S]*?\/>/g) ?? [];
  assert.equal(
    rows.length,
    2,
    `expected the direct row and shared membership row, found ${rows.length}`,
  );
  for (const row of rows) assert.match(row, /avatars=\{props\.avatars\}/);
  const sharedRows = messages.match(/<MembershipPresenceRow[\s\S]*?\/>/g) ?? [];
  assert.equal(
    sharedRows.length,
    2,
    `inherited and rule-matched lists share the same row, found ${sharedRows.length}`,
  );
  for (const row of sharedRows) assert.match(row, /avatars=\{props\.avatars\}/);
});

test("the member row draws the member's own picture", () => {
  assert.match(messages, /avatars\?\.\[props\.name\]/);
});
