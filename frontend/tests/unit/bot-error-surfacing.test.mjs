// bot-error-surfacing.test.mjs - a failed read is a failure, not an empty answer.
//
// Two defects, three pins:
//
//  1. `lib/bots.ts` swallowed its read errors: `fetchBots` resolved `[]` and
//     `fetchBot` resolved `null`, each after a `console.error`. A caller could
//     not tell "the Gateway reported no bots" from "the Gateway did not
//     answer", so a broken registry rendered as an empty fleet.
//  2. `components/bots/bot-detail-loader.ts` accepted any JSON body as a bot
//     profile and started the whole per-bot fan-out on it. A malformed answer
//     must reject with the payload's problem and probe nothing.
//
// (1) lives in `lib/bots.ts`, which this lane does not own: the tests are the
// handoff to that lane's integrator. (2) is fixed here.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";
import { commonJsModule } from "../support/test-modules.mjs";
import { requireStub, stubModuleExports } from "../support/transitive-import-stubs.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

/** Load `lib/bots.ts` with only its transport replaced by `apiFetch`. */
function loadBots(apiFetch) {
  return commonJsModule("bots", {
    require: requireStub({ "./api-client": { apiFetch } }),
  });
}

/* ── The roster read ───────────────────────────────────────────────────── */

test("fetch_bots_failure_is_not_an_empty_list", async () => {
  const bots = loadBots(async () => {
    throw new Error("HTTP 503: the bot registry is unavailable");
  });
  // [] is the claim "the server reported no bots". A failed read must reject
  // with the server's own reason instead of making that claim.
  await assert.rejects(() => bots.fetchBots(), /HTTP 503/);
});

test("fetch_bots still resolves the server's roster on success", async () => {
  const bots = loadBots(async () => ({
    json: async () => ({ bots: [{ name: "coder" }] }),
  }));
  const roster = await bots.fetchBots();
  assert.equal(roster.length, 1);
  assert.equal(roster[0].name, "coder");
});

/* ── The single-bot read ───────────────────────────────────────────────── */

test("fetch_bot_failure_is_not_null_with_console_error", async () => {
  const bots = loadBots(async () => {
    throw new Error("HTTP 500: the profile store is down");
  });
  // `null` reads as "there is no such bot". The read failed, so it rejects
  // with the reason it failed - a console line is not an answer to the caller.
  await assert.rejects(() => bots.fetchBot("coder"), /HTTP 500/);
});

/* ── The existence-first loader ────────────────────────────────────────── */

/** Transpile the loader and evaluate it as CommonJS with the given imports. */
function loadLoader(deps) {
  const source = read("../../src/components/bots/bot-detail-loader.ts");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const module = { exports: {} };
  new Function("exports", "require", "module", compiled)(
    module.exports,
    (specifier) => {
      if (Object.hasOwn(deps, specifier)) return deps[specifier];
      throw new Error(`Unexpected dependency ${JSON.stringify(specifier)}`);
    },
    module,
  );
  return module.exports;
}

/** A loader harness whose existence read answers `body` (or throws it). */
function loaderHarness(answer) {
  const reads = [];
  const bundles = [];
  const loader = loadLoader({
    "@/lib/api-client": {
      apiFetch: async (path) => {
        reads.push(path);
        const body = typeof answer === "function" ? answer(path) : answer;
        if (body instanceof Error) throw body;
        return { json: async () => body };
      },
    },
    "@/lib/bots": { normalizeBot: (raw) => raw },
    "@/lib/bot-detail": {
      fetchBotDetail: async (name) => {
        bundles.push(name);
        return { profile: { state: "ok", value: { name } } };
      },
    },
  });
  return { loader, reads, bundles };
}

test("bot_detail_loader_rejects_malformed_payload", async () => {
  for (const body of [
    { data: 42 },
    { error: "no profile here" },
    {},
    "not an object",
    null,
    [{ name: "an array is not a profile" }],
  ]) {
    const { loader, reads, bundles } = loaderHarness(body);
    await assert.rejects(
      () => loader.loadBotDetail("mystery-bot"),
      /malformed|no bot name/,
      `payload ${JSON.stringify(body)} must be refused`,
    );
    assert.equal(reads.length, 1, "one existence read");
    assert.deepEqual(bundles, [], "a malformed profile must not start the per-bot fan-out");
  }
});

test("a well-formed profile answer still loads and fans out", async () => {
  const { loader, bundles } = loaderHarness({ name: "sweep-bot" });
  const result = await loader.loadBotDetail("sweep-bot");
  assert.equal(result.state, "known");
  assert.deepEqual(bundles, ["sweep-bot"]);
});

test("a 404 is still the missing-bot state, not a malformed payload", async () => {
  const { loader, bundles } = loaderHarness(
    Object.assign(new Error("Request failed (HTTP 404). Not found."), { kind: "http", status: 404 }),
  );
  const result = await loader.loadBotDetail("no-such-bot");
  assert.equal(result.state, "unknown");
  assert.deepEqual(bundles, []);
});

/* ── The evolution ledger's typed rows ─────────────────────────────────── */

function loadEvolutionRead() {
  const source = read("../../src/components/bots/evolution-read.ts");
  const compiled = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const module = { exports: {} };
  new Function("exports", "require", "module", compiled)(
    module.exports,
    (specifier) => {
      if (specifier === "@/lib/api-envelope") return stubModuleExports("./api-envelope");
      throw new Error(`Unexpected dependency ${JSON.stringify(specifier)}`);
    },
    module,
  );
  return module.exports;
}

test("evolution_ledger_rows_are_normalized_not_cast", () => {
  const evolution = loadEvolutionRead();
  const proposals = evolution.proposalRows({
    data: [
      { id: "p1", state: "pending", base_version: "3" },
      {},
    ],
  });
  assert.equal(proposals[0].id, "p1");
  assert.equal(proposals[0].state, "pending");
  assert.equal(proposals[0].base_version, null, "a string is not a version");
  assert.equal(proposals[1].id, "");
  assert.equal(proposals[1].state, null, "an absent state is unknown, never the word 'rejected'");
  assert.throws(() => evolution.proposalRows({}), /no list/);

  const evidence = evolution.parseEvidence(
    '{"runs": 4, "errors": "many", "suggested_skills": [{"name": "web"}, {}, 7]}',
  );
  assert.equal(evidence.runs, 4);
  assert.equal(evidence.errors, null);
  assert.deepEqual(evidence.suggestedSkills, ["web"]);
  assert.deepEqual(evolution.parseEvidence("not json"), {
    runs: null,
    errors: null,
    suggestedSkills: [],
  });
});

/* ── The failure is scoped to the thing that failed ───────────────────── */

test("a stale event-poll error is cleared by a new read and by the poll effect", () => {
  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /setEventPollError\(errText\(err\)\)/, "a failed poll is kept, not swallowed");
  const clears = view.match(/setEventPollError\(null\)/g) ?? [];
  assert.ok(
    clears.length >= 2,
    "a new full read and the poll effect itself must clear the previous bot's failure",
  );
  assert.match(view, /The live event poll failed:/);
  assert.match(view, /last successful read, not current/, "the notice says the list is stale");
});

test("a malformed profile is not dressed as a 404", () => {
  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /missing\.kind === "not-found" \?/, "the 404 badge is chosen by kind");
  assert.match(view, /value="bot not found"/, "the 404 vocabulary stays for the 404");
  assert.match(view, /value="profile unreadable"/, "an unusable answer gets a neutral badge");
  assert.match(view, /kind: "unreadable"/, "the loader's rejection is recorded as unreadable");
});
