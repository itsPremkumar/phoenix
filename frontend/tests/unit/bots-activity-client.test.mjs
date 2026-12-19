import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

/**
 * The roster activity projection is the one place the UI shows *message
 * content* it did not ask a bot for, so the client contract matters as much as
 * the mapping: the roster route implements no activity projection today, so the
 * client must not request one, and an unrequested projection has to stay
 * unknown rather than collapsing into "0 unread".
 */

const compiled = new Map(
  ["api-client", "bots"].map((name) => [
    name,
    ts.transpileModule(readFileSync(new URL(`../../src/lib/${name}.ts`, import.meta.url), "utf8"), {
      compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
    }).outputText,
  ]),
);

function load(name, dependencies = {}) {
  const exports = {};
  new Function("exports", "require", "process", "console", "fetch", compiled.get(name))(
    exports,
    (dependency) => {
      assert.ok(Object.hasOwn(dependencies, dependency), `Unexpected dependency: ${dependency}`);
      return dependencies[dependency];
    },
    { env: {} },
    { error: () => {} },
    () => {
      throw new Error("Raw fetch must not be used");
    },
  );
  return exports;
}

const BASE_ROW = {
  name: "coder",
  display_name: "Coder",
  role: "Backend Engineer",
  department: "engineering",
  status: "active",
  avatar: "",
  toolsets: [],
  skills: [],
  capabilities: [],
  responsibilities: [],
  routines: [],
  task_stats: {},
};

function rosterClient(rows) {
  const calls = [];
  const bots = load("bots", {
    "./api-client": {
      apiFetch: async (path) => {
        calls.push(path);
        return { json: async () => ({ bots: rows }) };
      },
    },
  });
  return { calls, bots };
}

test("the default roster read does not request the activity projection", async () => {
  const { calls, bots } = rosterClient([BASE_ROW]);
  await bots.fetchBots();
  assert.equal(calls.length, 1);
  assert.ok(!calls[0].includes("activity"), `expected no activity param, got ${calls[0]}`);
});

test("asking for activity maps every projected field the payload carries", async () => {
  const { calls, bots } = rosterClient([
    {
      ...BASE_ROW,
      unread_count: 3,
      last_message_preview: "ship it",
      last_message_at: 1750000000,
      last_message_sender: "alpha",
      last_message_withheld: false,
    },
  ]);
  const [bot] = await bots.fetchBots({ activity: true });
  // GET /api/bots has no activity projection (ListBotsQuery reads status,
  // department and limit only). Requesting one asked the server for data it
  // never sent; the client now skips the dead parameter and maps whatever
  // activity fields a payload really carries (the profile route does).
  assert.ok(!calls[0].includes("activity"), `the unimplemented projection must not be requested: ${calls[0]}`);
  assert.equal(bot.unread_count, 3);
  assert.equal(bot.last_message_preview, "ship it");
  assert.equal(bot.last_message_at, 1750000000);
  assert.equal(bot.last_message_sender, "alpha");
  assert.equal(bot.last_message_withheld, false);
});

test("an unrequested projection stays null instead of reading as zero unread", async () => {
  const { bots } = rosterClient([BASE_ROW]);
  const [bot] = await bots.fetchBots();
  // "Nobody asked" and "the server measured zero" are different claims, and
  // only the first one is true here.
  assert.equal(bot.unread_count, null);
  assert.equal(bot.last_message_preview, null);
  assert.equal(bot.last_message_at, null);
  assert.equal(bot.last_message_sender, null);
  assert.equal(bot.last_message_withheld, false);
});

test("the live `unread_messages` counter maps onto unread_count", async () => {
  // The Rust routes name the counter `unread_messages` (on the profile row, or
  // beside `data` in the single-bot envelope). Reading only `unread_count`
  // kept every badge at "not reported" over a payload that carried the count.
  const { bots } = rosterClient([{ ...BASE_ROW, unread_messages: 2 }]);
  const [bot] = await bots.fetchBots({ activity: true });
  assert.equal(bot.unread_count, 2);

  const outer = bots.normalizeBot({ data: { ...BASE_ROW }, unread_messages: 5 });
  assert.equal(outer.unread_count, 5, "the single-bot envelope carries the counter beside `data`");
});

test("the older `unread_count` name still wins when both are present", async () => {
  const { bots } = rosterClient([{ ...BASE_ROW, unread_count: 1, unread_messages: 9 }]);
  const [bot] = await bots.fetchBots({ activity: true });
  assert.equal(bot.unread_count, 1);
});

test("a withheld message keeps its null preview and its withheld flag", async () => {
  const { bots } = rosterClient([
    { ...BASE_ROW, unread_count: 1, last_message_preview: null, last_message_at: 1750000000, last_message_withheld: true },
  ]);
  const [bot] = await bots.fetchBots({ activity: true });
  assert.equal(bot.last_message_preview, null, "the server withheld the body, so no text may be invented");
  assert.equal(bot.last_message_withheld, true, "the UI needs the flag to explain the gap");
  assert.equal(bot.unread_count, 1);
  assert.equal(bot.last_message_at, 1750000000, "a withheld message still happened, and its time is known");
});

test("filters travel together; the unimplemented opt-in stays off the wire", async () => {
  const { calls, bots } = rosterClient([BASE_ROW]);
  await bots.fetchBots({ status: "active", department: "engineering", activity: true });
  assert.ok(calls[0].includes("status=active"), calls[0]);
  assert.ok(calls[0].includes("department=engineering"), calls[0]);
  assert.ok(!calls[0].includes("activity"), calls[0]);
});
