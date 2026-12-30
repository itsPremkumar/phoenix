import type { AgentSummaryItem } from "./agent-hub-sections";

/**
 * The summary strip: four tiles, two per row on mobile and four from `sm`.
 *
 * Every tile is a `<dt>`/`<dd>` pair, so the label is programmatically tied to
 * its value for a screen reader. Values arrive already formatted by
 * `buildAgentSummary` - this component never decides that an absent number is
 * zero.
 */
export function AgentHubSummary({ items }: { items: readonly AgentSummaryItem[] }) {
  return (
    <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4">
      {items.map((item) => (
        <div
          key={item.label}
          className="min-w-0 rounded-xl border border-border/60 bg-card p-3 sm:p-4"
        >
          <dt className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
            {item.label}
          </dt>
          <dd className="mt-1 truncate text-lg font-semibold tracking-tight" title={item.title}>
            {item.value}
          </dd>
          <dd className="mt-0.5 line-clamp-2 text-xs text-muted-foreground">{item.sub}</dd>
        </div>
      ))}
    </dl>
  );
}
