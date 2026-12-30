import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { stubModuleExports } from "../support/transitive-import-stubs.mjs";

const source = ts.transpileModule(
  readFileSync(new URL("../../src/lib/bot-subagent-preset.ts", import.meta.url), "utf8"),
  { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } },
).outputText;

function fixture(responses) {
  const calls = [];
  const request = async (path, method, payload) => {
    calls.push({ path, method, body: payload });
    const response = responses.shift();
    assert.ok(response, `No response queued for ${path}`);
    if (response instanceof Error) throw response;
    return response;
  };
  const exports = {};
  new Function("exports", "require", "process", "console", source)(
    exports,
    (name) => {
      if (name === "./api-envelope") return stubModuleExports(name);
      assert.equal(name, "./http");
      return {
        get: (path) => request(path, "GET"),
        send: (path, method, payload) => request(path, method, payload),
      };
    },
    { env: {} },
    { error: () => {} },
  );
  return { calls, client: exports };
}

test("preset catalog reads complete server contributions", async () => {
  const { calls, client } = fixture([
    {
      data: [
        {
          id: "deep-research",
          name: "Deep research",
          description: "A research specialist",
          role: "researcher",
          max_steps: 150,
        },
      ],
    },
  ]);
  assert.deepEqual(await client.fetchSubagentPresets(), [
    {
      id: "deep-research",
      name: "Deep research",
      description: "A research specialist",
      role: "researcher",
      max_steps: 150,
    },
  ]);
  assert.equal(calls[0].path, "/presets");
});

test("preset catalog rejects malformed contributions instead of treating them as absent", async () => {
  const { client } = fixture([{ data: [{ id: "deep-research" }] }]);
  await assert.rejects(client.fetchSubagentPresets(), /malformed subagent preset/);
});

test("preset selection uses the bot scoped read path", async () => {
  const { calls, client } = fixture([{ bot_id: "quill", preset_id: "deep-research" }]);
  assert.deepEqual(await client.fetchBotSubagentPreset("quill/name"), {
    bot_id: "quill",
    preset_id: "deep-research",
  });
  assert.equal(calls[0].path, "/bots/quill%2Fname/subagent-preset");
});

test("preset writes carry the selected ID and return the server's persisted selection", async () => {
  const { calls, client } = fixture([{ bot_id: "quill", preset_id: null }]);
  assert.deepEqual(await client.saveBotSubagentPreset("quill", "deep-research"), {
    bot_id: "quill",
    preset_id: null,
  });
  assert.equal(calls[0].method, "PUT");
  assert.deepEqual(calls[0].body, { preset_id: "deep-research" });
});

test("preset writes refuse a response for another bot", async () => {
  const { client } = fixture([{ bot_id: "other", preset_id: "deep-research" }]);
  await assert.rejects(client.saveBotSubagentPreset("quill", "deep-research"), /different bot/);
});

test("preset reads keep backend failures visible to the caller", async () => {
  const { client } = fixture([new Error("The preset plugin is unavailable.")]);
  await assert.rejects(client.fetchSubagentPresets(), /preset plugin is unavailable/);
});
