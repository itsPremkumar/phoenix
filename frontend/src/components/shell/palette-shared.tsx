"use client";

import { useEffect, useRef, type RefObject } from "react";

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
