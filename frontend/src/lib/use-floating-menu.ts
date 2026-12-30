import type { Dispatch, RefObject, SetStateAction } from "react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { isEditableTarget } from "./a11y";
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
 * Focus is part of the shared behaviour now. A portalled panel is at the end
 * of `body`, so leaving focus on the trigger means Tab walks the rest of the
 * app while the menu the user just opened is unreachable without a mouse.
 * Opening therefore moves focus into the panel (`data-autofocus`, else the
 * first keyboard stop, else the panel itself) and Escape returns it to the
 * trigger. Arrow/Home/End rove between the panel's stops, except while the
 * caret is in a text field, where the arrows belong to editing. The
 * `focusTriggerOnOpen`/`focusTriggerOnEscape` options predate that rule: the
 * former applies only when no panel is mounted, and Escape always restores
 * the trigger, so the latter is kept for callers but changes nothing.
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
  /** Focus the trigger whenever the menu opens and no panel is mounted. */
  focusTriggerOnOpen?: boolean;
  /**
   * Return focus to the trigger after an Escape close. Retained for callers
   * that still pass it; Escape now always restores the trigger, because a
   * keyboard dismissal that leaves focus on `body` strands the operator.
   */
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

/**
 * The subset of a focusable DOM element these helpers read.
 *
 * Structural on purpose: the hook runs against real elements, while the unit
 * suite (no DOM) drives the same helpers with plain objects.
 */
export interface FloatingMenuFocusable {
  focus(): void;
  /** A negative tab index is not a keyboard stop; absent reads as 0. */
  tabIndex?: number;
}

/** The subset of a panel element the focus helpers need. */
export interface FloatingMenuPanelNode {
  tabIndex: number;
  hasAttribute(name: string): boolean;
  setAttribute(name: string, value: string): void;
  focus(): void;
  querySelector(selector: string): FloatingMenuFocusable | null;
  querySelectorAll(selector: string): ArrayLike<FloatingMenuFocusable>;
}

/**
 * What counts as a keyboard stop inside a floating panel.
 *
 * Deliberately the same vocabulary the focus trap in `a11y.ts` uses, but kept
 * local: that selector is private to the trap, and this hook has to filter on
 * `tabIndex` only (it may run before layout, where the trap's visibility
 * checks have nothing to measure).
 */
export const FLOATING_MENU_FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "details > summary",
  "[tabindex]:not([tabindex='-1'])",
  "[contenteditable='true']",
].join(",");

/** Every keyboard stop inside `panel`, in document order. */
export function focusableStopsIn(panel: FloatingMenuPanelNode | null): FloatingMenuFocusable[] {
  if (!panel) return [];
  return Array.from(panel.querySelectorAll(FLOATING_MENU_FOCUSABLE_SELECTOR)).filter(
    (stop) => (stop.tabIndex ?? 0) >= 0,
  );
}

/**
 * Move focus into an opened panel: the element marked `data-autofocus` when
 * there is one, else the first keyboard stop, else the panel itself (given
 * `tabindex="-1"` so a plain `div` can actually receive focus). Returns
 * whether something was focused.
 */
export function focusPanelOnOpen(panel: FloatingMenuPanelNode | null): boolean {
  if (!panel) return false;
  const target = panel.querySelector("[data-autofocus]") ?? focusableStopsIn(panel)[0];
  if (target) {
    target.focus();
    return true;
  }
  if (!panel.hasAttribute("tabindex")) panel.setAttribute("tabindex", "-1");
  panel.focus();
  return true;
}

/**
 * The stop an arrow/Home/End press moves to, or `null` when the key is not a
 * roving key (or there is nothing to move to).
 *
 * `current` is the focused stop's index, or -1 when focus sits on the panel
 * itself (`ArrowDown` then enters the list at its first stop, `ArrowUp` at its
 * last). Down/Up wrap at the ends, so the whole panel stays reachable from
 * either direction.
 */
export function rovingKeyIndex(key: string, current: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case "ArrowDown":
      return current < 0 ? 0 : (current + 1) % count;
    case "ArrowUp":
      return current < 0 ? count - 1 : (current - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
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

  // Whether focus has already been moved into the panel for the current open.
  const panelFocusHandled = useRef(false);

  // The pending coalesced re-placement, so it can be cancelled on close.
  const placeFrameRef = useRef(0);

  const dismiss = useCallback(() => {
    optionsRef.current.setOpen(false);
    setPanel(null);
  }, []);

  /**
   * Close from a menu action. When the panel owned focus (an item was
   * activated), focus returns to the trigger rather than falling to `body`
   * with the unmounted panel. An outside click uses `dismiss` instead: the
   * user chose where to go, and stealing focus back would fight that.
   */
  const close = useCallback(() => {
    const panelHadFocus = panelRef.current?.contains(document.activeElement) ?? false;
    dismiss();
    if (panelHadFocus) triggerRef.current?.focus();
  }, [dismiss, panelRef, triggerRef]);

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

  /**
   * Re-place on the next frame, at most once per frame.
   *
   * `placePanel` reads layout (`getBoundingClientRect`, `scrollHeight`), and
   * resize/scroll arrive in bursts - running the measurement per event would
   * force a reflow per event for a position the display shows once per frame.
   * The immediate `placePanel` stays for the open/re-measure layout effect,
   * which must land before paint.
   */
  const schedulePlacePanel = useCallback(() => {
    if (placeFrameRef.current) return;
    placeFrameRef.current = requestAnimationFrame(() => {
      placeFrameRef.current = 0;
      placePanel();
    });
  }, [placePanel]);

  const placementEnabled = options.panelWidth !== undefined;

  // Focus the trigger on open only when no panel is mounted: with a panel,
  // the focus effect below moves focus into it, and the trigger effect would
  // otherwise steal it back (both run in the same commit, in declaration
  // order).
  useEffect(() => {
    if (!options.focusTriggerOnOpen || !options.open) return;
    if (panelRef.current) return;
    triggerRef.current?.focus();
  }, [options.open, options.focusTriggerOnOpen, triggerRef, panelRef]);

  // Move focus into the panel once per open, and only once it is visible: a
  // portalled panel renders `visibility: hidden` until the placed `panel`
  // lands, and a hidden element cannot take focus. The once-per-open guard
  // matters because `panel` is re-measured while open (the nav re-places on
  // every query keystroke); re-focusing then would yank the caret out of the
  // field the user is typing in.
  useEffect(() => {
    if (!options.open) {
      panelFocusHandled.current = false;
      return;
    }
    if (panelFocusHandled.current) return;
    if (placementEnabled && !panel) return;
    panelFocusHandled.current = focusPanelOnOpen(panelRef.current);
  }, [options.open, placementEnabled, panel, panelRef]);

  // Arrow/Home/End roving between the panel's stops. Listener on the panel,
  // not the document: keys pressed in the composer or page behind the menu are
  // none of this hook's business. Text fields keep their arrows for the caret.
  useEffect(() => {
    if (!options.open) return undefined;
    const panelNode = panelRef.current;
    if (!panelNode) return undefined;
    function handleRovingKeyDown(event: KeyboardEvent) {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return;
      if (isEditableTarget(event.target)) return;
      const stops = focusableStopsIn(panelRef.current);
      const active = document.activeElement;
      const current = active instanceof HTMLElement ? stops.indexOf(active) : -1;
      const next = rovingKeyIndex(event.key, current, stops.length);
      if (next === null) return;
      event.preventDefault();
      stops[next]?.focus();
    }
    panelNode.addEventListener("keydown", handleRovingKeyDown);
    return () => panelNode.removeEventListener("keydown", handleRovingKeyDown);
  }, [options.open, panelRef]);

  // Measure on open and whenever the caller says the content changed height.
  useIsomorphicLayoutEffect(() => {
    if (options.open && options.panelWidth !== undefined) placePanel();
    // `remeasureDeps` is spread element-wise: the caller's array literal is
    // a fresh identity every render, and what must compare is its contents.
  }, [options.open, options.panelWidth, placePanel, ...(options.remeasureDeps ?? [])]);

  useIsomorphicLayoutEffect(() => {
    if (!options.open) return;

    function handleClickOutside(event: MouseEvent) {
      if (!isOutsideFloatingMenu(event.target as Node | null, triggerRef.current, panelRef.current))
        return;
      const current = optionsRef.current;
      // Dismissal never touches focus: the click itself decides where focus
      // goes next.
      if (current.onClose) current.onClose();
      else dismiss();
    }
    function handleKeyDown(event: KeyboardEvent) {
      const current = optionsRef.current;
      if (decideFloatingMenuEscape(event.key, current.onEscape) !== "close") return;
      if (current.onClose) current.onClose();
      else close();
      // A keyboard dismissal always hands focus back to the trigger, whether
      // the close went through the hook or the caller's `onClose`.
      triggerRef.current?.focus();
    }
    document.addEventListener("mousedown", handleClickOutside);
    document.addEventListener("keydown", handleKeyDown);
    if (placementEnabled) {
      // Neither handler calls preventDefault, so both are passive: they must
      // never sit on the scrolling critical path. Scroll stays in capture
      // phase so scrolling an ancestor container still repositions the panel.
      window.addEventListener("resize", schedulePlacePanel, { passive: true });
      window.addEventListener("scroll", schedulePlacePanel, { passive: true, capture: true });
    }
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
      document.removeEventListener("keydown", handleKeyDown);
      if (placementEnabled) {
        if (placeFrameRef.current) {
          cancelAnimationFrame(placeFrameRef.current);
          placeFrameRef.current = 0;
        }
        window.removeEventListener("resize", schedulePlacePanel);
        // Removal matches the capture flag - the only option that is part of
        // listener identity. `passive` is not read back on removal.
        window.removeEventListener("scroll", schedulePlacePanel, true);
      }
    };
  }, [options.open, placementEnabled, schedulePlacePanel, close, dismiss, triggerRef, panelRef]);

  return { panel, placePanel, close };
}
