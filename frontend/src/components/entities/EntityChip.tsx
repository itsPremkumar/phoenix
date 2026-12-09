import Link from "@/components/Link";
import { entityUrl, type EntityContext, type EntityRef } from "@/lib/entity-ref";
import { cn } from "@/lib/utils";

export interface EntityChipProps {
  ref: EntityRef;
  context?: EntityContext | undefined;
  className?: string;
}

/**
 * A compact link to one entity.
 *
 * The label is visible (the ref's label, or its id when it has none) and the
 * accessible name says what the link opens, because "p1" alone does not.
 * Focus is shown with the semantic ring tokens so the chip stays reachable
 * and visible when tabbing.
 */
export function EntityChip({ ref, context, className }: EntityChipProps) {
  const label = ref.label ?? ref.id;
  return (
    <Link
      href={entityUrl(ref, context)}
      aria-label={`Open ${ref.kind} ${label}`}
      className={cn(
        "inline-flex items-center gap-1 rounded-md border border-agent-line-subtle bg-agent-surface-card px-1.5 py-0.5 text-xs text-agent-ink-primary transition-colors hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas",
        className,
      )}
    >
      {label}
    </Link>
  );
}
