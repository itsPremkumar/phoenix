import { EntityChip } from "./EntityChip";
import type { EntityContext, EntityKind, EntityRef } from "@/lib/entity-ref";

/** Fixed group order, so the same refs always render in the same order. */
const GROUP_ORDER: readonly EntityKind[] = ["agent", "project", "company", "board", "room"];

const GROUP_LABEL: Readonly<Record<EntityKind, string>> = {
  agent: "Agents",
  project: "Projects",
  company: "Companies",
  board: "Boards",
  room: "Rooms",
};

export interface RelatedPanelProps {
  refs: EntityRef[];
  title?: string;
  context?: EntityContext | undefined;
  empty?: string;
}

/**
 * The shared "Related" panel: refs grouped by kind, each group headed and
 * counted from the refs actually present (never a guessed number). With no
 * refs it says so instead of rendering an empty frame.
 */
export function RelatedPanel({
  refs,
  title = "Related",
  context,
  empty = "No related records reported.",
}: RelatedPanelProps) {
  const groups = GROUP_ORDER.map((kind) => ({
    kind,
    items: refs.filter((ref) => ref.kind === kind),
  })).filter((group) => group.items.length > 0);

  return (
    <section className="rounded-lg border border-agent-line-subtle bg-agent-surface-card p-3 text-agent-ink-primary">
      <h3 className="text-sm font-medium">{title}</h3>
      {groups.length === 0 ? (
        <p className="mt-1 text-xs text-agent-ink-secondary">{empty}</p>
      ) : (
        <div className="mt-2 space-y-2">
          {groups.map(({ kind, items }) => (
            <div key={kind}>
              <h4 className="text-xs font-medium text-agent-ink-secondary">
                {GROUP_LABEL[kind]} <span className="tabular-nums">({items.length})</span>
              </h4>
              <ul className="mt-1 flex flex-wrap gap-1.5">
                {items.map((item, index) => (
                  <li key={`${item.kind}:${item.id}:${index}`}>
                    <EntityChip ref={item} context={context} />
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
