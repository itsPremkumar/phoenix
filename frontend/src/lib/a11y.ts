"use client";

import { useCallback, useEffect, useRef } from "react";

/**
 * Shared modal accessibility behaviour.
 *
 * ## Why this exists
 *
 * Five overlays in this app declare `role="dialog" aria-modal="true"`:
 * `ui.tsx` `Modal`, `KanbanSection`'s task editor, `FilesSection`'s preview,
 * `chat-shell/NewProjectDialog`, and `bots/BotDetailPanel`. Every one of them
 * shipped the *attributes* without the *behaviour* — there was no focus trap,
 * no Escape handler, and no focus restore. `aria-modal="true"` is a promise to
 * assistive tech that the rest of the page is inert. An overlay that does not
 * keep that promise is worse than one that never claimed it: a screen-reader
 * user trusts the flag, stops navigating the page behind, and then has Tab
 * silently walking them into controls they cannot see.
 *
 * `OmnisearchModal` was the only overlay that did this correctly. Rather than
 * copy its logic a fifth time, it is generalised here into the two hooks below
 * and the modal call sites were reduced to passing a ref.
 *
 * ## What the hooks guarantee
 *
 * - Focus moves **into** the overlay on open: `[data-autofocus]`, else the
 *   first form field, else the panel itself.
 * - Tab and Shift+Tab **cycle** inside the overlay, wrapping at both ends.
 * - Escape closes it.
 * - Focus returns to the element that opened it on close.
 *
 * Background scrolling is locked too, because `Modal` and `BotDetailPanel`
 * are `fixed inset-0` and a scrolling `<body>` behind them produces the
 * "page slides under the drawer" artefact on desktop.
 */

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "details > summary",
  "[tabindex]:not([tabindex='-1'])",
  "[contenteditable='true']",
].join(",");

/**
 * Ownership order for nested overlays.
 *
 * One overlay was assumed at a time, but a dialog can open over a sheet (the
 * delete confirmation over the roster, the workspace sheet over the inspector)
 * and the Ctrl+K palette can open over anything. Every active overlay used to
 * install its own window listeners and its own body lock, so two open overlays
 * meant two Tab handlers fighting over `document.activeElement`, Escape running
 * both close callbacks, and the inner lock's cleanup restoring `overflow` while
 * the outer overlay was still open (or the reverse, leaving `body` locked
 * forever).
 *
 * This registry makes "who owns the keyboard and the page" explicit: overlays
 * enter in open order, only the topmost token answers Tab/Escape, and the body
 * lock is reference-counted so it is released exactly when the last overlay
 * closes.
 */
export interface OverlayOwnership {
  /** Register an overlay and receive the token that identifies it. */
  enter(): symbol;
  /** Release a token. An unknown or already-released token is a no-op. */
  leave(token: symbol): void;
  /** Whether `token` is the most recently entered overlay still open. */
  isTop(token: symbol): boolean;
  /** How many overlays are open right now. */
  readonly depth: number;
}

/**
 * A fresh ownership stack.
 *
 * Exported so the stacking contract (topmost wins, releasing the top hands
 * ownership back, releasing twice cannot pop someone else) is testable as a
 * pure value instead of through a browser.
 */
export function createOverlayOwnership(): OverlayOwnership {
  const tokens: symbol[] = [];
  return {
    enter(): symbol {
      const token = Symbol("overlay");
      tokens.push(token);
      return token;
    },
    leave(token: symbol): void {
      const index = tokens.indexOf(token);
      if (index !== -1) tokens.splice(index, 1);
    },
    isTop(token: symbol): boolean {
      return tokens[tokens.length - 1] === token;
    },
    get depth(): number {
      return tokens.length;
    },
  };
}

/** The stack of overlays that are currently trapping focus. */
const trapOwnership = createOverlayOwnership();

/**
 * Whether a focus-trapped overlay is open.
 *
 * Global shortcuts consult this so a chord pressed behind a modal cannot
 * mount a second one on top of it.
 */
export function hasOpenOverlay(): boolean {
  return trapOwnership.depth > 0;
}

/**
 * Whether `target` is a text field, a select or a rich editor.
 *
 * A global shortcut that fires while the operator is typing steals a key from
 * the draft, so every window-level listener checks this first. One definition
 * so the command palette and the chat shell cannot disagree about what counts
 * as "the user is typing".
 */
export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT" ||
    target.isContentEditable
  );
}

/**
 * Every element inside `container` that a keyboard user could reach, in DOM
 * order. Elements that are *visually* hidden are filtered out: an offscreen
 * `opacity-0` control would otherwise become a focus stop the user cannot see
 * or hit, which is the same class of bug as hiding a control behind `hover`.
 */
function focusableStops(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  return Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((el) => {
    if (el.hasAttribute("disabled")) return false;
    if (el.getAttribute("aria-hidden") === "true") return false;
    // `offsetParent` is null for `display:none`, but a fixed-position element
    // reports null too — so fall back to the rect for the `fixed` case.
    const isHidden =
      el.offsetParent === null &&
      getComputedStyle(el).position !== "fixed" &&
      el.getClientRects().length === 0;
    return !isHidden;
  });
}

/** The tags that count as a form field when an overlay opens. */
const AUTOFOCUS_FIELD_TAGS = new Set(["INPUT", "TEXTAREA", "SELECT"]);

/**
 * Which element should receive focus when an overlay opens.
 *
 * Priority: an explicit `data-autofocus` marker, then the first form field,
 * then the panel. The first focusable element used to win, and in a modal that
 * is almost always the header Close button: focus landed on ✕, so typing went
 * nowhere and Enter dismissed the dialog the operator had just opened. The
 * panel is the last resort because it can always be made focusable
 * (`tabindex="-1"`) and, once focused, the trap's Tab handling enters the
 * content from either end.
 *
 * Structural over DOM types (`{ tagName }`) so the priority is unit-testable
 * without a browser; an `HTMLElement` satisfies it.
 */
export function pickAutofocusTarget<T extends { tagName: string }>(
  marked: T | null,
  stops: readonly T[],
  panel: T,
): T {
  if (marked) return marked;
  return stops.find((stop) => AUTOFOCUS_FIELD_TAGS.has(stop.tagName)) ?? panel;
}

/**
 * Traps focus inside `ref` while `active`, restores focus on close, and
 * optionally runs `onEscape`.
 *
 * @param ref       the overlay panel (not the backdrop) — the panel is what
 *                  holds the focusable content.
 * @param active    usually `isOpen`; pass `false` to release the trap.
 * @param onEscape  called on Escape. Defaults to nothing so a caller that
 *                  wants Escape to be inert must say so explicitly rather than
 *                  the reverse.
 * @param autoFocus when true, focus moves into the overlay on open (see
 *                  {@link pickAutofocusTarget}). Default true. Pass false for
 *                  overlays that manage focus themselves (the omnisearch
 *                  palette focuses its input).
 */
export function useFocusTrap(
  ref: React.RefObject<HTMLElement | null>,
  active: boolean,
  onEscape?: () => void,
  autoFocus = true,
) {
  const escapeRef = useRef(onEscape);
  // Latest-callback ref kept current after commit, never mutated during render.
  useEffect(() => {
    escapeRef.current = onEscape;
  });

  useEffect(() => {
    if (!active) return;
    const panel = ref.current;
    if (!panel) return;
    // Entering the ownership stack is what makes a second overlay safe: the
    // newest trap owns the keys, and the one below resumes when it closes.
    const token = trapOwnership.enter();

    const previouslyFocused =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;

    let rafId = 0;
    if (autoFocus) {
      // Defer by a frame: on the first paint after mount the panel may not have
      // been laid out yet, and `.focus()` on a zero-size box is a no-op.
      rafId = requestAnimationFrame(() => {
        // A second overlay may have opened in that frame; it owns focus then.
        if (!trapOwnership.isTop(token)) return;
        const target = pickAutofocusTarget(
          panel.querySelector<HTMLElement>("[data-autofocus]"),
          focusableStops(panel),
          panel,
        );
        // A panel is not focusable by default; the fallback target must be.
        if (target === panel && !panel.hasAttribute("tabindex")) {
          panel.setAttribute("tabindex", "-1");
        }
        target.focus();
      });
    }

    const handleKeyDown = (e: KeyboardEvent) => {
      // Both traps listen on `window`. Without this guard the lower one would
      // also cycle Tab and close on Escape, so one keypress would act twice.
      if (!trapOwnership.isTop(token)) return;
      if (e.key === "Escape") {
        if (escapeRef.current) {
          e.stopPropagation();
          escapeRef.current();
        }
        return;
      }
      if (e.key !== "Tab") return;

      const stops = focusableStops(panel);
      if (stops.length === 0) {
        // Nothing to move to. Keep focus on the panel so it does not fall
        // through to the page behind.
        e.preventDefault();
        panel.focus();
        return;
      }
      const first = stops[0];
      const last = stops[stops.length - 1];
      if (!first || !last) return;
      const active = document.activeElement;
      if (!e.shiftKey && (active === last || !stops.includes(active as HTMLElement))) {
        e.preventDefault();
        first.focus();
      } else if (e.shiftKey && (active === first || !stops.includes(active as HTMLElement))) {
        e.preventDefault();
        last.focus();
      }
    };

    // Listen on `window`, not the panel: Escape should work even when focus has
    // escaped the overlay (which is exactly the bug this hook exists to fix).
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      if (rafId) cancelAnimationFrame(rafId);
      window.removeEventListener("keydown", handleKeyDown);
      // Only the overlay that owned the keyboard hands focus back. If a lower
      // overlay closes while a higher one is still open, restoring here would
      // yank focus out of the overlay the user is actually in.
      const ownedFocus = trapOwnership.isTop(token);
      trapOwnership.leave(token);
      if (ownedFocus && previouslyFocused && document.contains(previouslyFocused)) {
        previouslyFocused.focus();
      }
    };
  }, [ref, active, autoFocus]);
}

/** The body styles saved by the first lock, restored by the last release. */
let savedBodyScroll: { overflow: string; paddingRight: string } | null = null;

/** The stack of overlays holding the page scroll lock. */
const scrollOwnership = createOverlayOwnership();

/**
 * Locks `document.body` scroll while `active`. Without this, a `fixed inset-0`
 * overlay sits on top of a page that still scrolls underneath, which reads as a
 * rendering bug and — on iOS — lets the rubber-band drag move the content the
 * user cannot see.
 *
 * Reference-counted: a dialog opened over a sheet adds a second lock, and
 * closing it must not restore the page scroll while the sheet is still open.
 * The first lock saves the original styles; the last release restores them.
 */
export function useScrollLock(active: boolean) {
  useEffect(() => {
    if (!active) return;
    const token = scrollOwnership.enter();
    if (scrollOwnership.depth === 1) {
      const { body } = document;
      savedBodyScroll = {
        overflow: body.style.overflow,
        paddingRight: body.style.paddingRight,
      };
      // Compensate for the removed scrollbar so the overlay does not shift the
      // layout sideways by ~15px when it appears.
      const scrollbarWidth = window.innerWidth - document.documentElement.clientWidth;
      body.style.overflow = "hidden";
      if (scrollbarWidth > 0) body.style.paddingRight = `${scrollbarWidth}px`;
    }
    return () => {
      scrollOwnership.leave(token);
      if (scrollOwnership.depth > 0 || savedBodyScroll === null) return;
      const { body } = document;
      body.style.overflow = savedBodyScroll.overflow;
      body.style.paddingRight = savedBodyScroll.paddingRight;
      savedBodyScroll = null;
    };
  }, [active]);
}

/**
 * Builds a keyboard handler that activates on Enter, Space, and the arrow keys.
 *
 * ## Why this is not a hook
 *
 * The rows that need this are rendered inside `.map()` callbacks, and a hook
 * called from inside a loop violates the Rules of Hooks — the call count
 * changes whenever the list length changes, which React treats as a bug rather
 * than a lint warning. This helper holds no state and registers nothing, so it
 * is a plain function and is safe to call anywhere, including inside a loop.
 *
 * Prefer {@link useActivationKeys} at the top level of a component when the
 * handler is not built inside a loop.
 *
 * @param onActivate invoked for Enter, Space, ArrowDown, or ArrowUp.
 * @param options.passiveArrow when true, arrow keys are ignored (use this for
 *        controls inside a listbox or menu, where arrows already mean
 *        "move selection").
 */
export function activationKeys(
  onActivate: () => void,
  options?: { passiveArrow?: boolean | undefined },
): (e: React.KeyboardEvent) => void {
  return (e: React.KeyboardEvent) => {
    const isSpace = e.key === " " || e.key === "Spacebar";
    const isEnter = e.key === "Enter";
    const isArrow = e.key === "ArrowDown" || e.key === "ArrowUp";
    if (!isSpace && !isEnter && !(isArrow && !options?.passiveArrow)) return;
    // Space scrolls the page by default; Enter would submit an enclosing
    // form. Both must be suppressed or the activation happens twice over.
    e.preventDefault();
    onActivate();
  };
}

/**
 * Returns a keyboard handler that activates on both Enter and Space.
 *
 * `role="button"` promises both keys — Space is the native activation key for
 * `<button>`, and omitting it means a user who guesses correctly scrolls the
 * page instead of toggling the control. Arrow keys are also accepted because
 * these rows are disclosure widgets, where the arrow keys are conventional.
 */
export function useActivationKeys(
  onActivate: () => void,
  options?: { passiveArrow?: boolean },
): (e: React.KeyboardEvent) => void {
  const cb = useRef(onActivate);
  // Latest-callback ref kept current after commit, never mutated during render.
  useEffect(() => {
    cb.current = onActivate;
  });
  // Capture the primitive flag, not the options object: the callback then has
  // exactly one dependency and both linters agree on it.
  const passiveArrow = options?.passiveArrow;
  return useCallback(
    (e: React.KeyboardEvent) => activationKeys(() => cb.current(), { passiveArrow })(e),
    [passiveArrow],
  );
}
