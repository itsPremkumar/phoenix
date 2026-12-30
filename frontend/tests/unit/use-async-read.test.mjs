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
//
// Slice 3 adds the retain-previous-data variant (`keepPrevious`): a re-run
// begins from the last ok value as `{ state: "ok", value, stale: true }`
// instead of plain loading, and a failed re-run lands in an error that
// still carries that value as `previous`. The two proof sites are the
// shapes that motivated it — WorkforceSection's local `useAsync`, which
// never cleared `data` (not on reload, not on error), and OverviewSection,
// which kept its snapshot under the error banner and the card badges.
// Sites that retained during a flight but *cleared on error*
// (ContextWindowsPanel, RunUsagePanel, ProjectOverviewPanel) are a
// different lifecycle — their next reload starts empty — and are pinned
// nowhere here: retaining through the error would resurrect their data.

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

const hook = await import(
  moduleUrl("use-async-read", {
    stubs: { react: reactStub, "./http": httpStub },
  })
);
const independentRead = await import(
  moduleUrl("independent-read", {
    stubs: { "./http": httpStub },
  })
);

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

async function settleCancelledRead(settle, previousRead) {
  const gate = deferred();
  let cancelled = false;
  const applied = [];
  const options = previousRead === undefined ? undefined : { previousRead };
  const running = hook.settleRead(
    () => gate.promise,
    () => cancelled,
    (value) => applied.push(value),
    undefined,
    options,
  );
  cancelled = true;
  settle(gate);
  await running;
  return applied;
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

test("an independent read shares loading/error transitions and keeps previous data on failure", async () => {
  const values = [];
  const loadings = [];
  const errors = [];
  await independentRead.runIndependentRead(
    () => Promise.resolve(["fresh"]),
    (value) => values.push(value),
    (loading) => loadings.push(loading),
    (reason) => errors.push(reason),
  );
  assert.deepEqual(values, [["fresh"]]);
  assert.deepEqual(loadings, [true, false]);
  assert.deepEqual(errors, [null]);

  values.length = 0;
  loadings.length = 0;
  errors.length = 0;
  await independentRead.runIndependentRead(
    () => Promise.reject(new Error("route unavailable")),
    (value) => values.push(value),
    (loading) => loadings.push(loading),
    (reason) => errors.push(reason),
    (error) => (error instanceof Error ? `read failed: ${error.message}` : "read failed"),
  );
  assert.deepEqual(values, []);
  assert.deepEqual(loadings, [true, false]);
  assert.deepEqual(errors, [null, "read failed: route unavailable"]);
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
  const applied = await settleCancelledRead((gate) => gate.resolve("too late"));
  assert.deepEqual(applied, [], "the superseded read must not overwrite the current one");
});

test("a rejection that lands after cancellation is swallowed, not applied", async () => {
  const applied = await settleCancelledRead((gate) => gate.reject(new Error("too late")));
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
// beginRead: the read a re-run begins from. Without `keepPrevious` it is
// the slice-1 reset to plain loading. With it, a carried value survives
// as stale-ok — from a fresh ok, from an already-stale ok (a second reload
// while the first is still in flight), and from an error that carried
// `previous` (a reload after a failed reload begins from the same value
// again, exactly as a never-cleared data state did). No carried value —
// first load, or an error with nothing behind it — is plain loading. A
// carried `null` still counts: Workforce's war-room loader resolves null
// when no project is chosen, and that null is a value, not an absence.
// ---------------------------------------------------------------------------

test("beginRead without keepPrevious drops the value to plain loading, as slice 1 did", () => {
  assert.deepEqual(hook.beginRead({ state: "ok", value: 42 }, false), { state: "loading" });
  assert.deepEqual(hook.beginRead({ state: "error", reason: "x", previous: 42 }, false), {
    state: "loading",
  });
  assert.deepEqual(hook.beginRead({ state: "loading" }, false), { state: "loading" });
});

test("beginRead with keepPrevious retains the last ok value as stale-ok", () => {
  assert.deepEqual(hook.beginRead({ state: "ok", value: 42 }, true), {
    state: "ok",
    value: 42,
    stale: true,
  });
});

test("beginRead with keepPrevious keeps an already-stale read stale-ok with the same value", () => {
  assert.deepEqual(hook.beginRead({ state: "ok", value: 42, stale: true }, true), {
    state: "ok",
    value: 42,
    stale: true,
  });
});

test("beginRead with keepPrevious begins from an error's carried previous value", () => {
  assert.deepEqual(hook.beginRead({ state: "error", reason: "boom", previous: 42 }, true), {
    state: "ok",
    value: 42,
    stale: true,
  });
});

test("beginRead with keepPrevious retains a carried null value, not just truthy ones", () => {
  assert.deepEqual(hook.beginRead({ state: "ok", value: null }, true), {
    state: "ok",
    value: null,
    stale: true,
  });
});

test("beginRead with keepPrevious and nothing carried yet is plain loading (first load)", () => {
  assert.deepEqual(hook.beginRead({ state: "loading" }, true), { state: "loading" });
  assert.deepEqual(
    hook.beginRead({ state: "error", reason: "first load failed" }, true),
    { state: "loading" },
    "an error with no previous value has nothing to retain on the next run",
  );
});

// ---------------------------------------------------------------------------
// settleRead retaining: a rejection lands with `previous` when the caller
// supplies the read the run began from and that read carries a value; a
// fulfilment always lands fresh (no stale marker, no previous key); and
// cancellation still swallows a retaining error at settle time.
// ---------------------------------------------------------------------------

test("a rejected retaining load lands { state: 'error', reason, previous }", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.reject(new Error("reload failed")),
    () => false,
    (value) => applied.push(value),
    undefined,
    { previousRead: { state: "ok", value: 42, stale: true } },
  );
  assert.deepEqual(applied, [{ state: "error", reason: "reload failed", previous: 42 }]);
});

test("a rejected retaining load carries the previous value through an already-errored read", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.reject(new Error("second failure")),
    () => false,
    (value) => applied.push(value),
    undefined,
    { previousRead: { state: "error", reason: "first failure", previous: 42 } },
  );
  assert.deepEqual(applied, [{ state: "error", reason: "second failure", previous: 42 }]);
});

test("a rejected load whose previous read carries nothing lands a plain error with no previous key", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.reject(new Error("first load failed")),
    () => false,
    (value) => applied.push(value),
    undefined,
    { previousRead: { state: "loading" } },
  );
  assert.deepEqual(applied, [{ state: "error", reason: "first load failed" }]);
  assert.equal(
    "previous" in applied[0],
    false,
    "no carried value, no previous key — the plain slice-1 error shape",
  );
});

test("a fulfilled retaining load lands fresh: no stale marker, no previous key", async () => {
  const applied = [];
  await hook.settleRead(
    () => Promise.resolve(7),
    () => false,
    (value) => applied.push(value),
    undefined,
    { previousRead: { state: "ok", value: 42, stale: true } },
  );
  assert.deepEqual(applied, [{ state: "ok", value: 7 }]);
  assert.equal("stale" in applied[0], false);
});

test("a retaining rejection that lands after cancellation is still swallowed", async () => {
  const applied = await settleCancelledRead((gate) => gate.reject(new Error("too late")), {
    state: "ok",
    value: 42,
  });
  assert.deepEqual(applied, [], "retain does not resurrect a superseded run's failure either");
});

test("the retaining lifecycle: reload keeps the value stale, failure keeps it as previous, the next reload begins from it, success lands fresh", async () => {
  // Compose the pure pieces exactly as the hook wires them.
  let read = hook.beginRead({ state: "ok", value: "old" }, true);
  assert.deepEqual(read, { state: "ok", value: "old", stale: true });

  const failed = [];
  await hook.settleRead(
    () => Promise.reject(new Error("reload failed")),
    () => false,
    (value) => failed.push(value),
    undefined,
    { previousRead: read },
  );
  read = failed[0];
  assert.deepEqual(read, { state: "error", reason: "reload failed", previous: "old" });

  read = hook.beginRead(read, true);
  assert.deepEqual(
    read,
    { state: "ok", value: "old", stale: true },
    "a reload after the failed reload shows the same retained value",
  );

  const landed = [];
  await hook.settleRead(
    () => Promise.resolve("new"),
    () => false,
    (value) => landed.push(value),
    undefined,
    { previousRead: read },
  );
  assert.deepEqual(landed, [{ state: "ok", value: "new" }]);
});

// ---------------------------------------------------------------------------
// The wiring the hook owns, pinned on source: the per-effect `let cancelled`
// boilerplate these sites carried (guarded `.then`/`.catch`, cleanup flip,
// loading reset on dependency change) lives in exactly one place now.
// ---------------------------------------------------------------------------

test("the hook owns the cancelled-flag cleanup and the loading reset", () => {
  assert.match(
    hookSource,
    /const runGeneration = \+\+generation\.current;/,
    "each run owns its generation, as the inline copies owned their ignored flag",
  );
  assert.match(
    hookSource,
    /const cancelled = \(\) => generation\.current !== runGeneration;/,
    "a run is ignored once a newer one supersedes it",
  );
  assert.match(
    hookSource,
    /generation\.current \+= 1;/,
    "the cleanup advances the generation — superseded runs can no longer apply",
  );
  assert.match(
    hookSource,
    /settleRead\(\s*load,\s*cancelled,\s*setRead/,
    "settlements land only through the guarded runner",
  );
  assert.match(
    hookSource,
    /prev\.state === "loading" \? prev : \{ state: "loading" \}/,
    "a dependency change resets to loading without a redundant mount render (inside beginRead, slice 3)",
  );
  assert.match(
    hookSource,
    /setRead\(\(prev\) => beginRead\(prev, keepPrevious\)\)/,
    "each run begins through beginRead so the retaining transition lives in exactly one pure place",
  );
});

test("the hook offers keepPrevious as an opt-in and threads the begun-from read into settleRead", () => {
  assert.match(
    hookSource,
    /keepPrevious\?: boolean;/,
    "retain is an option on the existing hook, not a sibling hook",
  );
  assert.match(
    hookSource,
    /\{ state: "ok"; value: T; stale\?: true \}/,
    "a stale ok is distinguishable from a fresh one",
  );
  assert.match(
    hookSource,
    /\{ state: "error"; reason: string; previous\?: T \}/,
    "an error can carry the retained value",
  );
  assert.match(
    hookSource,
    /keepPrevious \? \{ previousRead: read \} : undefined/,
    "only retaining runs supply a previous read for the error arm to carry",
  );
});

test("the hook honours `enabled` as a gate that never calls the loader", () => {
  assert.match(
    hookSource,
    /if \(!enabled\) return;/,
    "disabled reads (guarded effects) must not fire their load",
  );
});

test("polling stays out of this slice: no interval, no pollMs option", () => {
  // See the header: the sampled pollers disagree (visibility, quiet flags,
  // data-gating, backoff). Adding `pollMs` here would pick one silently.
  assert.doesNotMatch(
    hookSource,
    /setInterval/,
    "the hook must not own a polling interval in this slice",
  );
  assert.doesNotMatch(
    hookSource,
    /pollMs/,
    "pollMs is not an option until the poll semantics are unified",
  );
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
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "BotCreateDialog must import the shared hook",
  );
  assert.match(
    source,
    /useAsyncRead<BotTemplate\[\]>\(\{\s*load: fetchBotTemplates/,
    "the template catalog read goes through the hook",
  );
  assert.doesNotMatch(
    source,
    /let cancelled/,
    "the hand-rolled cancellation boilerplate is deleted",
  );
  assert.doesNotMatch(
    source,
    /type TemplateRead/,
    "the per-panel copy of the read type is deleted",
  );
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
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "ProjectInspectorSection must import the shared hook",
  );
  assert.match(panel, /useAsyncRead<ProjectRoomsView>/, "the rooms read goes through the hook");
  assert.match(
    panel,
    /deps: \[props\.projectId\]/,
    "a project change re-reads, as the [props.projectId] effect did",
  );
  assert.doesNotMatch(panel, /let alive/, "the hand-rolled alive flag is deleted");
  // Legacy names preserved as derivations, so render code below is untouched:
  assert.match(
    panel,
    /read\.state === "error" \? "failed" : read\.state/,
    "the panel's 'failed' state name is derived, not renamed",
  );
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
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "SettingsSection must import the shared hook",
  );
  assert.match(
    slice,
    /useAsyncRead<CapabilitiesReport>\(\{/,
    "the capabilities read goes through the hook",
  );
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
  assert.match(
    slice,
    /const voiceReport = voiceReportRead\.state === "ok" \? voiceReportRead\.value : null;/,
  );
  assert.match(
    slice,
    /const voiceReportError = voiceReportRead\.state === "error" \? voiceReportRead\.reason : null;/,
  );
  assert.match(
    source,
    /voiceReportError \? \(/,
    "the error branch still renders off the derived name",
  );
  assert.match(
    source,
    /!voiceReport \? \(/,
    "the loading skeleton still keys off the derived name",
  );
});

test("MessagesSection delegates its bot avatar read, keeping the transform and the {} fallback inside the load", () => {
  const source = read("components/messages/use-room-list.ts");
  const slice = source.slice(
    source.indexOf("Profile pictures, read from"),
    source.indexOf("const avatarByName"),
  );
  assert.ok(slice.length > 0, "the avatar slice must be found");
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "MessagesSection must import the shared hook",
  );
  assert.match(
    slice,
    /useAsyncRead<Record<string, string>>\(\{/,
    "the avatar read goes through the hook",
  );
  // Transform-in-load, as the hand-rolled effect had it:
  assert.match(slice, /const bots = await fetchBots\(\);/);
  assert.match(slice, /if \(a\) map\[b\.name\] = a;/);
  // The failure fallback stays inside the load (a fresh `{}` once per settle,
  // the same identity the old `setBotAvatars({})` minted) — NOT derived at
  // render, where a fresh object per render would bust `avatarByName`'s memo.
  assert.match(
    slice,
    /return \{\};/,
    "a failed read still resolves to the empty map inside the load",
  );
  assert.doesNotMatch(
    slice,
    /let cancelled/,
    "the hand-rolled cancellation boilerplate is deleted",
  );
  assert.doesNotMatch(
    slice,
    /\[botAvatars, setBotAvatars\] = useState/,
    "the separate avatar state is deleted",
  );
  // Legacy name preserved as a derivation, so the memo below is untouched:
  assert.match(
    slice,
    /const botAvatars = botAvatarsRead\.state === "ok" \? botAvatarsRead\.value : null;/,
  );
});

test("MessagesSection delegates its room mention preview, preserving the clear-first semantics by derivation", () => {
  const source = read("components/messages/use-room-list.ts");
  const slice = source.slice(
    source.indexOf("Server-side mention preview for group rooms"),
    source.indexOf("const authoritativeStatus"),
  );
  assert.ok(slice.length > 0, "the preview slice must be found");
  assert.match(
    slice,
    /useAsyncRead<MentionPreviewResponse>/,
    "the preview read goes through the hook",
  );
  assert.match(
    slice,
    /previewMentions\(previewRoomName \?\? "", draft, OPERATOR\)/,
    "the room preview still calls the same server route copy",
  );
  assert.match(
    slice,
    /deps: \[sel, draft\]/,
    "a selection or draft change re-reads (and resets), as the [sel, draft] effect did",
  );
  assert.match(
    slice,
    /enabled: previewEnabled/,
    "the group/tokens guard is the hook's enabled gate",
  );
  assert.doesNotMatch(
    slice,
    /let cancelled/,
    "the hand-rolled cancellation boilerplate is deleted",
  );
  assert.doesNotMatch(
    slice,
    /setServerTagStatus|setServerPreviewError/,
    "the separate status/error states are deleted",
  );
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

// ---------------------------------------------------------------------------
// Slice 3 proof sites — the two retaining shapes from the inventory that
// fit the `keepPrevious` lifecycle exactly (value never cleared, neither
// on reload nor on error). WorkforceSection's local `useAsync` is now a
// derivation shim over the shared hook, so all sixteen read sites keep
// their `{ data, loading, error, reload }` names and their loaders
// verbatim. OverviewSection's snapshot read delegates directly, keeping
// `snapshot` / `loading` / `loadError` as derivations.
// ---------------------------------------------------------------------------

test("WorkforceSection's local useAsync is now a keepPrevious derivation shim over the shared hook", () => {
  const source = read("components/sections/WorkforceSection.tsx");
  const shim = source.slice(
    source.indexOf("function useAsync"),
    source.indexOf("function InboxTab"),
  );
  assert.ok(shim.length > 0, "the useAsync shim slice must be found");
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "WorkforceSection must import the shared hook",
  );
  assert.match(
    shim,
    /useAsyncRead<T>\(\{ load: fn, deps, keepPrevious: true \}\)/,
    "every Workforce read retains its previous value",
  );
  // The hand-rolled triple (three useStates, the `live` flag, the nonce
  // effect) is deleted; only derivations remain, each matching the old
  // field's lifecycle: data survives reload AND error, loading is true
  // while a stale value is shown, error is the settled failure only.
  assert.doesNotMatch(shim, /let live/, "the hand-rolled live flag is deleted");
  assert.doesNotMatch(
    shim,
    /setData|setLoading|setError/,
    "the separate data/loading/error states are deleted",
  );
  assert.match(
    shim,
    /data:\s*read\.state === "ok"\s*\?\s*read\.value\s*:\s*read\.state === "error"\s*\?\s*\(?\s*read\.previous\s*\?\?\s*null\s*\)?\s*:\s*null,/,
    "data is the fresh/stale value, and the error's carried previous value after a failed reload",
  );
  assert.match(
    shim,
    /loading: read\.state === "loading" \|\| \(read\.state === "ok" && read\.stale === true\),/,
    "loading covers both plain loading and a stale retained value",
  );
  assert.match(shim, /error: read\.state === "error" \? read\.reason : null,/);
  // Legacy triple preserved at the consumers: the gated tabs still key
  // off `.loading` first, reloads still go through `.reload()`, and the
  // ungated readers (war-room sub-panels, the benchmark baseline) still
  // read `.data` — now fed by the retained value.
  assert.match(source, /inbox\.loading \?/);
  assert.match(source, /inbox\.reload/);
  assert.match(source, /warRoom\.reload\(\)/);
  assert.match(
    source,
    /const baseline = metaLineage\.data\?\.active_scorecard\?\.composite_score;/,
  );
  assert.match(source, /selfConfig\.data\?\./);
});

test("OverviewSection delegates its snapshot read with keepPrevious, preserving snapshot/loading/loadError", () => {
  const source = read("components/sections/OverviewSection.tsx");
  const slice = source.slice(source.indexOf("export function OverviewSection"));
  assert.ok(slice.length > 0, "the OverviewSection slice must be found");
  assert.match(
    source,
    /from "@\/lib\/use-async-read"/,
    "OverviewSection must import the shared hook",
  );
  assert.match(slice, /useAsyncRead<OverviewSnapshot>/, "the snapshot read goes through the hook");
  assert.match(slice, /load: fetchOverview,/);
  assert.match(slice, /keepPrevious: true,/);
  assert.doesNotMatch(
    slice,
    /setSnapshot|setLoadError|setLoading/,
    "the separate snapshot/loading/error states are deleted",
  );
  assert.doesNotMatch(source, /errMsg/, "the read's reason conversion is the hook's default now");
  // Legacy names preserved as derivations, so the render below is
  // untouched: the snapshot survives a reload and a failed reload (the
  // card badges keep showing the last measured counts under the banner),
  // while `loading` still drives the "reading live state…" text/grid.
  assert.match(slice, /snapshotRead\.state === "ok"/);
  assert.match(slice, /snapshotRead\.state === "error"/);
  assert.match(slice, /snapshotRead\.previous \?\? null/);
  assert.match(
    slice,
    /const loadError = snapshotRead\.state === "error" \? snapshotRead\.reason : null;/,
  );
  assert.match(slice, /snapshotRead\.state === "loading" \|\|/);
  assert.match(slice, /onClick=\{reload\}/, "Refresh re-runs through the hook's reload");
  assert.match(
    slice,
    /onRetry=\{reload\}/,
    "the error banner's retry re-runs through the hook's reload",
  );
  assert.match(
    slice,
    /loading\s*\?\s*"reading live state…"/,
    "the reading text still keys off the derived loading",
  );
});
