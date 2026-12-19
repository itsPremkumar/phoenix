/**
 * The Tailwind accent tones used by cards, chips and dots.
 *
 * A leaf module because both `lib/ui-catalog.ts` (tone → class tables) and
 * `lib/agent-ui.ts` (which describes agent tool kinds) need it: keeping the
 * union in ui-catalog made the two lib modules import each other. ui-catalog
 * re-exports it, so existing `import type { Tone } from "@/lib/ui-catalog"`
 * consumers keep working.
 */
export type Tone =
  | "sky"
  | "emerald"
  | "violet"
  | "amber"
  | "orange"
  | "cyan"
  | "blue"
  | "fuchsia"
  | "rose"
  | "muted";
