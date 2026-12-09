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
        "inline-flex items-center gap-1 rounded-md border border-border/60 bg-card px-1.5 py-0.5 text-xs text-card-foreground transition-colors hover:bg-muted/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background",
        className,
      )}
    >
      {label}
    </Link>
  );
}
