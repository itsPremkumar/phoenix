/**
 * The Messages workspace's one keyboard map.
 *
 * Every chord is decided here, as a pure function of the key event and the
 * workspace's current context, so the handler in `useMessagesWorkspace` is a
 * dispatcher rather than a pile of per-chord listeners. That is also what makes
 * the map testable without a browser: the chord table, the "is the caret in a
 * field" rule and the Escape close order are driven by
 * `messages-navigation-a11y.test.mjs`.
 *
 * The map:
 *
 * - `Ctrl/Cmd+K` opens the room switcher (the one chord that works from a field).
 * - `/` focuses the composer, unless focus is already in a field.
 * - `Alt+ArrowUp` / `Alt+ArrowDown` opens the previous / next conversation in
 *   the list's current order.
 * - `Esc` closes in order: search mode, then the context rail sheet, then the
 *   composer draft.
 * - `?` toggles the keyboard map.
 *
 * Dependency-free on purpose: the test transpiles this file and evaluates it
 * with a `require` that throws, so an accidental import fails the suite.
 */

export type ShortcutAction =
  | "open-room-switcher"
  | "focus-composer"
  | "previous-conversation"
  | "next-conversation"
  | "close-search"
  | "close-context-rail"
  | "clear-composer"
  | "show-shortcut-help";

/** The key fields of a keyboard event this map reads. */
export interface ShortcutEvent {
  key: string;
  ctrlKey?: boolean | undefined;
  metaKey?: boolean | undefined;
  altKey?: boolean | undefined;
  shiftKey?: boolean | undefined;
}

/**
 * What is on screen when the chord is pressed.
 *
 * `railSheetOpen` is the rail only while it is a sheet - the column is always
 * visible on a wide viewport, so Escape has nothing to close there.
 */
export interface ShortcutContext {
  /** Focus is in an input, a textarea, a select or a contenteditable. */
  inEditable: boolean;
  /** Search is a mode: a non-empty query replaced the conversation body. */
  searchActive: boolean;
  /** The context rail is open as a focus-trapped sheet. */
  railSheetOpen: boolean;
  /** The composer holds a draft worth clearing. */
  composerHasText: boolean;
  /** The composer's @ mention palette is open: Escape dismisses it only. */
  mentionPaletteOpen: boolean;
}

/**
 * The part of a focused element this map asks about.
 *
 * Structural rather than `HTMLElement` so a plain object can stand in for a
 * focused node in the test.
 */
export interface FocusLike {
  tagName?: string | undefined;
  isContentEditable?: boolean | undefined;
  getAttribute?: ((name: string) => string | null) | undefined;
}

const FIELD_TAGS = ["INPUT", "TEXTAREA", "SELECT"];

/** Is focus inside a field that owns the typed keys? */
export function isEditableFocus(focus: FocusLike | null | undefined): boolean {
  if (!focus) return false;
  if (focus.isContentEditable) return true;
  const tag = (focus.tagName ?? "").toUpperCase();
  if (FIELD_TAGS.includes(tag)) return true;
  return focus.getAttribute?.("contenteditable") === "true";
}

/**
 * Does the focused field own Escape?
 *
 * The map claims Escape on the workspace's behalf only when focus is not in a
 * field, or is in the composer - the one field whose Escape is the
 * workspace's stack (dismiss the @ palette, then clear the draft). A room
 * search or an inline editor handles Escape itself; it must dismiss only
 * itself, never the draft behind it.
 */
export function fieldOwnsEscape(
  inEditable: boolean,
  composerFocused: boolean,
): boolean {
  return inEditable && !composerFocused;
}

/**
 * The one action a chord means, or null when the map does not claim it.
 *
 * Escape is answered from the context in close order; the dispatcher decides
 * first whether the focused field owns it (see `fieldOwnsEscape`).
 */
export function resolveShortcut(
  event: ShortcutEvent,
  context: ShortcutContext,
): ShortcutAction | null {
  const ctrlOrMeta = event.ctrlKey === true || event.metaKey === true;
  const key = event.key;

  // The global chord: works from any focus, exactly like a command palette.
  if (
    ctrlOrMeta &&
    event.altKey !== true &&
    event.shiftKey !== true &&
    key.toLowerCase() === "k"
  ) {
    return "open-room-switcher";
  }

  if (key === "Escape") {
    // The @ palette is the topmost surface when it is open: its own handler
    // dismisses it, and the draft it was tagging must survive.
    if (context.mentionPaletteOpen) return null;
    if (context.searchActive) return "close-search";
    if (context.railSheetOpen) return "close-context-rail";
    if (context.composerHasText) return "clear-composer";
    return null;
  }

  // Everything below is a plain typing key: a field keeps it.
  if (context.inEditable) return null;

  if (event.altKey === true && !ctrlOrMeta) {
    if (key === "ArrowUp") return "previous-conversation";
    if (key === "ArrowDown") return "next-conversation";
  }
  if (!ctrlOrMeta && event.altKey !== true) {
    if (key === "/") return "focus-composer";
    // `?` is Shift+/ on most layouts, so Shift itself is not a refusal here.
    if (key === "?") return "show-shortcut-help";
  }
  return null;
}

/**
 * A bare arrow: no modifier that belongs to the workspace's own chords.
 *
 * The conversation list's roving focus and the Alt+Arrow navigation are two
 * different jobs on the same key, so the roving handler asks this first.
 */
export function isPlainArrow(event: {
  altKey?: boolean | undefined;
  ctrlKey?: boolean | undefined;
  metaKey?: boolean | undefined;
}): boolean {
  return (
    event.altKey !== true && event.ctrlKey !== true && event.metaKey !== true
  );
}

/**
 * The conversation `delta` steps from `currentId` in list order.
 *
 * The ends do not wrap: at the first row Alt+ArrowUp has nowhere honest to go,
 * so it returns null rather than yanking the operator to the other end. An
 * unknown or absent selection starts at the nearest end (first for forward,
 * last for backward), which is what makes the chord useful before anything is
 * open.
 */
export function stepConversation(
  ids: readonly string[],
  currentId: string | null,
  delta: 1 | -1,
): string | null {
  if (ids.length === 0) return null;
  const index = currentId === null ? -1 : ids.indexOf(currentId);
  if (index === -1) {
    return delta > 0 ? (ids[0] ?? null) : (ids[ids.length - 1] ?? null);
  }
  const next = Math.min(Math.max(index + delta, 0), ids.length - 1);
  return next === index ? null : (ids[next] ?? null);
}

/** One documented chord, rendered by the `?` affordance. */
export interface ShortcutEntry {
  keys: string;
  label: string;
}

/** The map as the help panel lists it - the same chords the resolver knows. */
export const SHORTCUT_MAP: readonly ShortcutEntry[] = [
  { keys: "Ctrl/⌘ K", label: "Open the room switcher" },
  { keys: "/", label: "Focus the composer" },
  { keys: "Alt ↑", label: "Open the previous conversation" },
  { keys: "Alt ↓", label: "Open the next conversation" },
  {
    keys: "Esc",
    label: "Leave search, then close the details sheet, then clear the composer",
  },
  { keys: "?", label: "Show this keyboard map" },
];
