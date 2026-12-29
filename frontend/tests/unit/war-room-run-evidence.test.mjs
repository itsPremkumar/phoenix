// war-room-run-evidence.test.mjs — the run evidence panel is latest-wins.
//
// The defect: clicking run A and then run B quickly issued two detail reads.
// A's slower answer landed after B's and painted A's transcript and detail
// under B's highlighted row. `RunsSection` already guards its glance reads
// with a generation token; the War Room had none.
//
// There is no jsdom in this suite, so this is the small hooks harness
// `swarm-run-board.test.mjs` uses: the REAL component is evaluated with
// working useState/useEffect/useRef/useCallback, and its effects travel the
// real war-room client into a controllable HTTP stub. The element tree is
// never mounted; the assertion reads the props of the RunDetail element the
// container produced, which is exactly the state that used to be overwritten.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { lucideReactUrl as lucideUrl } from "../support/lucide-entry.mjs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import test from "node:test";
import ts from "@typescript/typescript6";

const read = (relative) => readFileSync(new URL(relative, import.meta.url), "utf8");
const OUT_DIR = join(tmpdir(), `war-room-run-evidence-${process.pid}`);
mkdirSync(OUT_DIR, { recursive: true });

function compile(relative, { jsx = false, specifiers = {} } = {}) {
  let code = ts.transpileModule(read(relative), {
    compilerOptions: {
      target: ts.ScriptTarget.ES2022,
      module: ts.ModuleKind.ESNext,
      jsx: jsx ? ts.JsxEmit.ReactJSX : undefined,
    },
  }).outputText;
  for (const [from, to] of Object.entries(specifiers)) {
    code = code.replace(
      new RegExp(`(from\\s+)"${from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}"`, "g"),
      `$1"${to}"`
    );
  }
  return code;
}

function emit(name, code) {
  writeFileSync(join(OUT_DIR, `${name}.mjs`), code, "utf8");
  return pathToFileURL(join(OUT_DIR, `${name}.mjs`)).href;
}

const loadFile = (name) => import(pathToFileURL(join(OUT_DIR, `${name}.mjs`)).href);

const require = createRequire(import.meta.url);
const resolveUrl = (specifier) => pathToFileURL(require.resolve(specifier)).href;
const reactUrl = resolveUrl("react");
const jsxRuntimeUrl = resolveUrl("react/jsx-runtime");


/* ── the hooks harness ─────────────────────────────────────────────────────── */

const hooksRef = emit(
  "react-hooks",
  `
import { createElement } from ${JSON.stringify(reactUrl)};

let slots = [];
let cursor = 0;
let queued = [];
let dirty = false;

const same = (a, b) =>
  Array.isArray(a) && Array.isArray(b) && a.length === b.length && a.every((value, index) => Object.is(value, b[index]));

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
  if (!previous || !same(previous.deps, deps)) slots[index] = { fn, deps };
  return slots[index].fn;
}

export function useId() {
  const index = cursor++;
  if (!(index in slots)) slots[index] = { value: "id-" + index };
  return slots[index].value;
}

export function useEffect(effect, deps) {
  const index = cursor++;
  queued.push({ index, effect, deps });
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

async function pass(render, props) {
  cursor = 0;
  queued = [];
  const tree = render(props);
  const effects = queued;
  for (const { index, effect, deps } of effects) {
    const previous = slots[index];
    if (previous && same(previous.deps, deps)) continue;
    if (previous && typeof previous.cleanup === "function") previous.cleanup();
    const cleanup = effect();
    slots[index] = { deps, cleanup };
  }
  await tick();
  await tick();
  return tree;
}

async function settle(render, props) {
  let tree = await pass(render, props);
  for (let round = 0; round < 30 && dirty; round++) {
    dirty = false;
    tree = await pass(render, props);
  }
  return tree;
}

export async function mount(render, props) {
  slots = [];
  dirty = false;
  return settle(render, props);
}

export async function rerender(render, props) {
  dirty = false;
  return settle(render, props);
}

export default { createElement, useId };
`
);

/* ── the stubbed transport ─────────────────────────────────────────────────── */

const httpRef = emit(
  "http",
  `
let handler = (path) => { throw new Error("no stub response configured for " + path); };
export function setHttpHandler(fn) { handler = fn; }
export async function get(path) { return handler(path, "GET", undefined); }
export async function send(path, method, payload) { return handler(path, method, payload); }
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
export default { get, send, errMsg };
`
);
const { setHttpHandler } = await loadFile("http");

const initialLoadRef = emit(
  "use-initial-load",
  compile("../../src/components/hooks/use-initial-load.ts", {
    specifiers: { react: hooksRef },
  }),
);

/* ── the real modules above the stub ───────────────────────────────────────── */

const warRoomModelRef = emit("war-room-model", compile("../../src/lib/war-room-model.ts"));
const warRoomRef = emit(
  "war-room",
  compile("../../src/lib/war-room.ts", {
    specifiers: { "@/lib/http": httpRef, "./war-room-model": warRoomModelRef },
  })
);

const uiRef = emit(
  "ui",
  `
export function EmptyState() { return null; }
export function ErrorBox() { return null; }
export function StatCard() { return null; }
export function Btn() { return null; }
export function Badge() { return null; }
export function SkeletonList() { return null; }
export function Field() { return null; }
export function Notice() { return null; }
`
);
const patternsRef = emit(
  "patterns",
  `
export function PageHeader() { return null; }
export function PageTabs() { return null; }
export function SettingsCard() { return null; }
export function StateBoundary() { return null; }
`
);

// The close confirmation renders through the shared dialog; this harness only
// reads the element tree, so a null component keeps the contract without the
// dialog's focus/a11y hooks (none of which exist outside a browser).
const confirmDialogRef = emit(
  "confirm-dialog",
  `
export function ConfirmDialog() { return null; }
`
);

const _componentRef = emit(
  "WarRoomRunsSection",
  compile("../../src/components/sections/WarRoomRunsSection.tsx", {
    jsx: true,
    specifiers: {
      react: hooksRef,
      "react/jsx-runtime": jsxRuntimeUrl,
      "lucide-react": lucideUrl,
      "@/components/hooks/use-initial-load": initialLoadRef,
      "@/lib/war-room": warRoomRef,
      "@/components/ui": uiRef,
      "@/components/patterns": patternsRef,
      "@/components/primitives/overlays/ConfirmDialog": confirmDialogRef,
      "@/lib/http": httpRef,
    },
  })
);

/* ── tree helpers ──────────────────────────────────────────────────────────── */

/** Every element in a React element tree matching `predicate`. */
function collect(node, predicate, found = []) {
  if (Array.isArray(node)) {
    for (const child of node) collect(child, predicate, found);
    return found;
  }
  if (node === null || typeof node !== "object") return found;
  if (predicate(node)) found.push(node);
  collect(node.props?.children, predicate, found);
  return found;
}

/** The text an element subtree would render, for picking a run row by topic. */
function textOf(node) {
  if (node === null || node === undefined || node === false || node === true) return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(textOf).join("");
  if (typeof node === "object") return textOf(node.props?.children);
  return "";
}

/** A promise whose settlement the test controls. */
function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

/* ── the test ─────────────────────────────────────────────────────────────── */

test("a late answer for run A cannot replace run B's evidence", async () => {
  const hooks = await loadFile("react-hooks");
  const { WarRoomRunsSection } = await loadFile("WarRoomRunsSection");

  const detailA = deferred();
  const detailB = deferred();
  setHttpHandler((path) => {
    if (path === "/api/war-rooms") {
      return {
        data: [
          { id: "A", question: "Topic A", state: "open", created_at: "2026-01-01T00:00:00Z" },
          { id: "B", question: "Topic B", state: "open", created_at: "2026-01-02T00:00:00Z" },
        ],
      };
    }
    if (path.startsWith("/api/war-rooms/A?")) return detailA.promise;
    if (path.startsWith("/api/war-rooms/B?")) return detailB.promise;
    if (path.includes("/transcript")) return { messages: [], count: 0, gap_free: true };
    throw new Error(`unexpected request ${path}`);
  });

  const tree = await hooks.mount(WarRoomRunsSection, {});
  const runButtons = collect(tree, (el) => el.type === "button" && typeof el.props.onClick === "function");
  const buttonFor = (topic) => runButtons.find((el) => textOf(el).includes(topic));
  const a = buttonFor("Topic A");
  const b = buttonFor("Topic B");
  assert.ok(a && b, "both runs are listed");

  // Click A, then B, before either detail read has answered.
  a.props.onClick();
  b.props.onClick();

  // B answers first, then A's slower answer arrives.
  detailB.resolve({ data: { id: "B", question: "Topic B", state: "open" } });
  await hooks.rerender(WarRoomRunsSection, {});
  detailA.resolve({ data: { id: "A", question: "Topic A", state: "open" } });
  const after = await hooks.rerender(WarRoomRunsSection, {});

  const detail = collect(after, (el) => typeof el.type === "function" && el.type.name === "RunDetail")[0];
  assert.ok(detail, "the selected run's evidence is rendered");
  assert.equal(detail.props.run.run_id, "B", "the highlighted run and the evidence must be the same run");
});

test("quorum policy tokens are explained, and an unknown token claims nothing", async () => {
  const { policyHint } = await loadFile("WarRoomRunsSection");
  // The wording follows the repository's own quorum rule: supporting
  // contributions are counted against every contribution in the round.
  assert.match(policyHint("any"), /one contribution supports/);
  assert.match(policyHint("majority"), /more than half/);
  assert.match(policyHint("supermajority"), /two thirds/);
  assert.match(policyHint("all"), /every contribution/);
  // A token this build does not know gets no invented explanation.
  assert.equal(policyHint("unanimous_after_round_three"), null);
});

test("a failed transcript read is a failure, not an empty transcript", async () => {
  const hooks = await loadFile("react-hooks");
  const { WarRoomRunsSection } = await loadFile("WarRoomRunsSection");

  setHttpHandler((path) => {
    if (path === "/api/war-rooms") return { data: [{ id: "A", question: "Topic A", state: "open" }] };
    if (path.startsWith("/api/war-rooms/A?")) return { data: { id: "A", question: "Topic A", state: "open" } };
    if (path.includes("/transcript")) throw new Error("transcript store offline");
    throw new Error(`unexpected request ${path}`);
  });

  const mounted = await hooks.mount(WarRoomRunsSection, {});
  const button = collect(mounted, (el) => el.type === "button" && typeof el.props.onClick === "function")[0];
  assert.ok(button, "the run row is clickable");
  button.props.onClick();
  const tree = await hooks.rerender(WarRoomRunsSection, {});

  const detail = collect(tree, (el) => typeof el.type === "function" && el.type.name === "RunDetail")[0];
  assert.ok(detail, "the run itself still renders");
  assert.equal(detail.props.transcript, null);
  // The component must carry the reason to the panel: `null` transcript alone
  // would render "No transcript available", which claims nothing was recorded.
  assert.match(detail.props.transcriptError, /transcript store offline/);
});

test("a stored-room read invents no quorum threshold or verdict", async () => {
  const hooks = await loadFile("react-hooks");
  const { WarRoomRunsSection } = await loadFile("WarRoomRunsSection");
  const model = await import(warRoomModelRef);

  setHttpHandler((path) => {
    if (path === "/api/war-rooms") {
      return { data: [{ id: "A", question: "Topic A", state: "agreed", policy: "any" }] };
    }
    if (path.startsWith("/api/war-rooms/A?")) {
      return {
        data: { id: "A", question: "Topic A", state: "agreed", policy: "any" },
        contributions: [
          { id: "c1", author: "alice", stance: "supports", body: "yes", round: 1 },
          { id: "c2", author: "bob", stance: "opposes", body: "no", round: 1 },
        ],
        // The route sends a stance tally, never a quorum decision: no
        // required_votes, no eligible voters, no pass/fail verdict.
        tally: { supports: 1, opposes: 1, unsure: 0 },
      };
    }
    if (path.includes("/transcript")) return { messages: [], count: 0, gap_free: true };
    throw new Error(`unexpected request ${path}`);
  });

  const mounted = await hooks.mount(WarRoomRunsSection, {});
  const button = collect(mounted, (el) => el.type === "button" && typeof el.props.onClick === "function")[0];
  assert.ok(button, "the run row is clickable");
  button.props.onClick();
  const tree = await hooks.rerender(WarRoomRunsSection, {});

  const detail = collect(tree, (el) => typeof el.type === "function" && el.type.name === "RunDetail")[0];
  assert.ok(detail);
  const run = detail.props.run;
  assert.equal(run.final_quorum, null, "no quorum decision was sent, so none is reported");
  assert.ok(run.stages.every((stage) => stage.quorum === null), "stages carry no invented quorum either");
  // The header says no quorum was recorded, and still names the policy.
  const summary = model.summariseRun(run);
  assert.match(summary, /no quorum recorded/);
  assert.match(summary, /\(any\)/);
  assert.doesNotMatch(summary, /\d+\/\d+ agreed/);
});

test("a duration percentile over zero closed rooms is not a measured zero", async () => {
  const { durationTile } = await loadFile("WarRoomRunsSection");
  // The analytics route sends count beside p50/p95; with no closed room both
  // percentiles are 0.0 and printing "0ms" would claim a measurement.
  const empty = durationTile({ count: 0, p50: 0, p95: 0, max: 0 });
  assert.equal(empty.value, "not measured");
  assert.match(empty.sub, /no room has closed/);
  const measured = durationTile({ count: 2, p50: 0.5, p95: 1.2, max: 2 });
  assert.equal(measured.value, "1.2s");
  assert.match(measured.sub, /p50 500ms/);
  assert.match(measured.sub, /2 closed rooms/);
});
