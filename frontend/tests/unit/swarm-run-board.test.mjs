// swarm-run-board.test.mjs — the chat board's honesty rules.
//
// A coordinator swarm executes in the Gateway's swarm runtime, so no stream
// event describes it. The chat board therefore reads the owner-scoped swarm
// list (the same source Team Ops reads) and must obey the same honesty rules
// without owning any lifecycle control:
//
// - only non-terminal swarms appear (finished runs stay in Team Ops history);
// - a failed refresh keeps the previous rows and names the reason — it never
//   reads as "nothing is running";
// - polling stops when nothing is refreshable (Team Ops' cadence and guard);
// - the component is read-only: it imports no mutating swarm action;
// - ChatView mounts it, and the mount hands lifecycle control to Team Ops.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";
import ts from "@typescript/typescript6";
import { lucideReactUrl as lucideUrl } from "../support/lucide-entry.mjs";
import {
  controllableHttpStubUrl,
  moduleUrl,
  rewriteModuleImports,
  stubUrl as makeStubUrl,
} from "../support/test-modules.mjs";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");

// ---------------------------------------------------------------------------
// The real chain runs here: board → teamops.ts (real projections) → a stubbed
// http layer. The projections under test (`swarmProgress`,
// `swarmProgressLabel`, `isTerminalSwarmStatus`) are pure, so the stub never
// fires for them; its job is only to satisfy the import so `listSwarms` etc.
// exist without a server. teamops is loaded first via its own `moduleUrl`,
// then stubbed into the board — the same dependency-first pattern as
// kanban-board.
// ---------------------------------------------------------------------------

const stubUrl = controllableHttpStubUrl();
const teamopsUrl = moduleUrl("teamops", {
  stubs: { "./http": stubUrl, "./api-envelope": moduleUrl("api-envelope") },
});
const { swarmRunRows, swarmRecoveryBanner } = await import(
  moduleUrl("swarm-run-board", { stubs: { "@/lib/teamops": teamopsUrl } })
);

// ---------------------------------------------------------------------------
// swarmRunRows: which swarms belong on the chat board
// ---------------------------------------------------------------------------

const swarm = (over = {}) => ({
  id: "swm-abc123",
  objective: "Survey the implementation plan",
  status: "running",
  mode: "read_fanout",
  maxConcurrency: 8,
  progress: { total: 12, completed: 5, running: 3, pending: 4 },
  ...over,
});

test("non-terminal swarms carry their honest row", () => {
  const rows = swarmRunRows([swarm()]);
  assert.deepEqual(
    rows.map((r) => ({
      id: r.id,
      status: r.status,
      paused: r.paused,
      topology: r.topology,
      requestedConcurrency: r.requestedConcurrency,
    })),
    [
      {
        id: "swm-abc123",
        status: "running",
        paused: false,
        topology: "read_fanout",
        requestedConcurrency: "ceiling 8",
      },
    ],
  );
  // The progress label is the Team Ops DAG's own language, reused verbatim.
  assert.ok(rows[0].progressLabel.length > 0);
  assert.ok(rows[0].progressLabel !== "undefined");
});

test("a planning swarm is disclosed as not started, never counted as running", () => {
  const [row] = swarmRunRows([swarm({ status: "planning" })]);
  assert.equal(row.notStarted, true);
  assert.equal(row.status, "planning");
  assert.equal(swarmRunRows([swarm()])[0].notStarted, false);

  const component = read("../../src/components/SwarmRunBoard.tsx");
  assert.ok(component.includes("not started"), "the header names never-started swarms");
  assert.ok(
    !component.includes("rows.length} running"),
    "the header must not call every row running",
  );
});

test("paused swarms stay visible and say so — they are not running", () => {
  const [row] = swarmRunRows([swarm({ status: "paused" })]);
  assert.equal(row.paused, true);
  assert.equal(row.status, "paused");
});

test("terminal swarms disappear from chat; Team Ops keeps the history", () => {
  const rows = swarmRunRows([
    swarm({ id: "swm-live" }),
    swarm({ id: "swm-done", status: "completed" }),
    swarm({ id: "swm-died", status: "failed" }),
    swarm({ id: "swm-cut", status: "cancelled" }),
    swarm({ id: "swm-broke", status: "budget_exhausted" }),
    swarm({ id: "swm-stuck", status: "stalled" }),
  ]);
  assert.deepEqual(
    rows.map((r) => r.id),
    ["swm-live"],
  );
});

test("an unreported topology and an auto ceiling are disclosed, never defaulted", () => {
  const [noMode] = swarmRunRows([swarm({ mode: undefined, maxConcurrency: 0 })]);
  assert.equal(noMode.topology, "");
  assert.equal(noMode.requestedConcurrency, "auto-sized");

  const [noConcurrency] = swarmRunRows([swarm({ maxConcurrency: undefined })]);
  assert.equal(noConcurrency.requestedConcurrency, "auto-sized");
});

test("an empty list is an empty answer, not an error", () => {
  assert.deepEqual(swarmRunRows([]), []);
});

// ---------------------------------------------------------------------------
// Component source pins: read-only monitor + ChatView mount
// ---------------------------------------------------------------------------

test("the board mutates nothing: no lifecycle action reaches it", () => {
  const component = read("../../src/components/SwarmRunBoard.tsx");
  for (const forbidden of ["swarmAction(", "createSwarm(", "run-async", "SWARM_ACTIONS"]) {
    assert.ok(
      !component.includes(forbidden),
      `SwarmRunBoard must stay read-only; found "${forbidden}"`,
    );
  }
  assert.ok(
    component.includes("onOpenTeamOps"),
    "the board hands the operator to Team Ops instead of mutating",
  );
});

test("the board's polling follows the Team Ops discipline", () => {
  const component = read("../../src/components/SwarmRunBoard.tsx");
  assert.ok(component.includes("hasRefreshableSwarms"), "polls only while a swarm is refreshable");
  assert.ok(component.includes("loadingRef"), "prevents overlapping reads");
  assert.ok(
    !component.includes("setInterval(() => {\n      void loadList();\n    }, 1000)"),
    "does not invent its own faster cadence",
  );
});

test("ChatView mounts the board pinned to the swarm it dispatched, never reconstructs swarm data from prose", () => {
  const chatView = [
    read("../../src/components/ChatView.tsx"),
    read("../../src/components/chat/ComposerFooter.tsx"),
  ].join("\n");
  assert.match(
    chatView,
    /const SwarmRunBoard = dynamic\(\s*\(\) => import\("@\/components\/SwarmRunBoard"\)\.then\(\(m\) => \(\{ default: m\.SwarmRunBoard \}\)\)/,
    "the footer declares the board lazily, resolving the named export",
  );
  assert.match(
    chatView,
    /<SwarmRunBoard\s+swarmId=\{pinnedSwarmId \?\? undefined\}\s+onOpenTeamOps=\{/,
    "ChatView mounts the board pinned to the dispatch's swarm id",
  );
});

test("a failed first read is named, never silent, and never 'no swarm is running'", () => {
  const component = read("../../src/components/SwarmRunBoard.tsx");
  assert.ok(
    /this is not a claim that no swarm is running/.test(component.replace(/\s+/g, " ")),
    "the empty-list-with-error state contradicts 'nothing running'",
  );
  assert.ok(
    /if \(!readError\) return null;/.test(component),
    "a successful empty read may hide the board — a failed one may not",
  );
});

test("the projection maps through the shared teamops projections, not a second copy", () => {
  const lib = read("../../src/lib/swarm-run-board.ts");
  assert.ok(lib.includes('from "@/lib/teamops"'), "swarm-run-board reuses the teamops mapping");
  assert.ok(lib.includes("swarmProgressLabel("), "progress language is the DAG's own");
});

// ---------------------------------------------------------------------------
// The recovered banner (plan 3.1): display only, keyed on the server's string.
// ---------------------------------------------------------------------------

test("the banner names the count and the server's terminal_reason verbatim", () => {
  const banner = swarmRecoveryBanner([
    swarm({ id: "swm-a", status: "paused", terminalReason: "process_restart_requires_resume" }),
    swarm({ id: "swm-b" }),
  ]);
  assert.deepEqual(banner, { count: 1, terminalReason: "process_restart_requires_resume" });
  const many = swarmRecoveryBanner([
    swarm({ id: "swm-a", status: "paused", terminalReason: "process_restart_requires_resume" }),
    swarm({ id: "swm-b", status: "paused", terminalReason: "process_restart_requires_resume" }),
  ]);
  assert.equal(many.count, 2);
});

test("a pause without the restart reason never renders a recovery banner", () => {
  assert.equal(swarmRecoveryBanner([swarm({ status: "paused" })]), null);
  assert.equal(
    swarmRecoveryBanner([swarm({ status: "paused", terminalReason: "operator_paused" })]),
    null,
  );
  assert.equal(swarmRecoveryBanner([swarm()]), null);
  assert.equal(swarmRecoveryBanner([]), null);
});

test("the board renders the banner through the lib projection and stays read-only", () => {
  const component = read("../../src/components/SwarmRunBoard.tsx");
  assert.ok(
    component.includes("swarmRecoveryBanner("),
    "the banner is the lib projection, not inline logic",
  );
  assert.ok(component.includes("data-swarm-recovery-banner"), "the banner is addressable");
  assert.ok(
    component.includes("resume or abandon them in Team Ops"),
    "the banner hands lifecycle to Team Ops",
  );
});

// ---------------------------------------------------------------------------
// Rendered behavior: which swarm reads a board mount is allowed to start.
//
// The defect these guard: a brand-new conversation showed seeded swarm cards
// because list mode read the owner-wide list by default. The chat surface is
// pinned-only; the full list is opt-in for Team Ops.
//
// There is no jsdom in this suite, so effects are driven by a small hooks
// harness: it evaluates the REAL component with working useState/useEffect/
// useRef/useCallback, and the resulting element tree is rendered with the real
// react-dom/server. Data still travels the real teamops client into the
// controllable HTTP stub, so "listSwarms was never called" is asserted as
// "no GET /swarms reached the transport" rather than by reading the source.
// ---------------------------------------------------------------------------

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) =>
  require("node:url").pathToFileURL(require.resolve(specifier)).href;

const reactStubUrl = makeStubUrl(`
import { createElement } from "${resolveUrl("react")}";

let slots = [];
let cursor = 0;
let queued = [];
let dirty = false;

const changed = (previous, next) => {
  if (previous === undefined || next === undefined) return true;
  return previous.length !== next.length || previous.some((value, index) => !Object.is(value, next[index]));
};

export function useState(initial) {
  const index = cursor++;
  if (!(index in slots)) slots[index] = { value: typeof initial === "function" ? initial() : initial };
  const slot = slots[index];
  const set = (next) => {
    const value = typeof next === "function" ? next(slot.value) : next;
    if (Object.is(value, slot.value)) return;
    slot.value = value;
    dirty = true;
  };
  return [slot.value, set];
}

export function useRef(initial) {
  const index = cursor++;
  if (!(index in slots)) slots[index] = { current: initial };
  return slots[index];
}

export function useCallback(fn, deps) {
  const index = cursor++;
  const previous = slots[index];
  if (!previous || changed(previous.deps, deps)) slots[index] = { fn, deps };
  return slots[index].fn;
}

export function useEffect(effect, deps) {
  const index = cursor++;
  queued.push({ index, effect, deps });
}

const settle = () => new Promise((resolve) => setImmediate(resolve));

export async function act(render, props = {}) {
  slots = [];
  cursor = 0;
  queued = [];
  dirty = false;
  let tree;
  const pass = async () => {
    cursor = 0;
    queued = [];
    tree = render(props);
    const effects = queued;
    queued = [];
    for (const { index, effect, deps } of effects) {
      const previous = slots[index];
      if (previous && !changed(previous.deps, deps)) continue;
      if (previous && typeof previous.cleanup === "function") previous.cleanup();
      const cleanup = effect();
      slots[index] = { deps, cleanup };
    }
    await settle();
    await settle();
  };
  await pass();
  for (let round = 0; round < 12 && dirty; round++) {
    dirty = false;
    await pass();
  }
  return tree;
}

export default { createElement };
`);

const jsxRuntimeStubUrl = makeStubUrl(`export * from "${resolveUrl("react/jsx-runtime")}";`);

const swarmEventsStubUrl = makeStubUrl(`
export const subscriptions = [];
export function subscribeSwarmEvents(swarmId, handlers) {
  subscriptions.push({ swarmId, handlers });
  return { close() {} };
}
`);

const structureViewStubUrl = makeStubUrl(`
export function swarmStructureView() { return { tasks: [], taskReadNote: null }; }
export function swarmTelemetryView() { return null; }
export function swarmModeBadge() { return null; }
`);

const swarmOpsStripStubUrl = makeStubUrl(`
export function SwarmOpsStrip() { return null; }
`);

// This harness has no DOM, so the visibility-aware sweep cannot arm real
// timers here. Its pause/catch-up contract is driven for real in
// visibility.test.mjs and visible-poll.test.mjs; this stub keeps the binding
// inert for the render assertions below.
const visibilityStubUrl = makeStubUrl(`
export function followVisibility() { return () => {}; }
`);

const httpPickStubUrl = makeStubUrl(`
export function pick(obj, keys, fallback) {
  if (obj && typeof obj === "object") {
    for (const key of keys) { if (obj[key] !== undefined && obj[key] !== null) return obj[key]; }
  }
  return fallback;
}
`);

/** Transpile the real component, rewiring only its imports. */
const componentUrl = (stubs) => {
  const { source, unmatched } = rewriteModuleImports(
    read("../../src/components/SwarmRunBoard.tsx"),
    stubs,
  );
  if (unmatched.length > 0) {
    throw new Error(`SwarmRunBoard no longer imports ${unmatched[0]}`);
  }
  const code = ts.transpileModule(source, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: ts.JsxEmit.ReactJSX,
    },
  }).outputText;
  // The automatic JSX runtime import is emitted by the transpiler, not written
  // in the source, so it is rewired on the output rather than through `stubs`.
  const linked = code.replace(/from\s*["']react\/jsx-runtime["']/g, `from "${jsxRuntimeStubUrl}"`);
  return `data:text/javascript;base64,${Buffer.from(linked).toString("base64")}`;
};

const boardUrl = componentUrl({
  react: reactStubUrl,
  "lucide-react": lucideUrl,
  "@/lib/teamops": teamopsUrl,
  "@/lib/swarm-events": swarmEventsStubUrl,
  "@/lib/swarm-run-board": moduleUrl("swarm-run-board", { stubs: { "@/lib/teamops": teamopsUrl } }),
  "@/lib/http": httpPickStubUrl,
  "@/lib/visibility": visibilityStubUrl,
  "@/components/swarm-ops/SwarmOpsStrip": swarmOpsStripStubUrl,
  "@/lib/swarm-structure-view": structureViewStubUrl,
});

const { SwarmRunBoard } = await import(boardUrl);
const { act } = await import(reactStubUrl);
const { subscriptions } = await import(swarmEventsStubUrl);
const { setHttpHandler } = await import(stubUrl);
const { renderToStaticMarkup } = await import(resolveUrl("react-dom/server"));

let requests = [];
const installSwarmGateway = () => {
  requests = [];
  subscriptions.length = 0;
  setHttpHandler((path, method) => {
    requests.push(`${method} ${path}`);
    if (path === "/swarms") {
      return {
        swarms: [
          {
            id: "swm-list",
            objective: "Survey the plan",
            status: "paused",
            mode: "read_fanout",
            max_concurrency: 2,
            progress: { total: 2, completed: 1 },
          },
        ],
      };
    }
    if (path === "/swarms/swm-pinned") {
      return {
        id: "swm-pinned",
        objective: "Pinned objective",
        status: "running",
        mode: "read_fanout",
        max_concurrency: 4,
        progress: { total: 3, completed: 1 },
      };
    }
    if (path === "/swarms/swm-pinned/metrics") return {};
    throw new Error(`unexpected request ${method} ${path}`);
  });
};

const renderBoard = async (props) => {
  const tree = await act(SwarmRunBoard, props);
  return tree === null ? "" : renderToStaticMarkup(tree);
};

test("a chat with no pinned swarm and no showList renders nothing and reads no swarm", async () => {
  installSwarmGateway();
  const markup = await renderBoard({ onOpenTeamOps() {} });
  assert.equal(markup, "", "an idle chat shows no swarm board");
  assert.deepEqual(requests, [], "no list read, no detail read");
  assert.equal(subscriptions.length, 0, "no event stream is opened");
});

test("showList opts the owner-wide list in: it reads and renders rows", async () => {
  installSwarmGateway();
  const markup = await renderBoard({ showList: true, onOpenTeamOps() {} });
  assert.deepEqual(requests, ["GET /swarms"]);
  assert.match(markup, /data-swarm-run-board/);
  assert.match(markup, /Survey the plan/);
  assert.match(markup, /swm-list/);
  assert.equal(subscriptions.length, 0, "list mode still keeps the sweep, not a per-swarm stream");
});

test("a pinned board reads that swarm's detail and renders exactly one row", async () => {
  installSwarmGateway();
  const markup = await renderBoard({ swarmId: "swm-pinned", onOpenTeamOps() {} });
  assert.deepEqual(requests, ["GET /swarms/swm-pinned"]);
  assert.match(markup, /Pinned objective/);
  assert.match(markup, /swm-pinned/);
  assert.equal((markup.match(/aria-expanded=/g) ?? []).length, 1, "exactly one row is rendered");
  assert.equal(subscriptions.length, 1);
  assert.equal(subscriptions[0].swarmId, "swm-pinned");
});
