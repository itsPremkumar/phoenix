import Link from "@/components/Link";
import { entityUrl, type EntityContext, type EntityRef } from "@/lib/entity-ref";
import { cn } from "@/lib/utils";

export interface EntityChipProps {
  entity: EntityRef;
  context?: EntityContext | undefined;
  className?: string;
}

/**
 * A compact link to one entity.
 *
 * The label is visible (the entity's label, or its id when it has none) and the
 * accessible name says what the link opens, because "p1" alone does not.
 * Focus is shown with the semantic ring tokens so the chip stays reachable
 * and visible when tabbing.
 *
 * The entity is passed as `entity`, not `ref`: React treats a prop named `ref`
 * as a ref, so the compiler would refuse to optimize this component and warn
 * about reading a ref during render even though it is ordinary data.
 */
export function EntityChip({ entity, context, className }: EntityChipProps) {
  const label = entity.label ?? entity.id;
  return (
    <Link
      href={entityUrl(entity, context)}
      aria-label={`Open ${entity.kind} ${label}`}
      className={cn(
        "inline-flex items-center gap-1 rounded-md border border-agent-line-subtle bg-agent-surface-card px-1.5 py-0.5 text-xs text-agent-ink-primary transition-colors hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas",
        className,
      )}
    >
      {label}
    </Link>
  );
}
