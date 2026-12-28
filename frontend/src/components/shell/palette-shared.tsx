"use client";

import { useEffect, useRef, useState, type RefObject } from "react";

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
