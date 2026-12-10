"use client";

import { useCallback, useEffect, useState, type ReactElement } from "react";
import { CommandPalette } from "./CommandPalette";
import { hasOpenOverlay } from "@/lib/a11y";
import type { WorkspaceView } from "@/lib/workspace-view";

export interface CommandPaletteHostProps {
  onOpenView: (view: WorkspaceView) => void;
}

/** A text field, a select or a rich editor owns its keys; the host stays out. */
function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT" ||
    target.isContentEditable
  );
}

/**
 * Owns the Cmd/Ctrl+K shortcut and the palette's open state.
 *
 * The listener sits on `window` so the shortcut works from every view, but it
 * intercepts only the exact chord - no Shift/Alt modifiers - and never while
 * focus is in an input, textarea, select or contenteditable region, so the
 * composer and the terminal keep their own keys. Once the palette is open its
 * own handler owns Cmd/Ctrl+K as a toggle.
 */
export function CommandPaletteHost({
  onOpenView,
}: CommandPaletteHostProps): ReactElement {
  const [open, setOpen] = useState(false);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      // Holding the chord fires keydown again and again; toggling on each one
      // would flicker the palette open and shut. Only a fresh press counts.
      if (event.repeat) return;
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey) return;
      if (event.key.toLowerCase() !== "k") return;
      if (isEditableTarget(event.target)) return;
      // A sheet, dialog or the roster overlay is already trapping focus:
      // stacking the palette on it would give two Tab handlers, two Escape
      // handlers and two scroll locks. The palette's own handler covers the
      // chord while the palette itself is open.
      if (hasOpenOverlay()) return;
      event.preventDefault();
      setOpen((current) => !current);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const openView = useCallback(
    (view: WorkspaceView) => {
      onOpenView(view);
      setOpen(false);
    },
    [onOpenView],
  );

  return <CommandPalette open={open} onOpenChange={setOpen} onOpenView={openView} />;
}
