import type { ReactNode } from "react";

import { cn } from "@/lib/utils";

/**
 * The Agent Hub's card chrome: one bordered surface, a 12px uppercase title
 * row and an optional action, then the content.
 *
 * It is deliberately *only* chrome. Stateful sections keep using the existing
 * `detail-primitives` `Section`, which owns the loading / failed / present
 * decision; this card is for content that is already settled (a summary, a
 * navigation row) so the two cannot drift into different failure sentences.
 */
export function AgentHubCard({
  title,
  action,
  children,
  className,
  span = false,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
  className?: string;
  /** Long cards span both columns of the Overview grid. */
  span?: boolean;
}) {
  return (
    <section
      className={cn(
        "rounded-xl border border-border/60 bg-card p-4 sm:p-5",
        span && "lg:col-span-2",
        className,
      )}
    >
      <div className="mb-3 flex items-start justify-between gap-3">
        <h2 className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
          {title}
        </h2>
        {action}
      </div>
      {children}
    </section>
  );
}
