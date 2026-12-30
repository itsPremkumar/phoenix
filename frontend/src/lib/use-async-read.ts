import { useCallback, useEffect, useRef, useState } from "react";
import { errMsg } from "./http";

/**
 * The one mount/params load every section used to hand-roll.
 *
 * The copies agreed on the shape and disagreed on almost everything else.
 * Every panel declared its own copy of the same tri-state —
 * `{ state: "loading" } | { state: "ok"; value } | { state: "error"; reason }`
 * (`TemplateRead` in BotCreateDialog, `Read<T>` in BotGallery, `ReadState<T>`
 * in the preset control, DetailState in the bot-detail primitives) — and its
 * own `let cancelled = false` effect: fire the loader, guard both settlement
 * arms with the flag, flip it in the cleanup so a superseded read (unmount,
 * or a dependency change that started a newer one) can never land. The flag
 * boilerplate was copied dozens of times; the type was copied per panel.
 * Both live here now; a panel keeps only its loader and the values that
 * loader depends on.
 *
 * The semantics every caller gets, and which the copies already agreed on:
 *
 * - **Cancellation is the ignored flag, at settle time.** The cleanup flips
 *   `cancelled`; `settleRead` consults it when the promise settles, never
 *   up front. A read superseded while in flight applies neither its value
 *   nor its error — including unhandled-rejection silence for the latter.
 * - **A dependency change resets to loading.** The previous read's value is
 *   dropped rather than shown under the new parameters: showing project A's
 *   rooms while project B's read is in flight would present them as B's.
 *   (Panels copy this today — `setState("loading")`, `setView(loadingState())`,
 *   clearing the preview before re-reading.)
 * - **`keepPrevious: true` retains the last ok value instead.** A re-run
 *   (dependency change or `reload()`) begins from
 *   `{ state: "ok", value: <previous>, stale: true }` rather than plain
 *   loading, and a failed re-run lands in
 *   `{ state: "error", reason, previous: <previous> }`: the value survives
 *   the error, and the next re-run begins from it as stale again. That is
 *   the exact lifecycle the retaining sites already had under a separate
 *   `loading` boolean — WorkforceSection's local `useAsync` never cleared
 *   its data (its war-room sub-panels read `.data` with no loading gate,
 *   and its benchmark handler reads the retained scorecard), and
 *   OverviewSection kept its snapshot under the error banner and the card
 *   badges. Consumers that gate on a derived loading see no change;
 *   consumers that read the value ungated see the previous one, marked
 *   stale. Retaining across a dependency change is the caller's call: the
 *   retained value was read under the previous parameters, so a consumer
 *   that must not show it under new parameters gates on stale/loading, as
 *   Workforce's tabs do. First load — and a reload after an error that had
 *   no previous value — has nothing to retain and is plain loading.
 *   Sites that retained during a flight but cleared their data when a read
 *   failed (ContextWindowsPanel, RunUsagePanel) are NOT this shape: their
 *   next reload starts empty, which retaining through the error would
 *   resurrect. `enabled: false` runs no begin transition either, so a
 *   retaining read keeps its last settled (or stale) value untouched.
 * - **The error reason is `errMsg`'s wording** unless the caller passes
 *   `toReason` — some sites converted with a bare
 *   `instanceof Error ? message : String(err)` ternary, and preserving that
 *   exact text is their choice to state, not a drift to inherit silently.
 * - **`enabled: false` never calls the loader** and the read stays at its
 *   initial loading state. Guarded effects ("only read analytics on the
 *   overview tab") express their guard this way instead of an early return.
 *   Disabling after a load has settled cancels any in-flight read and keeps
 *   the last settled read; it does not fabricate a new state.
 *
 * What this hook deliberately does not express:
 *
 * - **Polling.** The interval sites disagree on semantics a polling option
 *   would silently pick one of: visibility checks (BotOpsSection,
 *   BotDetailView), quiet subsequent reads that skip the loading state
 *   (ReliabilitySection, PeerNetworkSection, GroupCoordinationPanel),
 *   intervals gated on the loaded data itself (DelegatedWorkPanel polls
 *   only while a delegation is active), and retry backoff inside the read
 *   (GroupCoordinationPanel's room discovery). Unifying those is its own
 *   slice; intervals stay where they are.
 * - **Fan-outs with partial failure.** A `Promise.allSettled` load that
 *   encodes per-resource errors inside its *value* (SwarmRunBoard's expanded
 *   state, KanbanSection's per-scope counts) has no single ok/error landing
 *   to share; the loader's result type already carries the partial truth.
 * - **Writable reads.** Where the loaded value is also local form state the
 *   operator edits and saves (the preset control's selection), the read
 *   cannot be the state — the panel owns the edits, the hook would only own
 *   the reads feeding it.
 *
 * `deps` is the caller's contract, exactly like an effect dependency list:
 * list every value `load` reads. The loader closure itself is captured when
 * a run starts, so an inline `( ) => fetchThing(id)` is fine as long as `id`
 * is in `deps`. `reload` re-runs the current load (resetting to loading, or
 * to the retained value as stale under `keepPrevious`); it replaces the
 * `refreshKey` nonce state several sections carried solely to re-trigger
 * their effects.
 */
export type AsyncRead<T> =
  | { state: "loading" }
  | { state: "ok"; value: T; stale?: true }
  | { state: "error"; reason: string; previous?: T };

export interface UseAsyncReadOptions<T> {
  /** The read itself: one settled value, or a rejection for the error arm. */
  load: () => Promise<T>;
  /**
   * Every value `load` reads, compared element-wise like an effect
   * dependency list. Omit for a mount-only read.
   */
  deps?: readonly unknown[];
  /**
   * Whether the read may fire. While false the loader is never called and
   * the read remains at its initial loading state.
   */
  enabled?: boolean;
  /** Rejection -> reason text. Defaults to `errMsg`. */
  toReason?: (error: unknown) => string;
  /**
   * Retain the last ok value while a re-run is in flight, and carry it on
   * the error a failed re-run lands in, instead of resetting to plain
   * loading (see `beginRead`). Default false drops the previous value.
   */
  keepPrevious?: boolean;
}

export interface AsyncReadHandle<T> {
  read: AsyncRead<T>;
  /** Re-run the current load (to loading, or to the retained value as stale). */
  reload: () => void;
}

/** The value a read carries forward, if any: an ok value, or an error's previous. */
function carriedValue<T>(read: AsyncRead<T>): { has: true; value: T } | { has: false } {
  if (read.state === "ok") return { has: true, value: read.value };
  if (read.state === "error" && read.previous !== undefined)
    return { has: true, value: read.previous };
  return { has: false };
}

/**
 * The read a new run begins from, given the read it supersedes. Without
 * retaining: plain loading (the previous value is dropped). With
 * `keepPrevious`: the carried value as stale-ok — an already-stale read
 * stays itself, an error's carried previous becomes the stale value — or
 * plain loading when nothing is carried yet (first load). Pure, so the
 * retain transition is driven directly in tests, as `settleRead` is.
 */
export function beginRead<T>(prev: AsyncRead<T>, keepPrevious: boolean): AsyncRead<T> {
  if (keepPrevious) {
    const carried = carriedValue(prev);
    if (carried.has) {
      return prev.state === "ok" && prev.stale === true
        ? prev
        : { state: "ok", value: carried.value, stale: true };
    }
  }
  return prev.state === "loading" ? prev : { state: "loading" };
}

/**
 * Run one load and apply its landing, unless `isCancelled` says this run has
 * been superseded. This is the guarded `.then`/`.catch` pair every inline
 * copy wrote by hand, factored out so the settle-time check exists once.
 * A synchronous throw from the loader lands as an error read rather than
 * escaping the effect.
 *
 * `options.previousRead` is the read in effect when this run began (the
 * hook supplies it only for retaining runs). When it carries a value, a
 * rejection lands as `{ state: "error", reason, previous }` so the value
 * stays available through the failure; a fulfilment always lands fresh,
 * with no stale marker and no previous key.
 */
export async function settleRead<T>(
  load: () => Promise<T>,
  isCancelled: () => boolean,
  apply: (read: AsyncRead<T>) => void,
  toReason: (error: unknown) => string = errMsg,
  options?: { previousRead?: AsyncRead<T> },
): Promise<void> {
  try {
    const value = await load();
    if (!isCancelled()) apply({ state: "ok", value });
  } catch (error) {
    if (!isCancelled()) {
      const reason = toReason(error);
      const carried: { has: true; value: T } | { has: false } =
        options?.previousRead !== undefined ? carriedValue(options.previousRead) : { has: false };
      apply(
        carried.has
          ? { state: "error", reason, previous: carried.value }
          : { state: "error", reason },
      );
    }
  }
}

export function useAsyncRead<T>(options: UseAsyncReadOptions<T>): AsyncReadHandle<T> {
  const { load, deps = [], enabled = true, toReason, keepPrevious = false } = options;
  const [read, setRead] = useState<AsyncRead<T>>({ state: "loading" });

  // The loader and its options are captured when a run starts (see the header),
  // so the effect below must not depend on their identities. This ref holds the
  // latest ones and is synced after commit, before any run can read it.
  const latest = useRef({ load, toReason, keepPrevious, read, enabled });
  useEffect(() => {
    latest.current = { load, toReason, keepPrevious, read, enabled };
  });

  // Each run owns a generation. Starting a newer run (a dependency change, a
  // reload, unmount) supersedes every older one, so a settlement from an
  // older run is ignored at settle time exactly like the inline `cancelled`
  // flags these sites used to carry.
  const generation = useRef(0);
  const run = useCallback(() => {
    const { load, toReason, keepPrevious, read, enabled: isEnabled } = latest.current;
    if (!isEnabled) return;
    const runGeneration = ++generation.current;
    const cancelled = () => generation.current !== runGeneration;
    // Begin the new run — plain loading, or the retained value as stale —
    // but keep the mount render free of a redundant setState when the
    // read is already the one the run begins from.
    setRead((prev) => beginRead(prev, keepPrevious));
    void settleRead(
      load,
      cancelled,
      setRead,
      toReason,
      keepPrevious ? { previousRead: read } : undefined,
    );
  }, []);

  // The dependency list is chosen by the caller at runtime, so it cannot be an
  // effect literal. This effect runs after every render and re-runs the read
  // only when an entry (or `enabled`) actually changed, comparing element-wise
  // exactly like React compares a literal dependency list.
  const previousInputs = useRef<readonly unknown[] | null>(null);
  useEffect(() => {
    const inputs = [enabled, ...deps];
    const previous = previousInputs.current;
    previousInputs.current = inputs;
    const unchanged =
      previous !== null &&
      previous.length === inputs.length &&
      inputs.every((input, index) => Object.is(input, previous[index]));
    if (unchanged) return;
    // A dependency change supersedes the in-flight run, as the old cleanup did.
    generation.current += 1;
    if (!enabled) return;
    run();
  });

  // Unmount is the one cleanup that cannot be folded into the comparison
  // above, so it stays with a mount-scoped effect.
  useEffect(
    () => () => {
      generation.current += 1;
    },
    [],
  );

  return { read, reload: run };
}
