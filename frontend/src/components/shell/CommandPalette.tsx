"use client";

import type React from "react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Search } from "lucide-react";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";
import { VIEW_REGISTRY, railGroups, type WorkspaceView } from "@/lib/workspace-view";

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onOpenView: (view: WorkspaceView) => void;
}

/**
 * The workspace command palette (Phase 2B, behind `ui.shell_v2`).
 *
 * A modal search over the single view registry: every view in rail order when
 * the query is empty, grouped by rail group as the query narrows. It is the
 * ARIA combobox/listbox pattern - the input keeps focus and points at the
 * active option with `aria-activedescendant`, so ArrowDown/ArrowUp move without
 * tearing focus out of the field, Enter opens, Escape closes.
 *
 * The Cmd/Ctrl+K chord is handled here too, as a toggle, because the host
 * deliberately ignores the shortcut while focus is in an editable element -
 * which is exactly where focus sits once this palette is open.
 */
export function CommandPalette({
  open,
  onOpenChange,
  onOpenView,
}: CommandPaletteProps): React.ReactElement | null {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const baseId = useId();
  const panelRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const pressedOnBackdrop = useRef(false);

  // Escape, the focus trap and focus restore are the shared overlay behaviour;
  // the input is focused by the effect below, so auto-focus stays off.
  useFocusTrap(panelRef, open, () => onOpenChange(false), false);
  useScrollLock(open);

  const needle = query.trim().toLowerCase();
  const groups = useMemo(
    () =>
      railGroups()
        .map((group) => ({
          id: group.id,
          label: group.label,
          views: group.views.filter((viewId) => {
            const entry = VIEW_REGISTRY.find((candidate) => candidate.id === viewId);
            if (!entry) return false;
            if (!needle) return true;
            return (
              entry.label.toLowerCase().includes(needle) ||
              entry.blurb.toLowerCase().includes(needle) ||
              entry.id.toLowerCase().includes(needle)
            );
          }),
        }))
        .filter((group) => group.views.length > 0),
    [needle],
  );
  const options = useMemo(() => groups.flatMap((group) => [...group.views]), [groups]);
  const safeIndex = options.length === 0 ? 0 : Math.min(activeIndex, options.length - 1);
  const optionId = (view: WorkspaceView) => `${baseId}-option-${view}`;
  const activeOption = options[safeIndex];
  const activeId = activeOption === undefined ? undefined : optionId(activeOption);

  // A fresh query starts at the top; the open palette starts empty. The reset
  // is derived during render (the documented adjust-state pattern); only the
  // focus move is DOM work and stays in an effect.
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setQuery("");
      setActiveIndex(0);
    }
  }

  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);

  // The active option may be below the fold of the listbox.
  useEffect(() => {
    if (!open || !activeId) return;
    document.getElementById(activeId)?.scrollIntoView({ block: "nearest" });
  }, [open, activeId]);

  const openView = (view: WorkspaceView) => {
    onOpenView(view);
    onOpenChange(false);
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (
      (event.metaKey || event.ctrlKey) &&
      !event.shiftKey &&
      !event.altKey &&
      event.key.toLowerCase() === "k"
    ) {
      event.preventDefault();
      // Holding the chord repeats keydown; toggling on each repeat would
      // flicker the palette. The first press already closed it.
      if (event.repeat) return;
      onOpenChange(false);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      onOpenChange(false);
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (options.length === 0) return;
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? 1 : -1;
      setActiveIndex(
        (current) =>
          ((Math.min(current, options.length - 1)) + delta + options.length) %
          options.length,
      );
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      const view = options[safeIndex];
      if (view) openView(view);
    }
  };

  if (!open) return null;

  return createPortal(
    <div
      data-slot="command-palette"
      className="fixed inset-0 z-50 flex items-start justify-center bg-agent-surface-canvas/80 p-4 pt-[12vh] backdrop-blur-sm motion-safe:animate-in motion-safe:fade-in motion-safe:[animation-duration:240ms] motion-reduce:animate-none"
    >
      {/* The backdrop is a real button, not a click handler on a static div.
          It is not a tab stop; Escape and the options are the keyboard paths. */}
      <button
        type="button"
        aria-label="Close command palette"
        tabIndex={-1}
        onPointerDown={(event) => {
          pressedOnBackdrop.current = event.target === event.currentTarget;
        }}
        onClick={(event) => {
          if (event.target === event.currentTarget && pressedOnBackdrop.current) {
            onOpenChange(false);
          }
        }}
        className="absolute inset-0 cursor-default"
      />
      <dialog
        open
        ref={panelRef}
        aria-modal="true"
        aria-label="Search views"
        className="relative m-0 flex max-h-[70vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-0 text-inherit elev-3 motion-safe:animate-in motion-safe:fade-in motion-safe:zoom-in-95 motion-safe:ease-emphasised motion-safe:[animation-duration:240ms] motion-reduce:animate-none max-sm:fixed max-sm:inset-0 max-sm:h-full max-sm:max-h-none max-sm:max-w-none max-sm:rounded-none"
      >
        <div className="flex items-center gap-2 border-b border-agent-line-subtle px-4 py-3">
          <Search aria-hidden="true" className="size-4 shrink-0 text-agent-ink-tertiary" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls={`${baseId}-listbox`}
            aria-activedescendant={activeId}
            aria-autocomplete="list"
            aria-label="Search views"
            placeholder="Search views"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={onKeyDown}
            className="min-w-0 flex-1 rounded-md bg-transparent text-sm text-agent-ink-primary placeholder:text-agent-ink-tertiary focus:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-panel"
          />
          <kbd className="rounded border border-agent-line-subtle px-1.5 py-0.5 text-xs text-agent-ink-tertiary">
            Esc
          </kbd>
        </div>

        <div
          id={`${baseId}-listbox`}
          role="listbox"
          aria-label="Workspace views"
          className="panel-scroll-contain min-h-0 flex-1 overflow-y-auto p-2"
        >
          {groups.length === 0 ? (
            <p className="px-2 py-6 text-center text-sm text-agent-ink-secondary">
              No view matches "{query.trim()}".
            </p>
          ) : (
            groups.map((group) => (
              <fieldset key={group.id} aria-label={group.label} className="m-0 min-w-0 border-0 p-0">
                <p
                  aria-hidden="true"
                  className="px-2 pb-1 pt-2 text-xs font-semibold uppercase tracking-wide text-agent-ink-tertiary"
                >
                  {group.label}
                </p>
                {group.views.map((viewId) => {
                  const entry = VIEW_REGISTRY.find((candidate) => candidate.id === viewId);
                  if (!entry) return null;
                  const Icon = entry.icon;
                  const index = options.indexOf(viewId);
                  const selected = index === safeIndex;
                  return (
                    <button
                      key={viewId}
                      id={optionId(viewId)}
                      type="button"
                      role="option"
                      aria-selected={selected}
                      tabIndex={-1}
                      onMouseEnter={() => setActiveIndex(index)}
                      onClick={() => openView(viewId)}
                      className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm [@media(pointer:coarse)]:min-h-11 ${
                        selected
                          ? "bg-agent-surface-raised text-agent-ink-primary"
                          : "text-agent-ink-secondary hover:bg-agent-surface-raised hover:text-agent-ink-primary"
                      }`}
                    >
                      <Icon aria-hidden="true" className="size-4 shrink-0" />
                      <span className="truncate">{entry.label}</span>
                      <span className="ml-auto truncate text-xs text-agent-ink-tertiary">
                        {entry.blurb}
                      </span>
                    </button>
                  );
                })}
              </fieldset>
            ))
          )}
        </div>
      </dialog>
    </div>,
    document.body,
  );
}
