/**
 * The Messages workspace's responsive shape, as one pure decision.
 *
 * Four widths, each with one honest layout:
 *
 * | width      | layout        | what the operator sees                          |
 * |------------|---------------|-------------------------------------------------|
 * | >= 1280    | three-column  | inbox, conversation and context rail side by side |
 * | 768-1279   | rail-drawer   | inbox + conversation; the rail is a right sheet  |
 * | < 768      | single        | one pane at a time, with a back control          |
 *
 * The component tree reads these flags instead of re-stating breakpoints in
 * class names it cannot test; `messages-navigation-a11y.test.mjs` drives the
 * boundaries (767/768, 1023/1024, 1279/1280).
 *
 * Dependency-free on purpose: the test transpiles this file and evaluates it
 * with a `require` that throws.
 */

export type MessagesLayout =
  | "three-column"
  | "rail-drawer"
  // Retained for the flags/copy plumbing below; no width produces it since
  // the two-pane breakpoint moved down to 768px (the inbox stays visible
  // beside the conversation instead of hiding behind a sheet).
  | "list-sheet"
  | "single";

/** The widths at which the shape changes, in CSS pixels. */
export const MESSAGES_BREAKPOINTS = {
  /** Below this the inbox and the conversation share one column. */
  list: 768,
  /** At/above this the inbox is a column beside the conversation. */
  rail: 768,
  /** The rail becomes a third column only here. */
  columns: 1280,
} as const;

/** Which of the four layouts a viewport width gets. */
export function messagesLayout(width: number): MessagesLayout {
  if (!Number.isFinite(width) || width < MESSAGES_BREAKPOINTS.list) {
    return "single";
  }
  if (width < MESSAGES_BREAKPOINTS.rail) return "list-sheet";
  if (width < MESSAGES_BREAKPOINTS.columns) return "rail-drawer";
  return "three-column";
}

/** What one layout means for the panes the workspace mounts. */
export interface MessagesLayoutFlags {
  /** The rail is a permanent column (only the three-column layout). */
  railIsColumn: boolean;
  /** The rail opens as a focus-trapped sheet instead. */
  railIsSheet: boolean;
  /** The inbox opens as a left sheet over the conversation. */
  listIsSheet: boolean;
  /** Exactly one pane is on screen. */
  singleColumn: boolean;
  /** A control is needed to get back to the inbox. */
  needsBack: boolean;
}

export function layoutFlags(layout: MessagesLayout): MessagesLayoutFlags {
  return {
    railIsColumn: layout === "three-column",
    railIsSheet: layout !== "three-column",
    listIsSheet: layout === "list-sheet",
    singleColumn: layout === "single",
    needsBack: layout === "single" || layout === "list-sheet",
  };
}

/**
 * Whether one mounted inbox copy should render.
 *
 * When the inbox is a sheet over the conversation (the legacy list-sheet
 * layout), the sheet holds the visible copy and the MasterDetail column
 * behind it must yield, or the list would be mounted twice with duplicate
 * ids. `inSheet` is what tells the two copies apart - both read the same
 * model, so the flag cannot be derived from it.
 */
export function inboxCopyVisible(input: {
  inSheet: boolean;
  listIsSheet: boolean;
  listSheetOpen: boolean;
}): boolean {
  if (input.inSheet) return true;
  return !(input.listIsSheet && input.listSheetOpen);
}
