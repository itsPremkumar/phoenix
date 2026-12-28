import { useRef, useState } from "react";
import { useFloatingMenu } from "@/lib/use-floating-menu";

/** Shared class tokens for the composer's portalled menus. */
export const MENU_WRAPPER_CLASS = "relative inline-flex";

export const MENU_ACTION_BUTTON_CLASS =
  "w-full inline-flex items-center justify-center gap-1.5 rounded-lg border border-border/70 bg-muted/40 px-2 py-1.5 text-[11px] font-medium text-foreground hover:bg-muted/70 transition-colors disabled:opacity-50";

/**
 * Shared shell for a portalled composer menu: owns the open state, trigger and
 * panel refs, and wires {@link useFloatingMenu} with the options every composer
 * menu uses (focus the trigger on open, return focus on Escape).
 */
export function useFloatingMenuShell(panelWidth: number) {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLElement | null>(null);
  const { panel, close } = useFloatingMenu(triggerRef, panelRef, {
    open,
    setOpen,
    panelWidth,
    focusTriggerOnOpen: true,
    focusTriggerOnEscape: true,
  });
  return { open, setOpen, triggerRef, panelRef, panel, close };
}
