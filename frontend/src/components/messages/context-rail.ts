/**
 * The context rail's tab vocabulary and keyboard/read-state rules.
 *
 * Pure and dependency-free so the tab order, the id wiring and the arrow-key
 * behaviour are driven by a test (`messages-context-rail.test.mjs`) instead of
 * only pinned in JSX.
 */

export type ContextTabId =
  | "members"
  | "activity"
  | "polls"
  | "files"
  | "details";

export interface ContextRailTab {
  id: ContextTabId;
  label: string;
}

/** The rail's tabs, in the one order the contract allows. */
export const CONTEXT_RAIL_TABS: readonly ContextRailTab[] = [
  { id: "members", label: "Members" },
  { id: "activity", label: "Activity" },
  { id: "polls", label: "Polls" },
  { id: "files", label: "Files" },
  { id: "details", label: "Details" },
];

/** Stable DOM id for one tab (referenced by its panel's `aria-labelledby`). */
export function contextTabId(id: ContextTabId): string {
  return `messages-context-tab-${id}`;
}

/** Stable DOM id for one panel (referenced by its tab's `aria-controls`). */
export function contextPanelId(id: ContextTabId): string {
  return `messages-context-panel-${id}`;
}

/**
 * The tab index a keypress moves to, or null when the key is not the strip's.
 *
 * WAI-ARIA tabs: Left/Right wrap around, Home/End jump to the ends. Vertical
 * arrows are deliberately not handled - the strip is horizontal, and taking
 * them would steal scrolling from the panel below.
 */
export function nextTabIndex(
  index: number,
  key: string,
  count: number,
): number | null {
  if (count <= 0) return null;
  const here = index < 0 ? 0 : index;
  switch (key) {
    case "ArrowRight":
      return (here + 1) % count;
    case "ArrowLeft":
      return (here - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

export type RailReadState = "loading" | "error" | "empty" | "ready";

/**
 * One read's four honest states, in priority order.
 *
 * Error comes first on purpose: a failed read with zero rows is NOT an empty
 * list, and rendering it as one is the exact lie this type exists to stop.
 * Loading comes next: an unread list is not empty either.
 */
export function railReadState(input: {
  error: string | null;
  loading: boolean;
  count: number;
}): RailReadState {
  if (input.error) return "error";
  if (input.loading) return "loading";
  if (input.count === 0) return "empty";
  return "ready";
}
