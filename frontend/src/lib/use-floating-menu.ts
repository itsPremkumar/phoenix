import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { placeFloatingPanel } from "./workspace-menu-geometry";

/**
 * The one behaviour every floating menu in the app shares.
 *
 * Eight menus used to carry a private copy of this wiring: measure the
 * trigger, place the panel against the viewport, re-place it when the window
 * moves, dismiss on an outside `mousedown`, dismiss on Escape. The geometry
 * was already shared (`placeFloatingPanel`); the behaviour was copied five
 * times verbatim for the portalled panels and a sixth time, minus the
 * placement, for the in-place chat-shell dropdowns. Copies drift — one menu
 * fixes its stale closure, the other four keep the bug — so the behaviour
 * lives here and the menus keep only what is actually theirs: their trigger
 * and panel markup, their open state, and the per-menu variations expressed
 * as options below.
 *
 * The semantics every caller gets, and which the copies already agreed on:
 *
 * - **Outside `mousedown` closes.** The check tests *both* refs, because a
 *   portalled panel is not a descendant of its trigger — checking the
 *   trigger alone would close the menu on the panel's own first click. The
 *   in-place menus pass their single root as both refs, which is the same
 *   boundary stated once.
 * - **Escape closes**, unless `onEscape` intercepts that press (see
 *   `decideFloatingMenuEscape`).
 * - **Resize and scroll reposition; they never close.** Scroll is captured
 *   phase, so scrolling an ancestor container keeps the panel under its
 *   trigger. A menu that closed on scroll would vanish the moment the
 *   operator scrolled the page it floats over.
 * - **Placement is measured in a layout effect**, before paint, so the panel
 *   is never seen at the top-left corner; it renders `visibility: hidden`
 *   until `panel` lands, exactly as the inline copies did.
 *
 * `panelWidth` is the line between the two families. Supply it (the
 * portalled menus, pinned to their panel's rendered width) and the hook
 * places and re-places. Omit it (the in-place `absolute` dropdowns) and the
 * hook is dismissal-only: no placement, no resize/scroll listeners, because
 * an in-flow panel follows its trigger by construction.
 *
 * Focus is opt-in per menu, because the copies disagreed and both readings
 * are load-bearing where they stand: the composer menus focus the trigger
 * on open and return focus on Escape; the APEX picker never touches focus;
 * the workspace nav focuses its finder input instead.
 */

export interface FloatingMenuPanel {
  top: number;
  left: number;
  maxHeight: number;
}

export interface UseFloatingMenuOptions {
  open: boolean;
  setOpen: Dispatch<SetStateAction<boolean>>;
  /** Rendered panel width for portalled placement. Omit for in-place menus. */
  panelWidth?: number;
  /**
   * Add the panel's own borders to `scrollHeight` (ceiled) when measuring.
   * Only the APEX picker needs this: its fractional border otherwise left
   * the cap a fraction short and opened the menu with a stray scrollbar.
   */
  includeBorders?: boolean;
  /** Focus the trigger whenever the menu opens. */
  focusTriggerOnOpen?: boolean;
  /** Return focus to the trigger after an Escape close. */
  focusTriggerOnEscape?: boolean;
  /**
   * Handle this Escape press yourself; return `true` to suppress the close.
   * The workspace nav uses it to clear its finder query (and focus the
   * finder) on the first press instead of discarding a half-typed search.
   */
  onEscape?: () => boolean;
  /**
   * Replace the default close for outside-click/Escape dismissal. The
   * returned `close` still does the default pair (`setOpen(false)` plus
   * clearing the placed panel) for the caller's own actions; this exists
   * for menus whose dismissal must *not* run their full close — the nav's
   * outside click historically left its query and panel state untouched,
   * and only its own toggle/select paths clear them.
   */
  onClose?: () => void;
  /**
   * Extra values that should trigger a re-measure while open, for menus
   * whose content height changes under them (a refused APEX write appends
   * a reason; the nav's filtered list shrinks as the query narrows).
   * Compared element-wise, like any dependency array.
   */
  remeasureDeps?: readonly unknown[];
}

/** Anything with a DOM `contains` — an element, in practice. */
export interface FloatingMenuNode {
  contains(target: Node | null): boolean;
}

/**
 * Is this event target outside both the trigger and the panel?
 *
 * A missing node contributes nothing (`?.contains` semantics, as in the
 * inline checks this replaces): the click is inside only if some mounted
 * ref actually contains it.
 */
export function isOutsideFloatingMenu(
  target: Node | null,
  triggerNode: FloatingMenuNode | null | undefined,
  panelNode: FloatingMenuNode | null | undefined,
): boolean {
  return !(triggerNode?.contains(target) || panelNode?.contains(target));
}

export type FloatingMenuEscapeDecision = "ignore" | "intercepted" | "close";

/**
 * What an Escape press should do. Non-Escape keys are ignored without ever
 * consulting the interceptor, so a menu's intercept handling (clearing a
 * search query) runs on Escape and nowhere else.
 */
export function decideFloatingMenuEscape(
  key: string,
  intercept?: () => boolean,
): FloatingMenuEscapeDecision {
  if (key !== "Escape") return "ignore";
  if (intercept?.()) return "intercepted";
  return "close";
}

export interface FloatingPanelContentMeasurement {
  scrollHeight: number;
  clientHeight: number;
  /** `getBoundingClientRect().height` — the outer box, borders included. */
  rectHeight: number;
}

/**
 * The `naturalHeight` handed to the shared geometry: the content's
 * `scrollHeight`, plus its borders when the caller asks for them. Borders
 * are fractional (`border-border` computes to 0.8px a side) and the geometry
 * floors, so the border-inclusive sum is ceiled — an under-estimate by a
 * fraction of a pixel is still an under-estimate.
 */
export function floatingPanelNaturalHeight(
  content: FloatingPanelContentMeasurement,
  includeBorders = false,
): number {
  if (!includeBorders) return content.scrollHeight;
  return Math.ceil(content.scrollHeight + (content.rectHeight - content.clientHeight));
}

/**
 * `useLayoutEffect` before paint on the client, a no-op effect where there
 * is no layout (server rendering). The portalled menus only mount on the
 * client anyway, but the alias belongs with the behaviour now, not copied
 * into every consumer.
 */
export const useIsomorphicLayoutEffect =
  typeof window === "undefined" ? useEffect : useLayoutEffect;

export function useFloatingMenu(
  triggerRef: RefObject<HTMLElement | null>,
  panelRef: RefObject<HTMLElement | null>,
  options: UseFloatingMenuOptions,
): { panel: FloatingMenuPanel | null; placePanel: () => void; close: () => void } {
  const [panel, setPanel] = useState<FloatingMenuPanel | null>(null);

  // The latest options, read by the long-lived listeners at event time.
  // Keeping them in a ref is what lets one subscription serve every render:
  // an interceptor that reads current state (the nav's query) sees the
  // current value instead of the value from when the menu opened — the
  // stale-closure trap the inline copies had to chase with dependency lists.
  const optionsRef = useRef(options);
  useIsomorphicLayoutEffect(() => {
    optionsRef.current = options;
  });

  const close = useCallback(() => {
    optionsRef.current.setOpen(false);
    setPanel(null);
  }, []);

  const placePanel = useCallback(() => {
    const current = optionsRef.current;
    if (current.panelWidth === undefined) return;
    const trigger = triggerRef.current;
    const content = panelRef.current;
    if (!trigger || !content) return;
    const rect = trigger.getBoundingClientRect();
    const box = placeFloatingPanel({
      trigger: { top: rect.top, bottom: rect.bottom, left: rect.left },
      viewport: { width: window.innerWidth, height: window.innerHeight },
      naturalHeight: floatingPanelNaturalHeight(
        {
          scrollHeight: content.scrollHeight,
          clientHeight: content.clientHeight,
          rectHeight: content.getBoundingClientRect().height,
        },
        current.includeBorders ?? false,
      ),
      panelWidth: current.panelWidth,
    });
    setPanel({ top: box.top, left: box.left, maxHeight: box.maxHeight });
  }, [triggerRef, panelRef]);

  const placementEnabled = options.panelWidth !== undefined;

  // Focus the trigger on open, for the menus that opted in. A plain effect,
  // as in the copies: opening is a user action, not a paint-order concern.
  useEffect(() => {
    if (options.focusTriggerOnOpen && options.open) triggerRef.current?.focus();
  }, [options.open, options.focusTriggerOnOpen, triggerRef]);

  // Measure on open and whenever the caller says the content changed height.
  useIsomorphicLayoutEffect(() => {
    if (options.open && options.panelWidth !== undefined) placePanel();
    // `remeasureDeps` is spread element-wise: the caller's array literal is
    // a fresh identity every render, and what must compare is its contents.
  }, [options.open, options.panelWidth, placePanel, ...(options.remeasureDeps ?? [])]);

  useIsomorphicLayoutEffect(() => {
    if (!options.open) return;

    function handleClickOutside(event: MouseEvent) {
      if (!isOutsideFloatingMenu(event.target as Node | null, triggerRef.current, panelRef.current)) return;
      const current = optionsRef.current;
      if (current.onClose) current.onClose();
      else close();
    }
    function handleKeyDown(event: KeyboardEvent) {
      const current = optionsRef.current;
      if (decideFloatingMenuEscape(event.key, current.onEscape) !== "close") return;
      if (current.onClose) current.onClose();
      else close();
      if (current.focusTriggerOnEscape) triggerRef.current?.focus();
    }
    document.addEventListener("mousedown", handleClickOutside);
    document.addEventListener("keydown", handleKeyDown);
    if (placementEnabled) {
      window.addEventListener("resize", placePanel);
      window.addEventListener("scroll", placePanel, true);
    }
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
      document.removeEventListener("keydown", handleKeyDown);
      if (placementEnabled) {
        window.removeEventListener("resize", placePanel);
        window.removeEventListener("scroll", placePanel, true);
      }
    };
  }, [options.open, placementEnabled, placePanel, close, triggerRef, panelRef]);

  return { panel, placePanel, close };
}
