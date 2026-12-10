import type { ReactElement } from "react";

import { MeasuredCount } from "./company-state";

/** One page-level fact. `value: null` means nobody measured it. */
export interface SummaryFact {
  label: string;
  value: number | null;
  noun?: string | undefined;
}

/**
 * The strip under the page header: 2-up on phones, 4 wide from `md`.
 *
 * It holds the section's four headline figures. Every value is a real count or
 * `null`; the strip never substitutes 0 for a figure the server did not report.
 */
export function CompanySummaryStrip({ facts }: { facts: SummaryFact[] }): ReactElement {
  return (
    <dl className="grid grid-cols-2 gap-2 md:grid-cols-4" aria-label="Company summary">
      {facts.map((fact) => (
        <div
          key={fact.label}
          className="rounded-xl border border-agent-line-subtle bg-agent-surface-card px-3 py-2.5"
        >
          <dt className="text-xs text-agent-ink-tertiary">{fact.label}</dt>
          <dd className="mt-0.5">
            <MeasuredCount value={fact.value} noun={fact.noun} />
          </dd>
        </div>
      ))}
    </dl>
  );
}
