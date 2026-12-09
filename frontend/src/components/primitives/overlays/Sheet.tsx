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
 * Escape, Tab cycling and focus restore, `useScrollLock` freezes the page
 * behind the panel, and the backdrop click closes only when the click target is
 * the backdrop container itself - never a click inside the panel.
 */
export function Sheet({
  open,
  onClose,
  side = "right",
  title,
  children,
  footer,
}: SheetProps): React.ReactElement | null {
  const panelRef = React.useRef<HTMLDivElement>(null);
  const titleId = React.useId();

  useFocusTrap(panelRef, open, onClose);
  useScrollLock(open);

  if (!open) return null;

  const closeFromBackdrop = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.target === e.currentTarget) onClose();
  };

  return createPortal(
    <div
      data-slot="sheet"
      data-side={side}
      onClick={closeFromBackdrop}
      className="fixed inset-0 z-50 flex bg-agent-surface-canvas/80 backdrop-blur-sm animate-in fade-in"
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className={cn(
          "relative z-10 flex h-full w-full max-w-md flex-col border-agent-line-subtle bg-agent-surface-panel text-agent-ink-primary elev-3 focus:outline-none",
          side === "right" ? "ml-auto border-l animate-in slide-in-from-right" : "mr-auto border-r animate-in slide-in-from-left",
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
      </div>
    </div>,
    document.body,
  );
}
