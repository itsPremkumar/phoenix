/**
 * Every state a tool call can be shown in.
 *
 * `"not-reported"` (no result arrived yet) and `"unknown"` (a result arrived
 * but nobody could resolve a verdict) are deliberately separate states: the
 * first is "we do not know yet", the second is "we looked and it is unknown".
 * Neither is ever drawn as success.
 *
 * This lives in `lib/` (not beside the `ToolPill` component that renders it)
 * because `lib/ui-catalog.ts` maps each state to an icon: a lib module may not
 * import a component, and `ToolPill` re-exports this type so every existing
 * consumer keeps its import path.
 */
export type ToolStatusState =
  | "success"
  | "error"
  | "failed"
  | "partial"
  | "running"
  | "unknown"
  | "not-reported";
