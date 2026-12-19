import * as React from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { cn } from "@/lib/utils";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";
import { Button } from "../Button";

export type SheetSide = "right" | "left";

export interface SheetProps {
  open: boolean;
  onClose: () => void;
  side?: SheetSide;
  title: string;
  children: React.ReactNode;
  footer?: React.ReactNode;
}

/**
 * An edge-anchored modal panel.
 *
 * Same accessibility contract as `Dialog`: the shared `useFocusTrap` owns
 * Escape, Tab cycling and focus restore, and `useScrollLock` freezes the page
 * behind the panel.
 *
 * Backdrop dismissal requires both the press and the click to land on the
 * backdrop: a drag that starts inside the panel and releases outside dispatches
 * its click on the nearest common ancestor - the backdrop container - and a
 * click-only check would dismiss the sheet mid-selection.
 */
export function Sheet({
  open,
  onClose,
  side = "right",
  title,
  children,
  footer,
}: SheetProps): React.ReactElement | null {
  const panelRef = React.useRef<HTMLDialogElement>(null);
  const pressedOnBackdrop = React.useRef(false);
  const titleId = React.useId();

  useFocusTrap(panelRef, open, onClose);
  useScrollLock(open);

  if (!open) return null;

  const trackPress = (e: React.PointerEvent<HTMLButtonElement>) => {
    pressedOnBackdrop.current = e.target === e.currentTarget;
  };

  const closeFromBackdrop = (e: React.MouseEvent<HTMLButtonElement>) => {
    if (e.target === e.currentTarget && pressedOnBackdrop.current) onClose();
  };

  return createPortal(
    <div
      data-slot="sheet"
      data-side={side}
      className="fixed inset-0 z-50 flex bg-agent-surface-canvas/80 backdrop-blur-sm animate-in fade-in"
    >
      {/* The backdrop is a real button: a click target with a name instead of
          handlers on a static div. It is not a tab stop; Escape and the close
          button are the keyboard paths. */}
      <button
        type="button"
        aria-label="Close sheet"
        tabIndex={-1}
        onPointerDown={trackPress}
        onClick={closeFromBackdrop}
        className="absolute inset-0 cursor-default"
      />
      <dialog
        open
        ref={panelRef}
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className={cn(
          "relative z-10 flex h-full w-full max-w-md flex-col border-agent-line-subtle bg-agent-surface-panel p-0 text-agent-ink-primary elev-3 focus:outline-none",
          side === "right"
            ? "ml-auto mt-0 mb-0 mr-0 border-l border-y-0 border-r-0 animate-in slide-in-from-right"
            : "mr-auto mt-0 mb-0 ml-0 border-r border-y-0 border-l-0 animate-in slide-in-from-left",
        )}
      >
        <header className="flex items-center justify-between gap-3 border-b border-agent-line-subtle px-5 py-4">
          <h2 id={titleId} className="min-w-0 truncate text-base font-semibold text-agent-ink-primary">
            {title}
          </h2>
          <Button
            variant="ghost"
            size="icon"
            onClick={onClose}
            aria-label="Close sheet"
            className="-mr-2 shrink-0"
          >
            <X aria-hidden="true" className="size-4" />
          </Button>
        </header>

        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>

        {footer ? (
          <footer className="border-t border-agent-line-subtle px-5 py-4">{footer}</footer>
        ) : null}
      </dialog>
    </div>,
    document.body,
  );
}
