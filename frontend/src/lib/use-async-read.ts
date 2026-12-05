import { useCallback, useEffect, useState } from "react";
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
 *   clearing the preview before re-reading.) Sites that instead *retain* the
 *   old data under a separate `loading` boolean (WorkforceSection's local
 *   `useAsync`) are a different shape and do not migrate onto this hook
 *   until that shape is shared deliberately.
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
 * is in `deps`. `reload` re-runs the current load (and resets to loading);
 * it replaces the `refreshKey` nonce state several sections carried solely
 * to re-trigger their effects.
 */
export type AsyncRead<T> =
  | { state: "loading" }
  | { state: "ok"; value: T }
  | { state: "error"; reason: string };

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
}

export interface AsyncReadHandle<T> {
  read: AsyncRead<T>;
  /** Re-run the current load, resetting to loading first. */
  reload: () => void;
}

/**
 * Run one load and apply its landing, unless `isCancelled` says this run has
 * been superseded. This is the guarded `.then`/`.catch` pair every inline
 * copy wrote by hand, factored out so the settle-time check exists once.
 * A synchronous throw from the loader lands as an error read rather than
 * escaping the effect.
 */
export async function settleRead<T>(
  load: () => Promise<T>,
  isCancelled: () => boolean,
  apply: (read: AsyncRead<T>) => void,
  toReason: (error: unknown) => string = errMsg,
): Promise<void> {
  try {
    const value = await load();
    if (!isCancelled()) apply({ state: "ok", value });
  } catch (error) {
    if (!isCancelled()) apply({ state: "error", reason: toReason(error) });
  }
}

export function useAsyncRead<T>(options: UseAsyncReadOptions<T>): AsyncReadHandle<T> {
  const { load, deps = [], enabled = true, toReason } = options;
  const [read, setRead] = useState<AsyncRead<T>>({ state: "loading" });
  const [nonce, setNonce] = useState(0);

  const reload = useCallback(() => setNonce((n) => n + 1), []);

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    // Reset to loading for the new parameters — but keep the mount render
    // free of a redundant setState when the read is already loading.
    setRead((prev) => (prev.state === "loading" ? prev : { state: "loading" }));
    void settleRead(load, () => cancelled, setRead, toReason);
    return () => {
      cancelled = true;
    };
    // `load`/`toReason` are captured when a run starts; `deps` is the
    // caller's list of the values they read (see the header).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, nonce, enabled]);

  return { read, reload };
}
