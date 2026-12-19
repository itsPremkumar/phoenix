import * as React from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { cn } from "@/lib/utils";
import { useFocusTrap, useScrollLock } from "@/lib/a11y";
import { Button } from "../Button";

export type DialogSize = "sm" | "md" | "lg";

export interface DialogProps {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  children: React.ReactNode;
  footer?: React.ReactNode;
  size?: DialogSize;
}

const SIZE: Record<DialogSize, string> = {
  sm: "max-w-sm",
  md: "max-w-lg",
  lg: "max-w-2xl",
};

/**
 * A centred modal dialog.
 *
 * Escape, Tab cycling and focus restore are delegated to the shared
 * `useFocusTrap` hook - it already owns that behaviour for every overlay in the
 * app, and a second Escape listener here would close twice. Body scroll is
 * locked for the same reason a modal must: the page behind it is inert.
 *
 * The panel is capped at the viewport height so the body can actually scroll;
 * without the cap the centred panel grows to content height, `overflow-y-auto`
 * never engages, and long content is clipped behind the locked page.
 *
 * Backdrop dismissal requires both the press and the click to land on the
 * backdrop. A drag that starts inside the panel and releases outside dispatches
 * its click on the nearest common ancestor - the backdrop container - so a
 * click-only check would close the dialog while the user is selecting text.
 */
export function Dialog({
  open,
  onClose,
  title,
  description,
  children,
  footer,
  size = "md",
}: DialogProps): React.ReactElement | null {
  const panelRef = React.useRef<HTMLDialogElement>(null);
  const pressedOnBackdrop = React.useRef(false);
  const titleId = React.useId();
  const descriptionId = React.useId();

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
      data-slot="dialog"
      className="fixed inset-0 z-50 flex items-center justify-center bg-agent-surface-canvas/80 p-4 backdrop-blur-sm animate-in fade-in"
    >
      {/* The backdrop is a real button: a click target with a name instead of
          handlers on a static div. It is not a tab stop; Escape and the close
          button are the keyboard paths. */}
      <button
        type="button"
        aria-label="Close dialog"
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
        aria-describedby={description ? descriptionId : undefined}
        tabIndex={-1}
        className={cn(
          "relative m-0 flex max-h-full w-full flex-col overflow-hidden rounded-2xl border border-agent-line-subtle bg-agent-surface-panel p-0 text-agent-ink-primary elev-3 animate-in fade-in zoom-in-95 focus:outline-none",
          SIZE[size],
        )}
      >
        <header className="flex shrink-0 items-start justify-between gap-3 border-b border-agent-line-subtle px-5 py-4">
          <div className="min-w-0 flex-1">
            <h2 id={titleId} className="text-base font-semibold text-agent-ink-primary">
              {title}
            </h2>
            {description ? (
              <p id={descriptionId} className="mt-1 text-sm text-agent-ink-secondary">
                {description}
              </p>
            ) : null}
          </div>
          <Button
            variant="ghost"
            size="icon"
            onClick={onClose}
            aria-label="Close dialog"
            className="-mr-2 -mt-1 shrink-0"
          >
            <X aria-hidden="true" className="size-4" />
          </Button>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">{children}</div>

        {footer ? (
          <footer className="flex shrink-0 items-center justify-end gap-2 border-t border-agent-line-subtle px-5 py-4">
            {footer}
          </footer>
        ) : null}
      </dialog>
    </div>,
    document.body,
  );
}
