import { type RefObject, useEffect, useRef, useState } from "react";
import { useFloatingMenu } from "@/lib/use-floating-menu";

/** Shared class tokens for the composer's portalled menus. */
export const MENU_WRAPPER_CLASS = "relative inline-flex";

/** Wrapper className for a portalled composer menu (base + optional caller class). */
export function menuWrapperClassName(extra?: string): string {
  return extra ? `${MENU_WRAPPER_CLASS} ${extra}` : MENU_WRAPPER_CLASS;
}

export const MENU_ACTION_BUTTON_CLASS =
  "w-full inline-flex items-center justify-center gap-1.5 rounded-lg border border-border/70 bg-muted/40 px-2 py-1.5 text-[11px] font-medium text-foreground hover:bg-muted/70 transition-colors disabled:opacity-50";

/**
 * Shared base for the portalled panel's className. Callers append the padding
 * they need (e.g. `p-2.5` or `p-3`) so the visual density stays per-menu while
 * the rest of the chrome stays identical.
 */
export const MENU_PANEL_BASE_CLASS =
  "z-[100] overflow-y-auto overscroll-contain rounded-2xl border border-border/80 bg-card elev-3 space-y-2 focus:outline-none animate-in fade-in zoom-in-95 dur-fast m-0 max-h-none max-w-none text-inherit";

/** Empty-state block used inside portalled composer menus. */
export const MENU_EMPTY_CLASS =
  "rounded-lg border border-border/50 px-2 py-3 text-[11px] text-muted-foreground";

/**
 * Common trigger attributes for a portalled composer menu. Spreading this keeps
 * the toggle/ARIA wiring identical across menus; callers supply their own
 * className, title, label and content.
 */
export function menuTriggerA11yProps(opts: { open: boolean; menuId: string; toggle: () => void }) {
  return {
    type: "button" as const,
    onClick: opts.toggle,
    "aria-expanded": opts.open,
    "aria-haspopup": "true" as const,
    "aria-controls": opts.open ? opts.menuId : undefined,
  };
}

/** Chevron rotation shared by menu triggers; callers may prepend extra classes. */
export function menuChevronClass(open: boolean, extra = "size-3"): string {
  return `${extra} transition-transform dur-fast ${open ? "rotate-180" : ""}`;
}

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
  const toggle = () => (open ? close() : setOpen(true));
  return { open, setOpen, triggerRef, panelRef, panel, close, toggle };
}

/**
 * Close an inline menu when the user presses Escape or points outside its
 * container. Escape is stopped so a global key handler cannot also react to the
 * same press. No-op while closed.
 */
export function useDismissMenu(
  open: boolean,
  containerRef: RefObject<HTMLElement | null>,
  onClose: () => void,
): void {
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useEffect(() => {
    if (!open) return;
    const close = () => onCloseRef.current();
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (
        containerRef.current &&
        target instanceof Node &&
        !containerRef.current.contains(target)
      ) {
        close();
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      close();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open, containerRef]);
}
