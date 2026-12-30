"use client";

import type React from "react";
import type { RefObject } from "react";
import { createPortal } from "react-dom";
import type { FloatingMenuPanel } from "@/lib/use-floating-menu";

interface FloatingMenuDialogProps {
  panel: FloatingMenuPanel | null;
  panelRef: RefObject<HTMLDialogElement | null>;
  width: number;
  label: string;
  children: React.ReactNode;
}

/** A chat-shell picker panel placed and bounded against the viewport. */
export function FloatingMenuDialog({
  panel,
  panelRef,
  width,
  label,
  children,
}: FloatingMenuDialogProps) {
  return createPortal(
    <dialog
      open
      ref={panelRef}
      aria-label={label}
      style={{
        position: "fixed",
        top: panel?.top ?? 0,
        left: panel?.left ?? 0,
        width: `min(${width}px, calc(100vw - 1rem))`,
        maxHeight: panel?.maxHeight,
        visibility: panel ? undefined : "hidden",
      }}
      className="z-[100] overflow-y-auto overscroll-contain rounded-2xl border border-border bg-card elev-3 p-2 focus:outline-none animate-in fade-in zoom-in-95 dur-fast divide-y divide-border/40 m-0 max-h-none max-w-none text-inherit"
    >
      {children}
    </dialog>,
    document.body,
  );
}
