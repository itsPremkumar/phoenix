/**
 * The one company row both directories draw.
 *
 * `chip` is the Company OS selector; `card` is the workspace directory's
 * grid card. The overlapping fields (name, archetype, status) and their tone
 * live here; each directory passes only the extras it alone knows (counts,
 * the workspace call to action) through `meta` / `action`.
 */
import type { ReactNode } from "react";

import { Badge } from "@/components/ui";
import {
  companyStatusTone,
  type CompanyDirectoryEntry,
} from "@/lib/company-directory";

export function CompanyDirectoryCard({
  entry,
  active = false,
  onSelect,
  variant = "chip",
  icon,
  meta,
  action,
}: {
  entry: CompanyDirectoryEntry;
  active?: boolean;
  onSelect: () => void;
  variant?: "chip" | "card";
  /** A glyph the surrounding view owns, e.g. Company OS's building mark. */
  icon?: ReactNode;
  /** Facts only this directory knows (counts, slug, ...). */
  meta?: ReactNode;
  /** The card's own call to action; the whole card is still the target. */
  action?: ReactNode;
}) {
  const chip = variant === "chip";
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-pressed={chip ? active : undefined}
      className={
        chip
          ? `px-3 py-2 rounded-xl border text-left text-xs transition-colors ${
              active
                ? "border-primary/60 bg-primary/10"
                : "border-border/60 bg-card/40 hover:bg-card/70"
            }`
          : "flex flex-col gap-1.5 rounded-xl border border-border/60 bg-card/40 p-3 text-left text-xs transition-colors hover:bg-card/70"
      }
    >
      <span className="flex items-center gap-1.5 font-semibold">
        {icon}
        <span className="min-w-0 truncate">{entry.name || entry.id || "Unnamed company"}</span>
        <Badge tone={companyStatusTone(entry.status)}>
          {entry.status || "unknown"}
        </Badge>
      </span>
      <span className="text-xs text-muted-foreground">
        {entry.archetype ? entry.archetype.replaceAll("_", " ") : "unknown archetype"}
      </span>
      {meta}
      {action}
    </button>
  );
}
