import type * as React from "react";
import { ChevronRight } from "lucide-react";
import Link from "@/components/Link";

/**
 * One destination in the project's relation chain.
 *
 * `href` is the real link when the target exists. Without one the row states
 * why it cannot be opened instead of rendering a control that goes nowhere.
 */
export interface ProjectRelation {
  key: string;
  label: string;
  value: string;
  href?: string;
  note?: string;
}

const ITEM_CLS =
  "inline-flex items-center gap-1 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2 py-1 text-xs font-medium text-agent-ink-primary transition-colors hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus";

/**
 * Project -> Board | Room | Company | Agents, as a readable chain.
 *
 * Every entry is either a real link or an explicit absence, so the project's
 * whole neighbourhood is one glance and one click rather than a set of chips
 * whose targets depended on which read had landed.
 */
export function ProjectRelationRow(props: { items: ProjectRelation[] }): React.ReactElement {
  return (
    <nav aria-label="Project destinations" data-slot="project-relations">
      <ol className="flex flex-wrap items-center gap-1">
        {props.items.map((item, index) => (
          <li key={item.key} className="inline-flex items-center gap-1">
            {index > 0 ? (
              <ChevronRight aria-hidden="true" className="size-3 text-agent-ink-tertiary" />
            ) : null}
            {item.href ? (
              <Link href={item.href} className={ITEM_CLS} title={item.note}>
                {item.label}
                <span className="font-normal text-agent-ink-secondary">{item.value}</span>
              </Link>
            ) : (
              <span
                className="inline-flex items-center gap-1 rounded-lg border border-dashed border-agent-line-subtle px-2 py-1 text-xs text-agent-ink-tertiary"
                title={item.note}
              >
                {item.label}
                <span>{item.value}</span>
              </span>
            )}
          </li>
        ))}
      </ol>
    </nav>
  );
}
