// mention-token-contract.test.mjs - H4-1: the @ palette inserts tokens the
// server's own mention parser resolves.
//
// The defect: bot rows inserted `@bot:<handle>`, but every server parser
// (phoenix-messages/domain/mention.rs, phoenix-groupchat/bot_turns.rs) strips
// only the leading `@` and matches the rest against member names - so
// `bot:alice` was an unknown handle and no bot turn ever happened, while the
// client strip claimed the tag resolved. This pins insertion to the bare
// handle and keeps the switch row a switch action, not a second mention row.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

const source = ts.transpileModule(
  readFileSync(new URL("../../src/lib/agent-mentions.ts", import.meta.url), "utf8"),
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } },
).outputText;

const m = {};
new Function("exports", "require", source)(m, (d) => {
  throw new Error(`agent-mentions must have no imports, found ${d}`);
});

function agent(handle) {
  return {
    handle,
    displayName: handle,
    role: "Specialist",
    department: "engineering",
    status: "active",
    avatar: "",
    model: null,
    capabilities: [],
  };
}

// The server's rule, copied from `mentioned_handles` in
// phoenix-messages/domain/mention.rs (the same function exists in
// phoenix-groupchat/bot_turns.rs): one whitespace word starting with '@', the
// rest trimmed of leading/trailing characters that are not alphanumeric, '_'
// or '-'. There is no selector namespace for bots - everything after '@' is
// the handle, matched exactly against member names. The character classes
// below are the ASCII subset the roster uses.
function serverHandles(content) {
  return content
    .split(/\s+/)
    .filter((word) => word.startsWith("@"))
    .map((word) =>
      word
        .slice(1)
        .replace(/^[^A-Za-z0-9_-]+/, "")
        .replace(/[^A-Za-z0-9_-]+$/, ""),
    )
    .filter(Boolean);
}

const ROSTER = [agent("ada"), agent("bo"), agent("rev-1")];

// ── the RED property: what is inserted is what dispatch matches ─────────────

test("every bot row inserts the bare handle the server parser matches", () => {
  const rows = m.buildMentionRows({ agents: ROSTER, allowSwitch: true });
  const botRows = rows.filter((row) => row.mode === "mention" || row.mode === "switch");
  assert.ok(botRows.length > 0, "the roster produced bot rows");
  for (const row of botRows) {
    const handles = serverHandles(row.token);
    assert.deepEqual(
      handles,
      [row.resolves[0]],
      `row ${row.id} inserts '${row.token}', which the server reads as ${JSON.stringify(handles)}`,
    );
    assert.equal(
      handles[0].startsWith("bot:"),
      false,
      `row ${row.id} still carries a 'bot:' prefix no server parser strips`,
    );
  }
});

test("an inserted tag round-trips through the client's server mirror", () => {
  const rows = m.buildMentionRows({ agents: ROSTER });
  const row = rows.find((r) => r.id === "bot:ada");
  assert.ok(row);
  const trigger = { start: 0, end: 0, kind: null, query: "" };
  const applied = m.applyMention("", trigger, row);
  const resolution = m.parseMentions(applied.text, m.rosterHandles(ROSTER));
  assert.deepEqual(resolution.resolvedHandles, ["ada"]);
  assert.equal(resolution.ok, true);
});

// ── the separation: tagging a bot is not switching the chat's agent ─────────

test("a switch row stays a switch action, never a second mention row", () => {
  const rows = m.buildMentionRows({ agents: ROSTER, allowSwitch: true });
  const tag = rows.find((r) => r.id === "bot:ada");
  const sw = rows.find((r) => r.id === "switch:ada");
  assert.ok(tag && sw);
  assert.equal(tag.mode, "mention");
  assert.equal(tag.switchHandle, undefined, "a tag row never re-points the conversation");
  assert.equal(sw.mode, "switch");
  assert.equal(sw.switchHandle, "ada", "the switch row still names what it switches to");
  assert.notEqual(sw.id, tag.id);
  assert.match(sw.subtitle, /agent for this chat/i);
});

test("the group composer inserts the same bare handle", () => {
  const composer = readFileSync(
    new URL("../../src/components/groups/MentionComposer.tsx", import.meta.url),
    "utf8",
  );
  assert.ok(
    composer.includes("token: `@${handle}`"),
    "the group composer writes the bare handle",
  );
  assert.equal(
    composer.includes("@bot:"),
    false,
    "the group composer writes no 'bot:' the server cannot resolve",
  );
});
