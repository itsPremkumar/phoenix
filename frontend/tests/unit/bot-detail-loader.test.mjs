import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import ts from "@typescript/typescript6";

/**
 * D-33 regression coverage: an unknown bot handle must cost ONE read.
 *
 * The defect: opening `/bots/no-such-bot` fired every bot-scoped endpoint
 * twice (once per StrictMode mount replay), so the page produced 22 404s
 * before it could honestly say the bot was unknown. The fix resolves the bot
 * first and only fans out when it exists; concurrent mounts share the
 * existence read.
 *
 * These tests execute the loader itself against recording stubs - the same
 * "pure logic, no DOM" layer `bot-detail-ux.test.mjs` uses for the hub's
 * summary helpers - so the fan-out is counted, not grepped.
 */

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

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

const notFound = () =>
  Object.assign(new Error("Request failed (HTTP 404). Not found."), { kind: "http", status: 404 });

/**
 * A loader wired to recording stubs.
 *
 * `respond(path)` answers the existence read: a profile object for a known
 * bot, or an Error to reject with. `fetchBotDetail` records every fan-out so
 * the tests can assert it never starts for an unknown handle.
 */
function harness(respond) {
  const reads = [];
  const bundles = [];
  const apiFetch = async (path) => {
    reads.push(path);
    const answer = respond(path);
    if (answer instanceof Error) throw answer;
    return { json: async () => answer };
  };
  const fetchBotDetail = async (name) => {
    bundles.push(name);
    return { profile: { state: "ok", value: { name } } };
  };
  const loader = loadLoader({
    "@/lib/api-client": { apiFetch },
    "@/lib/bots": { normalizeBot: (raw) => raw },
    "@/lib/bot-detail": { fetchBotDetail },
  });
  return { loader, reads, bundles };
}

test("an unknown handle is resolved once and probes no sub-resource", async () => {
  const { loader, reads, bundles } = harness(() => notFound());
  const result = await loader.loadBotDetail("no-such-bot-d1217a");
  assert.equal(result.state, "unknown");
  assert.match(result.reason, /404/, "the server's own reason is kept");
  assert.deepEqual(reads, ["/bots/no-such-bot-d1217a"], "one existence read, nothing else");
  assert.deepEqual(bundles, [], "a 404 must not start the 11-read fan-out");
});

test("a known handle fans out exactly once, after the existence read", async () => {
  const { loader, reads, bundles } = harness(() => ({ name: "sweep-bot-d1217a" }));
  const result = await loader.loadBotDetail("sweep-bot-d1217a");
  assert.equal(result.state, "known");
  assert.deepEqual(reads, ["/bots/sweep-bot-d1217a"]);
  assert.deepEqual(bundles, ["sweep-bot-d1217a"]);
});

test("StrictMode's replayed mount shares the existence read and fans out once", async () => {
  const { loader, reads, bundles } = harness(() => ({ name: "sweep-bot-d1217a" }));
  let current = 1;
  const first = loader.loadBotDetail("sweep-bot-d1217a", () => current === 1);
  // The replay bumps the generation before the shared read settles.
  current = 2;
  const second = loader.loadBotDetail("sweep-bot-d1217a", () => current === 2);
  const [superseded, applied] = await Promise.all([first, second]);
  assert.equal(superseded, null, "the superseded mount applies nothing");
  assert.equal(applied.state, "known");
  assert.deepEqual(reads, ["/bots/sweep-bot-d1217a"], "both mounts join one existence read");
  assert.deepEqual(bundles, ["sweep-bot-d1217a"], "only the current mount fans out");
});

test("a settled existence read is not cached: the next load re-reads", async () => {
  const { loader, reads, bundles } = harness(() => ({ name: "sweep-bot-d1217a" }));
  await loader.loadBotDetail("sweep-bot-d1217a");
  await loader.loadBotDetail("sweep-bot-d1217a");
  assert.equal(reads.length, 2, "each load resolves the bot again");
  assert.equal(bundles.length, 2);
});

test("a non-404 existence failure does not claim the bot is missing", async () => {
  const { loader, reads, bundles } = harness(() =>
    Object.assign(new Error("Request failed (HTTP 500)."), { kind: "http", status: 500 }),
  );
  const result = await loader.loadBotDetail("sweep-bot-d1217a");
  // The profile route being down is not proof the bot does not exist, so the
  // page keeps its independent sections rather than a fabricated 404 state.
  assert.equal(result.state, "known");
  assert.equal(reads.length, 1);
  assert.deepEqual(bundles, ["sweep-bot-d1217a"]);
});

test("the page renders the honest unknown state instead of mounting the probing panels", () => {
  const view = read("../../src/components/bots/BotDetailView.tsx");
  assert.match(view, /loadBotDetail\(/, "the page loads through the existence-first loader");
  assert.match(view, /result\.state === "unknown"/, "a 404 has its own state");
  assert.match(view, /if \(missing !== null\) \{/, "an unknown bot renders the honest state and stops");
  // The early return must not mount the readers that probe sub-resources: the
  // settings/screen/evolution/logs panels only appear in the normal branch.
  const tabsAt = view.indexOf("<AgentHubTabs");
  const unknownBranch = view.slice(view.lastIndexOf("if (missing !== null)", tabsAt), tabsAt);
  for (const panel of ["BotSettingsPanel", "BotScreenPanel", "BotEvolutionPanel", "BotLogsPanel"]) {
    assert.doesNotMatch(unknownBranch, new RegExp(`<${panel}\\b`), `${panel} must not mount for an unknown bot`);
  }
  assert.match(view, /The bot profile could not be loaded\./, "the honest sentence survives");
  assert.match(view, /unknown,\s*\n?\s*not empty/, "unknown is never rendered as empty");
  assert.match(view, /if \(missing !== null\) return;/, "the event poll stops for an unknown bot");
});
