// use-async-read.test.mjs — the shared async-load hook, proof slice.
//
// Every section used to hand-roll the same effect: fire a load, guard the
// settlement with a `let cancelled` boolean the cleanup flips, and land in a
// loading / ok / error shape declared per panel
// (`{ state: "loading" } | { state: "ok"; value } | { state: "error"; reason }`):
// BotCreateDialog's TemplateRead, BotGallery's Read<T>, the preset control's
// ReadState<T>, ProjectInspectorSection's panels. `useAsyncRead` in
// `lib/use-async-read.ts` is now the one owner of that wiring; panels keep
// only their loader, their dependency values, and any legacy names they
// derive from the read.
//
// The hook needs a React renderer, which this suite does not have, so — as in
// `use-floating-menu.test.mjs` — the decision it makes (apply a settlement
// iff this run was not cancelled) is factored into the pure `settleRead`
// helper and driven here directly, and the wiring (which cleanup flips the
// flag, which components delegate) is pinned on source.
//
// Polling is deliberately NOT part of this hook: the sampled interval sites
// disagree on semantics a plain `pollMs` cannot carry — visibility checks
// (BotOpsSection, BotDetailView), quiet-vs-loading first/subsequent reads
// (ReliabilitySection, PeerNetworkSection), data-gated intervals
// (DelegatedWorkPanel) and retry backoff (GroupCoordinationPanel). The last
// test pins that exclusion so it is a decision, not an omission.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { moduleUrl, stubUrl } from "../support/test-modules.mjs";

// ---------------------------------------------------------------------------
// Loading the hook module: React is stubbed with inert hooks (the helper
// under test never calls them) and `./http` with a faithful `errMsg`, so the
// module graph stays the app's own and the default reason conversion is the
// real dependency's contract, not a re-implementation.
// ---------------------------------------------------------------------------

const reactStub = stubUrl(`
export function useState(init) { return [typeof init === "function" ? init() : init, () => {}]; }
export function useEffect() {}
export function useRef(init) { return { current: init }; }
export function useCallback(fn) { return fn; }
`);

const httpStub = stubUrl(`
export function errMsg(err) { return err instanceof Error ? err.message : "Something went wrong."; }
`);

const hook = await import(moduleUrl("use-async-read", {
  stubs: { react: reactStub, "./http": httpStub },
}));

const read = (rel) => readFileSync(new URL(`../../src/${rel}`, import.meta.url), "utf8");
const hookSource = read("lib/use-async-read.ts");

/** A promise the test settles by hand, so cancellation can land mid-flight. */
function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

// ---------------------------------------------------------------------------
// settleRead: a fulfilled load applies the ok read exactly once, a rejected
// load applies the error read with the reason `errMsg` derives — the same
// two landings every `let cancelled` effect hand-wrote.
// ---------------------------------------------------------------------------

test("a fulfilled load applies { state: 'ok', value }", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.resolve(42),
    () => false,
    (value) => applied.push(value),
  );
  assert.deepEqual(applied, [{ state: "ok", value: 42 }]);
});

test("a rejected load applies { state: 'error', reason } via errMsg by default", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.reject(new Error("catalog unavailable")),
    () => false,
    (value) => applied.push(value),
  );
  assert.deepEqual(applied, [{ state: "error", reason: "catalog unavailable" }]);
});

test("a non-Error rejection takes errMsg's fallback wording, not String(err)", async () => {
  // BotCreateDialog and ProjectRoomsPanel both convert with `errMsg`, whose
  // non-Error answer is the fixed sentence. A caller whose site instead used
  // the `instanceof Error ? message : String(err)` ternary passes its own
  // `toReason`; the default must not quietly become that ternary.
  const applied = [];
  await hook.settleRead(
    () => Promise.reject("plain string failure"),
    () => false,
    (value) => applied.push(value),
  );
  assert.deepEqual(applied, [{ state: "error", reason: "Something went wrong." }]);
});

test("a custom toReason replaces the default conversion", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.reject(new Error("boom")),
    () => false,
    (value) => applied.push(value),
    (err) => `wrapped: ${err.message}`,
  );
  assert.deepEqual(applied, [{ state: "error", reason: "wrapped: boom" }]);
});

test("a load that throws synchronously lands as an error read, not a throw", async () => {
  const applied = [];
  await hook.settleRead(
    () => {
      throw new Error("sync blowup");
    },
    () => false,
    (value) => applied.push(value),
  );
  assert.deepEqual(applied, [{ state: "error", reason: "sync blowup" }]);
});

// ---------------------------------------------------------------------------
// Cancellation: the cleanup's `cancelled = true` semantics. A run superseded
// (unmount or dependency change) before its load settles applies nothing —
// neither the value nor the error — and the runner still resolves.
// ---------------------------------------------------------------------------

test("a fulfilment that lands after cancellation is never applied", async () => {
  const gate = deferred();
  let cancelled = false;
  const applied = [];
  const running = hook.settleRead(
    () => gate.promise,
    () => cancelled,
    (value) => applied.push(value),
  );
  cancelled = true; // the effect cleanup, while the read is in flight
  gate.resolve("too late");
  await running;
  assert.deepEqual(applied, [], "the superseded read must not overwrite the current one");
});

test("a rejection that lands after cancellation is swallowed, not applied", async () => {
  const gate = deferred();
  let cancelled = false;
  const applied = [];
  const running = hook.settleRead(
    () => gate.promise,
    () => cancelled,
    (value) => applied.push(value),
  );
  cancelled = true;
  gate.reject(new Error("too late"));
  await running;
  assert.deepEqual(applied, [], "a superseded failure must not surface either");
});

test("cancellation is consulted at settle time, not captured up front", async () => {
  const gate = deferred();
  let cancelled = false;
  const applied = [];
  const running = hook.settleRead(
    () => gate.promise,
    () => cancelled,
    (value) => applied.push(value),
  );
  gate.resolve("in time");
  await running;
  assert.deepEqual(applied, [{ state: "ok", value: "in time" }]);
  cancelled = true; // a later cleanup cannot un-apply a landed read
  assert.deepEqual(applied, [{ state: "ok", value: "in time" }]);
});

// ---------------------------------------------------------------------------
// The wiring the hook owns, pinned on source: the per-effect `let cancelled`
// boilerplate these sites carried (guarded `.then`/`.catch`, cleanup flip,
// loading reset on dependency change) lives in exactly one place now.
// ---------------------------------------------------------------------------

test("the hook owns the cancelled-flag cleanup and the loading reset", () => {
  assert.match(hookSource, /let cancelled = false;/, "each run owns its ignored flag, as the inline copies did");
  assert.match(hookSource, /cancelled = true;/, "the cleanup flips the flag — superseded runs can no longer apply");
  assert.match(hookSource, /settleRead\(load, \(\) => cancelled, setRead/, "settlements land only through the guarded runner");
  assert.match(
    hookSource,
    /prev\.state === "loading" \? prev : \{ state: "loading" \}/,
    "a dependency change resets to loading without a redundant mount render",
  );
});

test("the hook honours `enabled` as a gate that never calls the loader", () => {
  assert.match(hookSource, /if \(!enabled\) return;/, "disabled reads (guarded effects) must not fire their load");
});

test("polling stays out of this slice: no interval, no pollMs option", () => {
  // See the header: the sampled pollers disagree (visibility, quiet flags,
  // data-gating, backoff). Adding `pollMs` here would pick one silently.
  assert.doesNotMatch(hookSource, /setInterval/, "the hook must not own a polling interval in this slice");
  assert.doesNotMatch(hookSource, /pollMs/, "pollMs is not an option until the poll semantics are unified");
});

// ---------------------------------------------------------------------------
// Delegation: the two proof-migration sites. BotCreateDialog (mount-once)
// keeps its `templates.state` / `.value` / `.reason` reads verbatim;
// ProjectRoomsPanel (load-on-projectId-change) keeps its legacy
// state/view/error names as derivations of the read. Slice 2 adds the three
// remaining exact fits from the slice-1 inventory (SettingsSection's voice
// report, MessagesSection's bot avatars and room mention preview), each
// keeping its existing names as derivations too.
// ---------------------------------------------------------------------------

test("BotCreateDialog delegates its template read and keeps no cancelled flag", () => {
  const source = read("components/bots/BotCreateDialog.tsx");
  assert.match(source, /from "@\/lib\/use-async-read"/, "BotCreateDialog must import the shared hook");
  assert.match(source, /useAsyncRead<BotTemplate\[\]>\(\{\s*load: fetchBotTemplates/, "the template catalog read goes through the hook");
  assert.doesNotMatch(source, /let cancelled/, "the hand-rolled cancellation boilerplate is deleted");
  assert.doesNotMatch(source, /type TemplateRead/, "the per-panel copy of the read type is deleted");
  // The render and picker keep reading the same fields off the same name:
  assert.match(source, /templates\.state === "error"/);
  assert.match(source, /templates\.reason/);
  assert.match(source, /templates\.state === "ok"/);
  assert.match(source, /templates\.value\./);
  assert.match(source, /templates\.state === "loading"/);
});

test("ProjectRoomsPanel delegates its per-project read and keeps its legacy names", () => {
  const source = read("components/sections/ProjectInspectorSection.tsx");
  const panel = source.slice(
    source.indexOf("function ProjectRoomsPanel"),
    source.indexOf("function CompanyPanel"),
  );
  assert.ok(panel.length > 0, "the panel slice must be found");
  assert.match(source, /from "@\/lib\/use-async-read"/, "ProjectInspectorSection must import the shared hook");
  assert.match(panel, /useAsyncRead<ProjectRoomsView>/, "the rooms read goes through the hook");
  assert.match(panel, /deps: \[props\.projectId\]/, "a project change re-reads, as the [props.projectId] effect did");
  assert.doesNotMatch(panel, /let alive/, "the hand-rolled alive flag is deleted");
  // Legacy names preserved as derivations, so render code below is untouched:
  assert.match(panel, /read\.state === "error" \? "failed" : read\.state/, "the panel's 'failed' state name is derived, not renamed");
  assert.match(panel, /const view = read\.state === "ok" \? read\.value : null;/);
  assert.match(panel, /const error = read\.state === "error" \? read\.reason : null;/);
});

test("SettingsSection delegates its voice report read, preserving the inline-ternary reason", () => {
  const source = read("components/sections/SettingsSection.tsx");
  const slice = source.slice(
    source.indexOf("// Voice & Speakers: observed multimodal capabilities"),
    source.indexOf("// System & connectivity state"),
  );
  assert.ok(slice.length > 0, "the voice slice must be found");
  assert.match(source, /from "@\/lib\/use-async-read"/, "SettingsSection must import the shared hook");
  assert.match(slice, /useAsyncRead<CapabilitiesReport>\(\{/, "the capabilities read goes through the hook");
  assert.match(slice, /load: getCapabilities,/);
  // The site converted errors with `instanceof Error ? message : String(err)`,
  // not `errMsg` — that exact wording is preserved via `toReason`.
  assert.match(
    slice,
    /toReason: \(err\) => \(err instanceof Error \? err\.message : String\(err\)\),/,
    "the original ternary wording is kept, not silently replaced by errMsg's",
  );
  assert.doesNotMatch(slice, /let alive/, "the hand-rolled alive flag is deleted");
  assert.doesNotMatch(slice, /setVoiceReport/, "the separate data/error states are deleted");
  // Legacy names preserved as derivations, so the render below is untouched:
  assert.match(slice, /const voiceReport = voiceReportRead\.state === "ok" \? voiceReportRead\.value : null;/);
  assert.match(slice, /const voiceReportError = voiceReportRead\.state === "error" \? voiceReportRead\.reason : null;/);
  assert.match(source, /voiceReportError \? \(/, "the error branch still renders off the derived name");
  assert.match(source, /!voiceReport \? \(/, "the loading skeleton still keys off the derived name");
});

test("MessagesSection delegates its bot avatar read, keeping the transform and the {} fallback inside the load", () => {
  const source = read("components/sections/MessagesSection.tsx");
  const slice = source.slice(
    source.indexOf("Profile pictures, read from"),
    source.indexOf("const avatarByName"),
  );
  assert.ok(slice.length > 0, "the avatar slice must be found");
  assert.match(source, /from "@\/lib\/use-async-read"/, "MessagesSection must import the shared hook");
  assert.match(slice, /useAsyncRead<Record<string, string>>\(\{/, "the avatar read goes through the hook");
  // Transform-in-load, as the hand-rolled effect had it:
  assert.match(slice, /const bots = await fetchBots\(\);/);
  assert.match(slice, /if \(a\) map\[b\.name\] = a;/);
  // The failure fallback stays inside the load (a fresh `{}` once per settle,
  // the same identity the old `setBotAvatars({})` minted) — NOT derived at
  // render, where a fresh object per render would bust `avatarByName`'s memo.
  assert.match(slice, /return \{\};/, "a failed read still resolves to the empty map inside the load");
  assert.doesNotMatch(slice, /let cancelled/, "the hand-rolled cancellation boilerplate is deleted");
  assert.doesNotMatch(slice, /\[botAvatars, setBotAvatars\] = useState/, "the separate avatar state is deleted");
  // Legacy name preserved as a derivation, so the memo below is untouched:
  assert.match(slice, /const botAvatars = botAvatarsRead\.state === "ok" \? botAvatarsRead\.value : null;/);
});

test("MessagesSection delegates its room mention preview, preserving the clear-first semantics by derivation", () => {
  const source = read("components/sections/MessagesSection.tsx");
  const slice = source.slice(
    source.indexOf("Server-side mention preview for group rooms"),
    source.indexOf("const authoritativeStatus"),
  );
  assert.ok(slice.length > 0, "the preview slice must be found");
  assert.match(slice, /useAsyncRead<MentionPreviewResponse>/, "the preview read goes through the hook");
  assert.match(slice, /previewMentions\(previewRoomName \?\? "", draft, OPERATOR\)/, "the room preview still calls the same server route copy");
  assert.match(slice, /deps: \[sel, draft\]/, "a selection or draft change re-reads (and resets), as the [sel, draft] effect did");
  assert.match(slice, /enabled: previewEnabled/, "the group/tokens guard is the hook's enabled gate");
  assert.doesNotMatch(slice, /let cancelled/, "the hand-rolled cancellation boilerplate is deleted");
  assert.doesNotMatch(slice, /setServerTagStatus|setServerPreviewError/, "the separate status/error states are deleted");
  // Clear-first by derivation: while disabled the hook retains its last
  // settled read, so both legacy names gate on `previewEnabled` — the old
  // tokenless clear — and from the hook's loading reset they read null/null
  // until the new load settles, exactly as the old clear-first effect did.
  assert.match(
    slice,
    /const serverTagStatus =\s*\n?\s*previewEnabled && serverPreview\.state === "ok" \? serverPreview\.value : null;/,
  );
  assert.match(
    slice,
    /const serverPreviewError =\s*\n?\s*previewEnabled && serverPreview\.state === "error" \? serverPreview\.reason : null;/,
  );
});
