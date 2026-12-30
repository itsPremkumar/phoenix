"use client";

import { Power, Settings2 } from "lucide-react";
import { useEffect, useRef } from "react";
import { chatModesByGroup } from "@/lib/chat-modes";
import {
  defaultStorage,
  readStoredSwarmPreference,
  reconcileSwarmMode,
  storeSwarmPreference,
} from "@/lib/swarm-preference";

/**
 * Compact swarm control for the composer.
 *
 * Mirrors `DelegationPlanPreview`'s discipline: the toggle is persisted, the
 * stored value is reconciled against the modes this build actually offers, and
 * the write is gated on the restore having run so a first-paint write cannot
 * clobber the stored preference.
 *
 * The preference lifecycle itself lives one level up, in
 * {@link useSwarmPreferenceSync}: this control is only mounted with the modes
 * sheet, so restoring here would leave the send label and the preflight
 * unaware of the stored choice until the sheet was opened.
 *
 * The control is **dispatch**. Toggling it on spends the next prompt as a
 * coordinator swarm — `POST /api/swarms` then `POST /api/swarms/{id}/run-async`
 * — and the regular `/runs/stream` admission is never issued for that turn.
 * The branch decision lives in `lib/swarm-send.ts` (`buildSwarmSendRequest`),
 * which returns exactly one of the two request shapes so the same prompt can
 * never be double-spent.
 */
type Props = {
  enabled: boolean;
  mode: string;
  concurrency: number;
  onEnabledChange: (enabled: boolean) => void;
  onModeChange: (mode: string) => void;
  onConcurrencyChange: (n: number) => void;
  disabled?: boolean;
};

export interface SwarmPreferenceState {
  enabled: boolean;
  mode: string;
  concurrency: number;
  onEnabledChange: (enabled: boolean) => void;
  onModeChange: (mode: string) => void;
  onConcurrencyChange: (concurrency: number) => void;
}

/**
 * Restores, reconciles and persists the swarm preference for the page.
 *
 * Called once by `ChatView` rather than by the modes sheet, because the sheet
 * only mounts when it is opened while the preflight and the send label are on
 * screen from the first paint. The restore is a mount-only read; the write is
 * gated on it and skips the value it just restored, so loading the chat page
 * cannot rewrite the stored preference with defaults.
 */
export function useSwarmPreferenceSync({
  enabled,
  mode,
  concurrency,
  onEnabledChange,
  onModeChange,
  onConcurrencyChange,
}: SwarmPreferenceState): void {
  // A ref, not state: it only gates the write effect and is never rendered.
  const restored = useRef(false);
  // What the store currently holds, so the write effect can tell a restore
  // (nothing to write) from an operator change (write it).
  const snapshot = useRef<string | null>(null);
  // The mount-only restore must call the LATEST setters without re-running when
  // their identity changes; a ref is the honest dependency there.
  const setters = useRef({ onEnabledChange, onModeChange, onConcurrencyChange });
  // Latest-setter ref; synced after commit so the mount-only restore below
  // still calls the newest callbacks without re-running.
  useEffect(() => {
    setters.current = { onEnabledChange, onModeChange, onConcurrencyChange };
  });

  useEffect(() => {
    const stored = readStoredSwarmPreference(defaultStorage());
    const available = chatModesByGroup("swarm").map((candidate) => candidate.value);
    const initial = stored
      ? {
          enabled: stored.enabled,
          mode: reconcileSwarmMode(stored.mode, available).mode,
          concurrency: stored.concurrency,
        }
      : { enabled: false, mode: "auto", concurrency: 4 };
    if (stored) {
      setters.current.onEnabledChange(initial.enabled);
      setters.current.onModeChange(initial.mode);
      setters.current.onConcurrencyChange(initial.concurrency);
    }
    // The snapshot is the RAW stored value: a mode the build dropped is
    // reconciled above and then written back as the correction.
    snapshot.current = JSON.stringify(stored ?? { enabled: false, mode: "auto", concurrency: 4 });
    restored.current = true;
  }, []);

  useEffect(() => {
    if (!restored.current) return;
    const next = { enabled, mode, concurrency };
    const serialized = JSON.stringify(next);
    if (snapshot.current === serialized) return;
    snapshot.current = serialized;
    storeSwarmPreference(defaultStorage(), next);
  }, [enabled, mode, concurrency]);
}

export function SwarmModeControl({
  enabled,
  mode,
  concurrency,
  onEnabledChange,
  onModeChange,
  onConcurrencyChange,
  disabled = false,
}: Props) {
  // The swarm topologies are the catalog's `swarm` group; this control owns no
  // list of its own.
  const swarmModes = chatModesByGroup("swarm");

  return (
    <fieldset
      className={`m-0 min-w-0 flex items-center gap-1.5 rounded-lg border px-2 py-1.5 text-[11px] transition-colors ${
        enabled
          ? "border-emerald-500/40 bg-emerald-500/5 text-emerald-700 dark:text-emerald-400"
          : "border-border/70 bg-muted/60 text-muted-foreground"
      }`}
      aria-label="Swarm mode"
    >
      <button
        type="button"
        disabled={disabled}
        onClick={() => onEnabledChange(!enabled)}
        className="inline-flex items-center min-h-6 gap-1 font-medium"
        title={
          enabled
            ? "The next prompt is dispatched as a coordinator swarm"
            : "Send the next prompt as a coordinator swarm"
        }
        aria-pressed={enabled}
      >
        <Power className={`size-3 ${enabled ? "text-emerald-500" : ""}`} />
        <span>Swarm mode</span>
      </button>

      {enabled && (
        <>
          <span className="text-border/60">|</span>
          <label className="sr-only" htmlFor="composer-swarm-mode">
            Swarm topology
          </label>
          <select
            id="composer-swarm-mode"
            value={mode}
            disabled={disabled}
            onChange={(e) => onModeChange(e.target.value)}
            className="max-w-32 bg-transparent text-[11px] focus:outline-none"
            title="Swarm topology: how the coordinator decomposes the goal"
          >
            {swarmModes.map((m) => (
              <option key={m.id} value={m.value}>
                {m.label}
              </option>
            ))}
          </select>
          <span className="text-border/60">|</span>
          <label className="sr-only" htmlFor="composer-swarm-concurrency">
            Swarm concurrency
          </label>
          <input
            id="composer-swarm-concurrency"
            type="number"
            min={0}
            max={1000}
            value={concurrency}
            disabled={disabled}
            onChange={(e) => {
              const v = Number(e.target.value);
              if (Number.isFinite(v) && v >= 0 && v <= 1000) onConcurrencyChange(Math.floor(v));
            }}
            className="w-16 bg-transparent text-[11px] focus:outline-none"
            aria-label="Maximum concurrent swarm workers; 0 selects automatic sizing"
            title="Worker ceiling: 0 = auto, 1-1000 = requested maximum. Task graph width and runtime/provider capacity can lower actual concurrency."
          />
          <span className="text-[9px] text-muted-foreground">
            {concurrency === 0 ? "auto" : "workers max"}
          </span>
          <Settings2 className="size-3 opacity-50" aria-hidden="true" />
        </>
      )}
    </fieldset>
  );
}

export default SwarmModeControl;
