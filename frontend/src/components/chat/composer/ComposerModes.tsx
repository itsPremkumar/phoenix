"use client";

/**
 * The composer's one execution-mode control: a chip that opens the modes sheet.
 *
 * WHY A SHEET
 * -----------
 * The composer used to show a 10-option subagent `<select>`, a permanent
 * "Send as swarm" button, four voice buttons, APEX autopilot and the reasoning
 * controls all at once. That is a control panel, not a message box. This
 * component is the one home for the mode decision, and everything it offers is
 * still here - the sheet is a level down, not a deletion.
 *
 * THE ROWS ARE THE CATALOG
 * ------------------------
 * Sections and rows come from `chatModesByGroup()` in `lib/chat-modes.ts`, the
 * single declaration of every mode. Mapping the catalog (rather than keeping a
 * second list here) is what makes the retention claim true by construction: a
 * mode cannot exist in the catalog and be missing from the sheet. The native
 * selector the sheet also hosts is the complete control for the runtime
 * `type:<worker>` rows, which cannot be enumerated statically.
 *
 * SWARM IS A MODE OF SENDING
 * -------------------------
 * Choosing any swarm topology turns the swarm send on; choosing any other mode
 * turns it off. `SwarmModeControl` keeps its topology/concurrency/persistence
 * behaviour, rendered inside the sheet's Swarm section instead of as a
 * permanent button beside the input.
 */

import React, { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronDown, Gauge, Search, X } from "lucide-react";
import {
  availableChatModeSections,
  chatModesByGroup,
  CHAT_MODES,
  executionChoiceRows,
  type ChatMode,
  type ExecutionModeSettings,
} from "@/lib/chat-modes";
import { useFloatingMenu } from "@/lib/use-floating-menu";
import { SwarmModeControl } from "@/components/SwarmModeControl";

/** `w-[26rem]`. Pinned so the width and the geometry cap agree. */
const PANEL_WIDTH = 416;
const PANEL_ID = "composer-modes-sheet";

export interface ComposerModesProps {
  /** The selected delegation value (`off`, `auto`, `category:*`, `type:*`, `engine:*`). */
  value: string;
  onValueChange: (value: string) => void;
  /** Whether the next prompt is dispatched as a coordinator swarm. */
  swarm: boolean;
  onSwarmChange: (enabled: boolean) => void;
  /** The selected swarm topology, so the chip and the sheet agree with the send. */
  swarmMode?: string | undefined;
  onSwarmModeChange?: ((mode: string) => void) | undefined;
  /** Worker ceiling; `0` means automatic sizing. */
  swarmConcurrency?: number | undefined;
  onSwarmConcurrencyChange?: ((n: number) => void) | undefined;
  /**
   * Whether swarm dispatch is wired on this surface.
   *
   * A swarm row that cannot change anything would be a dead control, so when
   * this is false the rows are disabled and say why instead.
   */
  swarmAvailable?: boolean | undefined;
  disabled?: boolean | undefined;
  /** The unabridged detail of the selected mode, used as the chip's tooltip. */
  title?: string | undefined;
  /**
   * The label the complete selector currently shows for `value`.
   *
   * `CHAT_MODES` covers the static rows, but the selector also carries the
   * Gateway's runtime `type:*` workers, which cannot be enumerated here. When
   * supplied this is the authority for the chip, so a runtime worker is named
   * instead of rendered as its wire value.
   */
  selectedLabel?: string | undefined;
  /**
   * The backend's execution settings, when the host has read them.
   *
   * Omitted means "not reported": every catalog row stays available. A choice
   * the payload sends as `null` is absent, and its rows are hidden - never
   * rendered as disabled controls the operator cannot enable from here.
   */
  modeSettings?: ExecutionModeSettings | null | undefined;
  /** The complete native selector and the run-limit controls to host in the sheet. */
  children?: React.ReactNode;
}

/** The topology the current swarm mode names, or `null` for an unknown value. */
function swarmTopologyLabel(swarmMode: string): string {
  const topology = chatModesByGroup("swarm").find((mode) => mode.value === swarmMode);
  return topology ? topology.label : swarmMode;
}

/** The catalog label for a non-swarm value, or the value itself when undeclared. */
function modeLabel(value: string): string {
  const mode = CHAT_MODES.find((candidate) => candidate.group !== "swarm" && candidate.value === value);
  return mode ? mode.label : value;
}

export function ComposerModes({
  value,
  onValueChange,
  swarm,
  onSwarmChange,
  swarmMode = "auto",
  onSwarmModeChange,
  swarmConcurrency = 4,
  onSwarmConcurrencyChange,
  swarmAvailable = true,
  disabled = false,
  title,
  selectedLabel,
  modeSettings,
  children,
}: ComposerModesProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [portalReady, setPortalReady] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setPortalReady(true);
  }, []);

  const { panel, close } = useFloatingMenu(triggerRef, panelRef, {
    open,
    setOpen,
    panelWidth: PANEL_WIDTH,
    focusTriggerOnEscape: true,
    // The filtered list shrinks under the panel as the query narrows; without
    // this the cap would stay at the height of the unfiltered sheet.
    remeasureDeps: [query, swarm],
  });

  const closeSheet = () => {
    close();
    setQuery("");
  };

  /**
   * The modes the backend exposes, as sections.
   *
   * `modeSettings` omitted keeps the whole catalog; an explicitly absent
   * choice removes its rows from the sheet entirely.
   */
  const availableSections = useMemo(
    () => availableChatModeSections(modeSettings),
    [modeSettings],
  );
  const availableCount = availableSections.reduce(
    (count, section) => count + section.modes.length,
    0,
  );
  const choiceRows = useMemo(
    () => (modeSettings ? executionChoiceRows(modeSettings) : []),
    [modeSettings],
  );

  /** Sections matching the query, with the query matched against every word shown. */
  const sections = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return availableSections;
    return availableSections
      .map((section) => ({
        ...section,
        modes: section.modes.filter((mode) =>
          `${section.label} ${mode.label} ${mode.description}`
            .toLowerCase()
            .includes(needle),
        ),
      }))
      .filter((section) => section.modes.length > 0);
  }, [availableSections, query]);

  const matches = sections.reduce((count, section) => count + section.modes.length, 0);
  const searchable = availableCount > 8;

  const chipLabel = swarm
    ? `Swarm · ${swarmTopologyLabel(swarmMode)} · ${swarmConcurrency === 0 ? "auto" : String(swarmConcurrency)}`
    : `Mode: ${selectedLabel || modeLabel(value)}`;

  const isSelected = (mode: ChatMode): boolean =>
    mode.group === "swarm"
      ? swarm && mode.value === swarmMode
      : !swarm && mode.value === value;

  const choose = (mode: ChatMode) => {
    if (disabled) return;
    if (mode.group === "swarm") {
      if (!swarmAvailable) return;
      onSwarmChange(true);
      onSwarmModeChange?.(mode.value);
      // Stay open: the topology choice is usually followed by a concurrency
      // change in the same section.
      return;
    }
    // Swarm is one of the ways to send, so any other mode leaves it.
    onSwarmChange(false);
    onValueChange(mode.value);
    closeSheet();
  };

  return (
    <div className="relative inline-flex min-w-0">
      <button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        onClick={() => (open ? closeSheet() : setOpen(true))}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? PANEL_ID : undefined}
        title={title ?? "Execution mode: what this message runs as"}
        className={`inline-flex min-w-0 max-w-[16rem] items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs font-medium motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 focus:outline-none focus:ring-1 focus:ring-primary/40 disabled:opacity-50 ${
          swarm || value !== "off"
            ? "border-primary/40 bg-primary/10 text-primary"
            : "border-border/80 bg-muted/60 text-foreground hover:bg-muted"
        }`}
      >
        <Gauge className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="truncate">{chipLabel}</span>
        <ChevronDown
          className={`size-3 shrink-0 motion-safe:transition-transform motion-reduce:transition-none dur-fast ${open ? "rotate-180" : ""}`}
          aria-hidden="true"
        />
      </button>

      {open && portalReady
        ? createPortal(
            <div
              ref={panelRef}
              id={PANEL_ID}
              role="dialog"
              aria-label="Execution modes"
              style={{
                position: "fixed",
                top: panel?.top ?? 0,
                left: panel?.left ?? 0,
                width: PANEL_WIDTH,
                maxHeight: panel?.maxHeight ?? undefined,
                visibility: panel ? undefined : "hidden",
              }}
              className="z-[100] overflow-y-auto overscroll-contain rounded-2xl border border-border/80 bg-popover p-2 text-popover-foreground elev-3 motion-safe:animate-in motion-safe:fade-in motion-safe:zoom-in-95 motion-reduce:animate-none dur-fast focus:outline-none"
            >
              <div className="flex items-center justify-between gap-2 px-1 pb-1.5">
                <div className="min-w-0">
                  <p className="text-xs font-semibold text-foreground">Execution mode</p>
                  <p className="text-xs text-muted-foreground">
                    One home for every mode; the composer stays quiet.
                  </p>
                </div>
                <button
                  type="button"
                  onClick={closeSheet}
                  className="rounded-lg p-1.5 text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 hover:bg-muted hover:text-foreground"
                  aria-label="Close execution modes"
                >
                  <X className="size-4" aria-hidden="true" />
                </button>
              </div>

              {searchable && (
                <div className="relative px-1 pb-1.5">
                  <Search
                    className="pointer-events-none absolute left-3.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground"
                    aria-hidden="true"
                  />
                  <input
                    type="search"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder={`Search ${availableCount} modes…`}
                    aria-label="Search execution modes"
                    autoFocus
                    className="w-full rounded-lg border border-border/70 bg-muted/40 py-1.5 pl-8 pr-2 text-xs text-foreground placeholder:text-muted-foreground focus:outline-none focus:ring-1 focus:ring-primary/40 [@media(pointer:coarse)]:min-h-11"
                  />
                </div>
              )}

              {choiceRows.length > 0 && (
                <div className="mx-1 mb-1.5 rounded-lg border border-border/60 bg-muted/30 p-1.5">
                  <p className="px-1 pb-0.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground/80">
                    Backend choices
                  </p>
                  {choiceRows.map((row) => (
                    <div
                      key={row.id}
                      className="flex items-baseline justify-between gap-2 px-1 py-0.5 text-xs"
                    >
                      <span className="shrink-0 text-muted-foreground">{row.label}</span>
                      <span className="min-w-0 truncate text-right">
                        {row.availability === "effective"
                          ? row.value
                          : row.availability === "absent"
                            ? "absent"
                            : "not reported"}
                        {row.limits.length > 0 && (
                          <span className="text-muted-foreground">
                            {" · "}
                            {row.limits.map((limit) => `${limit.label} ${limit.value}`).join(", ")}
                          </span>
                        )}
                      </span>
                    </div>
                  ))}
                </div>
              )}

              <div className="max-h-[min(52vh,28rem)] overflow-y-auto px-1">
                {matches === 0 ? (
                  <p className="px-2 py-3 text-xs text-muted-foreground">
                    No mode matches “{query.trim()}”. Clear the search to see all {availableCount} modes.
                  </p>
                ) : (
                  sections.map((section) => (
                    <div key={section.group} className="pb-1.5 last:pb-0">
                      <div className="px-2 pb-0.5 pt-1.5 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground/80">
                        {section.label}
                      </div>
                      <div className="space-y-0.5">
                        {section.modes.map((mode) => {
                          const selected = isSelected(mode);
                          const modeDisabled = disabled || (mode.group === "swarm" && !swarmAvailable);
                          return (
                            <button
                              key={mode.id}
                              type="button"
                              disabled={modeDisabled}
                              aria-pressed={selected}
                              onClick={() => choose(mode)}
                              className={`flex w-full items-start gap-2 rounded-lg px-2 py-1.5 text-left motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 disabled:cursor-not-allowed disabled:opacity-50 ${
                                selected
                                  ? "bg-primary/10 text-primary"
                                  : "text-foreground hover:bg-muted/60"
                              }`}
                            >
                              <span className="flex size-4 shrink-0 justify-center pt-0.5">
                                {selected && <Check className="size-3.5" aria-hidden="true" />}
                              </span>
                              <span className="min-w-0 flex-1">
                                <span className="block truncate text-xs font-medium">{mode.label}</span>
                                <span className="block text-xs leading-snug text-muted-foreground">
                                  {mode.description}
                                </span>
                              </span>
                            </button>
                          );
                        })}
                      </div>
                      {section.group === "swarm" && (
                        <div className="mt-1 space-y-1 rounded-lg border border-border/60 bg-muted/30 p-1.5">
                          {!swarmAvailable && (
                            <p className="px-1 text-xs text-muted-foreground">
                              Swarm dispatch is not wired on this surface.
                            </p>
                          )}
                          {onSwarmModeChange && onSwarmConcurrencyChange && (
                            <SwarmModeControl
                              enabled={swarm}
                              mode={swarmMode}
                              concurrency={swarmConcurrency}
                              onEnabledChange={onSwarmChange}
                              onModeChange={onSwarmModeChange}
                              onConcurrencyChange={onSwarmConcurrencyChange}
                              disabled={disabled}
                            />
                          )}
                        </div>
                      )}
                    </div>
                  ))
                )}
              </div>

              {children && (
                <div className="mt-1 space-y-2 border-t border-border/60 px-1 pt-2">
                  {children}
                </div>
              )}
            </div>,
            document.body,
          )
        : null}
    </div>
  );
}

export default ComposerModes;
