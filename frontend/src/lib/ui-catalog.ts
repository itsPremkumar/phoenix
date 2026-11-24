/**
 * Presentation vocabulary for the UI: tone→Tailwind classes, status→icon/colour
 * and capability→icon maps.
 *
 * These constants are intentionally code, not config. They are the visual
 * language the components share — not operator settings — so changing one is a
 * source change that ships with the build, and every surface stays in step.
 * Status enums, tool-name tables and protocol keys stay with their owners;
 * this module only holds the lookups that paint their values.
 */

import {
  AlertTriangle,
  BookOpen,
  Bot,
  CheckCircle2,
  CircleDashed,
  CircleSlash,
  FlaskConical,
  Globe,
  HelpCircle,
  Image as ImageIcon,
  ListChecks,
  Monitor,
  OctagonAlert,
  Plug,
  Search,
  ShieldAlert,
  Wrench,
  XCircle,
  type LucideIcon,
} from "lucide-react";
import type { ToolStatusState } from "../components/ToolPill";
import type { FreeCatalogTone } from "./freeCatalogTone";
import type { ApexChipTone } from "./apex";
import type { ToolKind } from "./agent-ui";

/** The Tailwind accent tones used by cards, chips and dots. */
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

/** Tone → text colour (icon + label accent). */
export const TONE_TEXT: Record<Tone, string> = {
  sky: "text-sky-500",
  emerald: "text-emerald-500",
  violet: "text-violet-500",
  amber: "text-amber-500",
  orange: "text-orange-500",
  cyan: "text-cyan-500",
  blue: "text-blue-500",
  fuchsia: "text-fuchsia-500",
  rose: "text-rose-500",
  muted: "text-muted-foreground",
};

/** Tone → soft background (header chip / icon well). */
export const TONE_BG: Record<Tone, string> = {
  sky: "bg-sky-500/10",
  emerald: "bg-emerald-500/10",
  violet: "bg-violet-500/10",
  amber: "bg-amber-500/10",
  orange: "bg-orange-500/10",
  cyan: "bg-cyan-500/10",
  blue: "bg-blue-500/10",
  fuchsia: "bg-fuchsia-500/10",
  rose: "bg-rose-500/10",
  muted: "bg-muted/40",
};

/** Tone → border colour (card outline). */
export const TONE_BORDER: Record<Tone, string> = {
  sky: "border-sky-500/30",
  emerald: "border-emerald-500/30",
  violet: "border-violet-500/30",
  amber: "border-amber-500/30",
  orange: "border-orange-500/30",
  cyan: "border-cyan-500/30",
  blue: "border-blue-500/30",
  fuchsia: "border-fuchsia-500/30",
  rose: "border-rose-500/30",
  muted: "border-border/60",
};

/** The presentation fields a resolved tool status contributes to a view. */
export interface ToolStatusViewSpec {
  label: string;
  title: string;
  className: string;
  outputHeading: string | null;
}

/** Status → colour, wording and output heading. */
export const TOOL_STATUS_VIEWS: Record<ToolStatusState, ToolStatusViewSpec> = {
  success: {
    label: "completed",
    title: "The run reported this tool call as completed.",
    className: "text-emerald-500",
    outputHeading: "Result",
  },
  error: {
    label: "error",
    title: "The run reported an error for this tool call.",
    className: "text-red-500",
    outputHeading: "Error output",
  },
  failed: {
    label: "failed",
    title: "The run reported this tool call as failed.",
    className: "text-red-500",
    outputHeading: "Error output",
  },
  partial: {
    label: "partial",
    title: "The run reported only partial results for this tool call.",
    className: "text-amber-500",
    outputHeading: "Partial result",
  },
  running: {
    label: "running",
    title: "This tool call is still in flight.",
    className: "text-sky-500",
    outputHeading: "Output so far",
  },
  unknown: {
    label: "unknown",
    title: "A result arrived for this tool call but reported an unknown outcome.",
    className: "text-muted-foreground",
    outputHeading: "Unverified output",
  },
  "not-reported": {
    label: "no result reported",
    title: "No result has been reported for this tool call.",
    className: "text-muted-foreground",
    outputHeading: null,
  },
};

/** Status → the icon drawn for it. */
export const TOOL_STATUS_ICONS: Record<ToolStatusState, LucideIcon> = {
  success: CheckCircle2,
  error: OctagonAlert,
  failed: XCircle,
  partial: AlertTriangle,
  running: CircleDashed,
  unknown: HelpCircle,
  "not-reported": CircleSlash,
};

/** Free-catalog health tone → status-dot colour (muted means unmeasured). */
export const FREE_CATALOG_TONE_DOT: Record<FreeCatalogTone, string> = {
  good: "bg-emerald-500",
  partial: "bg-amber-500",
  bad: "bg-red-500",
  unknown: "bg-muted-foreground/40",
};

/** APEX chip tone → status-dot colour. */
export const APEX_DOT_TONE: Record<ApexChipTone, string> = {
  loading: "bg-muted-foreground/60 animate-pulse",
  unknown: "bg-amber-500",
  off: "bg-neutral-400",
  on: "bg-emerald-500",
  degraded: "bg-amber-500",
};

/** APEX chip tone → label colour. */
export const APEX_STATE_TONE: Record<ApexChipTone, string> = {
  loading: "text-muted-foreground",
  unknown: "text-amber-600",
  off: "text-muted-foreground",
  on: "text-emerald-600",
  degraded: "text-amber-600",
};

/** Tool kind (capability) → the icon drawn on its card. */
export const TOOL_KIND_ICONS: Record<ToolKind, LucideIcon> = {
  terminal: CircleDashed,
  "file-write": ListChecks,
  "file-edit": ListChecks,
  search: Search,
  research: FlaskConical,
  browser: Globe,
  read: BookOpen,
  computer: Monitor,
  media: ImageIcon,
  web: Globe,
  mcp: Plug,
  agent: Bot,
  approval: ShieldAlert,
  generic: Wrench,
};
