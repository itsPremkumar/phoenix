"use client";

// The room switcher: the palette Ctrl/Cmd+K opens over the inbox.
//
// It lists the workspace's own conversations - rooms and threads alike, from
// `allConvs` - so it owns no read and can never disagree with the list behind
// it. The ARIA combobox/listbox pattern keeps focus in the input and points at
// the active option with `aria-activedescendant`: Arrow keys move, Enter opens,
// Esc closes. Focus trapping and restore are the shared overlay hooks.

import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { Search } from "lucide-react";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";
import {
  flattenPalette,
  paletteGroups,
  stepPaletteIndex,
  type PaletteEntry,
} from "./palette";
import { FOCUS_RING } from "./shared";
import type { MessagesModel } from "./useMessagesWorkspace";

export function RoomSwitcher({ model }: { model: MessagesModel }) {
  const { allConvs, openConversation, setSwitcherOpen, switcherOpen } = model;
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const panelRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const pressedOnBackdrop = useRef(false);
  const baseId = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const listboxId = `${baseId}-rooms`;
  const optionId = useCallback(
    (entry: PaletteEntry) => `${baseId}-${entry.id.replace(/[^a-zA-Z0-9_-]/g, "-")}`,
    [baseId],
  );

  // Escape, the focus trap and focus restore are the shared overlay behaviour;
  // the input is focused by the effect below, so auto-focus stays off.
  useFocusTrap(panelRef, switcherOpen, () => setSwitcherOpen(false), false);
  useScrollLock(switcherOpen);

  const groups = useMemo(
    () => paletteGroups(allConvs, query),
    [allConvs, query],
  );
  const options = useMemo(() => flattenPalette(groups), [groups]);
  const safeIndex =
    options.length === 0 ? 0 : Math.min(activeIndex, options.length - 1);
  const active = options[safeIndex];

  // A fresh query starts at the top; the open palette starts empty. Resetting
  // when `switcherOpen` flips is derived during render (the documented
  // adjust-state-on-prop-change pattern) instead of an effect that renders
  // once with the previous room's query.
  const [wasOpen, setWasOpen] = useState(switcherOpen);
  if (switcherOpen !== wasOpen) {
    setWasOpen(switcherOpen);
    if (switcherOpen) {
      setQuery("");
      setActiveIndex(0);
    }
  }

  useEffect(() => {
    if (!switcherOpen) return;
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [switcherOpen]);

  // Keep the active option in view: with more rooms than fit in the listbox,
  // ArrowDown must not move an invisible selection.
  useEffect(() => {
    if (!switcherOpen || !active) return;
    document
      .getElementById(optionId(active))
      ?.scrollIntoView({ block: "nearest" });
  }, [switcherOpen, active, optionId]);

  const choose = (entry: PaletteEntry) => {
    openConversation(entry.conv);
    setSwitcherOpen(false);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (
      (event.metaKey || event.ctrlKey) &&
      !event.altKey &&
      event.key.toLowerCase() === "k"
    ) {
      event.preventDefault();
      setSwitcherOpen(false);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      setSwitcherOpen(false);
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      setActiveIndex((index) =>
        stepPaletteIndex(index, event.key === "ArrowDown" ? 1 : -1, options.length),
      );
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      if (active) choose(active);
    }
  };

  if (!switcherOpen) return null;

  const renderOption = (entry: PaletteEntry) => {
    const index = options.indexOf(entry);
    const selected = index === safeIndex;
    return (
      <button
        key={entry.id}
        id={optionId(entry)}
        type="button"
        role="option"
        aria-selected={selected}
        tabIndex={-1}
        onMouseEnter={() => setActiveIndex(index)}
        onClick={() => choose(entry)}
        className={`flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm [@media(pointer:coarse)]:min-h-11 ${
          selected
            ? "bg-muted text-foreground"
            : "text-muted-foreground hover:bg-muted/60 hover:text-foreground"
        }`}
      >
        <span className="min-w-0 flex-1 truncate">{entry.title}</span>
        <span className="shrink-0 truncate text-xs text-muted-foreground">
          {entry.subtitle}
        </span>
      </button>
    );
  };

  return createPortal(
    <div
      data-slot="room-switcher"
      className="fixed inset-0 z-50 flex items-start justify-center bg-agent-surface-canvas/80 p-4 pt-[12vh] backdrop-blur-sm motion-safe:animate-in motion-safe:fade-in motion-reduce:animate-none"
    >
      {/* The backdrop is a real button, not a click handler on a static div.
          It is not a tab stop; Escape and the room rows are the keyboard paths. */}
      <button
        type="button"
        aria-label="Close room switcher"
        tabIndex={-1}
        onPointerDown={(event) => {
          pressedOnBackdrop.current = event.target === event.currentTarget;
        }}
        onClick={(event) => {
          if (event.target === event.currentTarget && pressedOnBackdrop.current) {
            setSwitcherOpen(false);
          }
        }}
        className="absolute inset-0 cursor-default"
      />
      <dialog
        open
        ref={panelRef}
        aria-modal="true"
        aria-label="Room switcher"
        className="relative m-0 flex max-h-[70vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-border/70 bg-popover p-0 text-inherit elev-3 motion-safe:animate-in motion-safe:fade-in motion-safe:zoom-in-95 motion-reduce:animate-none max-sm:fixed max-sm:inset-0 max-sm:h-full max-sm:max-h-none max-sm:max-w-none max-sm:rounded-none"
      >
        <div className="flex items-center gap-2 border-b border-border/60 px-4 py-3">
          <Search aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls={listboxId}
            aria-activedescendant={active ? optionId(active) : undefined}
            aria-autocomplete="list"
            aria-label="Search rooms and threads"
            placeholder="Search rooms and threads"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={onKeyDown}
            className={`min-w-0 flex-1 rounded-md bg-transparent text-sm text-foreground placeholder:text-muted-foreground focus:outline-none ${FOCUS_RING}`}
          />
          <kbd className="rounded border border-border/70 px-1.5 py-0.5 text-xs text-muted-foreground">
            Esc
          </kbd>
        </div>

        <div
          id={listboxId}
          role="listbox"
          aria-label="Rooms and threads"
          className="min-h-0 flex-1 overflow-y-auto p-2"
        >
          {options.length === 0 ? (
            <output className="block px-2 py-6 text-center text-sm text-muted-foreground">
              No room or thread matches "{query.trim()}".
            </output>
          ) : (
            <>
              {groups.rooms.length > 0 && (
                <fieldset className="m-0 min-w-0 border-0 p-0" aria-label="Rooms">
                  <p
                    aria-hidden="true"
                    className="px-2 pb-1 pt-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground"
                  >
                    Rooms
                  </p>
                  {groups.rooms.map(renderOption)}
                </fieldset>
              )}
              {groups.threads.length > 0 && (
                <fieldset className="m-0 min-w-0 border-0 p-0" aria-label="Threads">
                  <p
                    aria-hidden="true"
                    className="px-2 pb-1 pt-2 text-xs font-semibold uppercase tracking-wide text-muted-foreground"
                  >
                    Threads
                  </p>
                  {groups.threads.map(renderOption)}
                </fieldset>
              )}
            </>
          )}
        </div>

        <p className="border-t border-border/60 px-4 py-2 text-xs text-muted-foreground">
          ↑↓ to move · Enter to open · Esc to close
        </p>
      </dialog>
    </div>,
    document.body,
  );
}
