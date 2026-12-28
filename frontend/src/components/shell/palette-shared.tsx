"use client";

import { useEffect, useRef, useState, type RefObject } from "react";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";

/**
 * The invisible backdrop behind a command-palette-style dialog.
 *
 * A real button (not a click handler on a static div) so keyboard and pointer
 * semantics stay honest. It is not a tab stop; Escape and the option rows are
 * the keyboard paths. The press-origin guard ensures a drag that started inside
 * the dialog and ended on the backdrop does not close it.
 */
export function PaletteBackdrop({
  label,
  onClose,
}: {
  label: string;
  onClose: () => void;
}) {
  const pressedOnBackdrop = useRef(false);
  return (
    <button
      type="button"
      aria-label={label}
      tabIndex={-1}
      onPointerDown={(event) => {
        pressedOnBackdrop.current = event.target === event.currentTarget;
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget && pressedOnBackdrop.current) {
          onClose();
        }
      }}
      className="absolute inset-0 cursor-default"
    />
  );
}

/** Focus the palette input on open (after the frame paints). */
export function usePaletteInputFocus(
  open: boolean,
  inputRef: RefObject<HTMLInputElement | null>,
) {
  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open, inputRef]);
}

/**
 * Query + active-index state for a command-palette-style listbox.
 *
 * A fresh query starts at the top; the open palette starts empty. The reset is
 * derived during render (the documented adjust-state-on-prop-change pattern)
 * instead of an effect that renders once with the previous query/selection.
 */
export function usePaletteResetState(open: boolean) {
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const [wasOpen, setWasOpen] = useState(open);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setQuery("");
      setActiveIndex(0);
    }
  }
  return { query, setQuery, activeIndex, setActiveIndex };
}

/** Keep the active palette option in view as Arrow keys move selection. */
export function useScrollActiveOptionIntoView(open: boolean, activeId: string | undefined) {
  useEffect(() => {
    if (!open || !activeId) return;
    document.getElementById(activeId)?.scrollIntoView({ block: "nearest" });
  }, [open, activeId]);
}

/** Resolve the active option from a clamped index (empty list => no active option). */
export function resolveActivePaletteOption<T>(
  options: readonly T[],
  activeIndex: number,
): { safeIndex: number; active: T | undefined } {
  const safeIndex = options.length === 0 ? 0 : Math.min(activeIndex, options.length - 1);
  return { safeIndex, active: options[safeIndex] };
}

/** Resolve the active palette option and keep it scrolled into view. */
export function useActivePaletteOption<T>(
  open: boolean,
  options: readonly T[],
  activeIndex: number,
  optionId: (item: T) => string,
): { safeIndex: number; active: T | undefined; activeId: string | undefined } {
  const { safeIndex, active } = resolveActivePaletteOption(options, activeIndex);
  const activeId = active === undefined ? undefined : optionId(active);
  useScrollActiveOptionIntoView(open, activeId);
  return { safeIndex, active, activeId };
}

/**
 * Shared shell for a command-palette-style modal: query/active state, refs,
 * focus trap, scroll lock, and input focus. Callers own option resolution and
 * rendering so each palette keeps its own markup/behavior.
 */
export function usePaletteShell(open: boolean, onClose: () => void) {
  const { query, setQuery, activeIndex, setActiveIndex } = usePaletteResetState(open);
  const panelRef = useRef<HTMLDialogElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useFocusTrap(panelRef, open, onClose, false);
  useScrollLock(open);
  usePaletteInputFocus(open, inputRef);

  return { query, setQuery, activeIndex, setActiveIndex, panelRef, inputRef };
}
