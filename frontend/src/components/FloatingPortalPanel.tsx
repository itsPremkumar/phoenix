"use client";

import type { CSSProperties, ReactNode, RefObject } from "react";
import { createPortal } from "react-dom";
import type { FloatingMenuPanel as FloatingMenuPanelRect } from "@/lib/use-floating-menu";

interface FloatingPortalPanelProps {
  /** Whether the panel is open (mounted). */
  open: boolean;
  /** The measured panel rect from useFloatingMenu. */
  panel: FloatingMenuPanelRect | null;
  /** Ref attached to the panel element. */
  panelRef: RefObject<HTMLElement | null>;
  id?: string | undefined;
  ariaLabel: string;
  width: number;
  className: string;
  children: ReactNode;
  /** Render as a div with a menu role instead of a dialog. */
  role?: "menu";
}

/**
 * Shared portalled floating-panel shell.
 *
 * Portalled menus in the composer/header share the same structure: render
 * nothing when closed, otherwise portal a fixed-position panel to
 * document.body placed at the rect measured by useFloatingMenu. Keeping
 * that boilerplate here means the menus only own their content.
 */
export function FloatingPortalPanel({
  open,
  panel,
  panelRef,
  id,
  ariaLabel,
  width,
  className,
  children,
  role,
}: FloatingPortalPanelProps) {
  if (!open) return null;

  const style: CSSProperties = {
    position: "fixed",
    top: panel?.top ?? 0,
    left: panel?.left ?? 0,
    width,
    maxHeight: panel?.maxHeight ?? undefined,
    visibility: panel ? undefined : "hidden",
  };

  if (role === "menu") {
    return createPortal(
      <div
        ref={panelRef as RefObject<HTMLDivElement | null>}
        role="menu"
        id={id}
        aria-label={ariaLabel}
        style={style}
        className={className}
      >
        {children}
      </div>,
      document.body,
    );
  }

  return createPortal(
    <dialog
      open
      ref={panelRef as RefObject<HTMLDialogElement | null>}
      id={id}
      aria-label={ariaLabel}
      style={style}
      className={className}
    >
      {children}
    </dialog>,
    document.body,
  );
}

