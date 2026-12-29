// memory-status.test.mjs — the GET /memory/status client and the surface that
// renders it.
//
// The Phoenix runtime answers `/api/memory/status` with
// `{scope, retrieval_enabled, retrieval_limit, retention_days, local_items,
// tiers: [{tier, count}]}`. It does not report `config.enabled` or extraction
// health. This file pins the route/verb, the strict field mapping (absent →
// null, never 0/false), and the component's refusal to claim a health or
// extraction state the runtime did not send.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { controllableHttpStubUrl, moduleUrl } from "../support/test-modules.mjs";

const stubUrl = controllableHttpStubUrl();

// W2's `./sse-channel` is supplied by the shared helper (real source); only
// the transport is recorded by this harness.
const memory = await import(moduleUrl("memory", {
  stubs: { "./http": stubUrl, "./sse-channel": moduleUrl("sse-channel"), "./api-envelope": moduleUrl("api-envelope") },
}));
const { setHttpHandler, ApiError } = await import(stubUrl);

const runtimeStatus = {
  scope: "workspace",
  retrieval_enabled: true,
  retrieval_limit: 8,
  retention_days: 30,
  local_items: 3,
  tiers: [
    { tier: "episodic", count: 2 },
    { tier: "semantic", count: 1 },
  ],
};

test("fetchMemoryStatus reads exactly GET /memory/status and maps the runtime contract", async () => {
  setHttpHandler((path, method) => {
    assert.equal(path, "/memory/status");
    assert.equal(method, "GET");
    return runtimeStatus;
  });

  assert.deepEqual(await memory.fetchMemoryStatus(), runtimeStatus);
});

test("absent runtime fields map to null — never to 0 or false", async () => {
  setHttpHandler(() => ({
    scope: null,
    retrieval_enabled: null,
    retrieval_limit: null,
    retention_days: null,
    local_items: null,
    tiers: null,
  }));

  assert.deepEqual(await memory.fetchMemoryStatus(), {
    scope: null,
    retrieval_enabled: null,
    retrieval_limit: null,
    retention_days: null,
    local_items: null,
    tiers: [],
  });
});

test("tier names are preserved verbatim and a missing count is not coerced to zero", async () => {
  setHttpHandler(() => ({
    scope: "workspace",
    retrieval_enabled: false,
    retrieval_limit: 4,
    retention_days: 7,
    local_items: 0,
    tiers: [
      { tier: "working", count: 3 },
      { tier: "future-tier", count: null },
    ],
  }));

  const status = await memory.fetchMemoryStatus();
  assert.deepEqual(status.tiers, [
    { tier: "working", count: 3 },
    { tier: "future-tier", count: null },
  ]);
  assert.equal(status.retrieval_enabled, false);
  assert.equal(status.local_items, 0);
});

test("belief reconciliation maps conflict evidence and maintenance counts", async () => {
  setHttpHandler((path, method, payload) => {
    assert.equal(path, "/memory/cognitive/reconcile");
    assert.equal(method, "POST");
    assert.deepEqual(payload, {});
    return {
      scope: "workspace",
      reconciled_count: 1,
      conflicts_detected_count: 1,
      conflicts_truncated: false,
      details: [{
        n1: "Phoenix uses SurrealDB",
        n2: "Phoenix uses SQLite",
        reason: "direct value contradiction",
        first_id: "fact-new",
        second_id: "fact-old",
      }],
      expired_working: 1,
      cleared_working: 1,
      cancelled_intentions: 0,
    };
  });

  assert.deepEqual(await memory.triggerBeliefReconciliation(), {
    scope: "workspace",
    reconciled_count: 1,
    conflicts_detected_count: 1,
    conflicts_truncated: false,
    details: [{
      n1: "Phoenix uses SurrealDB",
      n2: "Phoenix uses SQLite",
      reason: "direct value contradiction",
      first_id: "fact-new",
      second_id: "fact-old",
    }],
    expired_working: 1,
    cleared_working: 1,
    cancelled_intentions: 0,
  });
});

test("a malformed status envelope is a failure, not an empty store", async () => {
  setHttpHandler(() => null);

  await assert.rejects(memory.fetchMemoryStatus(), /malformed memory status/);
});

test("a failed status read rejects with the runtime's reason", async () => {
  setHttpHandler(() => {
    throw new ApiError(501, "memory status is not available on this runtime");
  });

  await assert.rejects(
    () => memory.fetchMemoryStatus(),
    (err) => err instanceof ApiError && err.status === 501 && /memory status/.test(err.message),
  );
});

test("summarizeTierBreakdown reports coverage without summing the tiers", () => {
  assert.deepEqual(memory.summarizeTierBreakdown([]), { listed: 0, counted: 0, uncounted: 0 });
  assert.deepEqual(
    memory.summarizeTierBreakdown([
      { tier: "working", count: 3 },
      { tier: "future-tier", count: null },
    ]),
    { listed: 2, counted: 1, uncounted: 1 },
  );
});

test("MemorySection keeps local_items and the tier breakdown as separate, labelled sources", () => {
  const src = readFileSync(
    new URL("../../src/components/sections/MemorySection.tsx", import.meta.url),
    "utf8",
  );

  // A summed tier total is the bug: tiers and local_items are different
  // universes, so no single number may be presented as their total.
  assert.doesNotMatch(src, /totalTierCount/);
  assert.doesNotMatch(src, /tiers\.reduce/);

  // Both reads are rendered, separately and with their origin named.
  assert.match(src, /status\.local_items/);
  assert.match(src, /status\.tiers\.map/);
  assert.match(src, /Memory plugin tier breakdown/);
  assert.match(src, /never summed with it/);
  // A tier the plugin did not consult is absent, not zero.
  assert.match(src, /not the same as\s+measured zero/);
});

test("MemorySection renders the runtime contract and does not invent health or nested metrics", () => {
  const src = readFileSync(
    new URL("../../src/components/sections/MemorySection.tsx", import.meta.url),
    "utf8",
  );

  // The status card reads the fields the runtime actually sends.
  assert.match(src, /status\.retrieval_enabled/);
  assert.match(src, /status\.retrieval_limit/);
  assert.match(src, /status\.retention_days/);
  // `local_items` is backed by the repository count and is shown as a measured total.
  assert.match(src, /status\.local_items/);

  // Tier counts are a flat array, not the old nested semantic_graph object.
  assert.match(src, /cognitive\.tiers\.map/);
  assert.doesNotMatch(src, /cognitive\.tiers\.semantic_graph/);
  assert.doesNotMatch(src, /cognitive\.tiers\.working_memory/);

  // The old gateway-only claims are gone rather than rendered as zero/healthy.
  assert.doesNotMatch(src, /status\.config/);
  assert.doesNotMatch(src, /extractionHealthBadge|L1CaptureCard|MemoryHealthCard/);
  assert.doesNotMatch(src, /Sleep\/Dream/);
  assert.doesNotMatch(src, /composite_score|bm25_score|vector_score|graph_score|temporal_score/);

  // Recall and prospective rows use the runtime's fields.
  assert.match(src, /recallResult\.hits/);
  assert.match(src, /item\.intent/);
  assert.match(src, /item\.state/);

  // The runtime does not report extraction health; the surface says so instead
  // of substituting a green badge.
  assert.match(src, /does not report extraction health/);
  assert.match(src, /not reported/);
});

test("MemorySection is navigated by the shared PageHeader and PageTabs patterns", () => {
  const src = readFileSync(
    new URL("../../src/components/sections/MemorySection.tsx", import.meta.url),
    "utf8",
  );
  const sharedPanel = readFileSync(
    new URL("../../src/components/sections/SectionTabPanel.tsx", import.meta.url),
    "utf8",
  );

  // The page title and the domain tablist come from the shared patterns, not
  // from a local header and a hand-rolled row of buttons.
  assert.match(src, /import\s*\{[^}]*PageHeader[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(src, /import\s*\{[^}]*PageTabs[^}]*\}\s*from\s*"@\/components\/patterns"/);
  assert.match(src, /<PageHeader[\s\S]*?title="Memory"/);
  assert.match(src, /<PageTabs[\s\S]*?aria-label="Memory domains"/);

  // Every domain uses the shared labelled panel; the eight real domains survive.
  assert.match(src, /import \{ SectionTabPanel \} from "\.\/SectionTabPanel"/);
  assert.match(src, /<SectionTabPanel label=\{TAB_LABELS\.overview\}/);
  assert.match(sharedPanel, /role="tabpanel"/);
  assert.match(sharedPanel, /aria-label=\{props\.label\}/);
  for (const domain of [
    "Overview",
    "Recall",
    "Semantic Beliefs",
    "Procedural Skills",
    "Working Memory",
    "Facts",
    "Substrate",
    "Reminders",
  ]) {
    assert.match(src, new RegExp(`"${domain}"`), `missing memory domain ${domain}`);
  }
});
