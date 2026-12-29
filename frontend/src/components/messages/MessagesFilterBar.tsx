"use client";

// The inbox's one filter line, at the top of the page.
//
// Every chip is visible, carries its measured count, and dims at zero rather
// than disappearing - a chip that vanishes takes its zero with it. There is
// exactly one **All**: it resets both facets. Scope chips (the family of
// conversation) and focus chips (the lens inside it) stay independently
// selectable, separated on the same line instead of split into two rows that
// each repeated All.
//
// The counts come from `filterBarCounts`, which applies the other facet's
// current choice, so each number is what pressing the chip would show.

import { INBOX_CHIPS, chipLabel, type InboxChip } from "./inbox";
import type { MessagesModel } from "./useMessagesWorkspace";

const CHIP_CLASS =
  "shrink-0 text-xs px-2.5 py-1 rounded-full font-semibold inline-flex items-center gap-1 motion-safe:transition-colors motion-reduce:transition-none dur-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11";

// Both halves of the line are slices of the one registry, never second lists.
const SCOPE_CHIPS: readonly InboxChip[] = INBOX_CHIPS.filter((chip) => chip.facet === "scope");
const FOCUS_CHIPS: readonly InboxChip[] = INBOX_CHIPS.filter((chip) => chip.facet === "focus");

function Chip(props: {
  label: string;
  /** The measured count, or null when it was not reported. */
  count: number | null;
  active: boolean;
  onClick: () => void;
}) {
  const { label, count, active, onClick } = props;
  return (
    <button
      type="button"
      onClick={onClick}
      aria-pressed={active}
      className={`${CHIP_CLASS} ${
        active
          ? "bg-primary text-primary-foreground elev-1"
          : count === 0 || count === null
            ? "bg-muted/40 text-muted-foreground/70 hover:text-foreground hover:bg-muted/60"
            : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted"
      }`}
    >
      {label}
      <span
        className={`text-xs font-bold tabular-nums ${active ? "text-primary-foreground/80" : "text-muted-foreground/80"}`}
        title={count === null ? "Count not reported" : undefined}
      >
        {/* An unreported count is unknown, never a measured zero. */}
        {count ?? "–"}
      </span>
    </button>
  );
}

function ChipGroup(props: {
  legend: string;
  chips: readonly InboxChip[];
  countFor: (id: InboxChip["id"]) => number | null;
  isActive: (chip: InboxChip) => boolean;
  onPress: (chip: InboxChip) => void;
}) {
  return (
    <fieldset className="m-0 min-w-0 border-0 p-0 flex shrink-0 items-center gap-1">
      <legend className="sr-only">{props.legend}</legend>
      {props.chips.map((chip) => (
        <Chip
          key={chip.id}
          label={chipLabel(chip)}
          count={props.countFor(chip.id)}
          active={props.isActive(chip)}
          onClick={() => props.onPress(chip)}
        />
      ))}
    </fieldset>
  );
}

export function MessagesFilterBar({ model }: { model: MessagesModel }) {
  const { scope, setScope, filter, setFilter, filterBarCounts } = model;

  const isActive = (chip: InboxChip): boolean => {
    if (chip.facet === "scope") {
      // The one All stands for "neither facet narrowed".
      if (chip.shared) return scope === "all" && filter === "all";
      return scope === chip.id;
    }
    return filter === chip.id;
  };

  const press = (chip: InboxChip) => {
    if (chip.facet === "scope") {
      if (chip.shared) {
        setScope("all");
        setFilter("all");
        return;
      }
      setScope(chip.id);
      return;
    }
    setFilter(chip.id);
  };

  return (
    <fieldset
      className="m-0 min-w-0 border-0 p-0 flex items-center gap-1 overflow-x-auto flex-nowrap pb-0.5"
      aria-label="Messages filters"
      data-messages-filter-bar
    >
      {/* Two named segments, one line: the visible Where/Focus labels are
          gone (that was the confusion), but a screen reader still hears which
          family each chip belongs to. */}
      <ChipGroup
        legend="Conversation type"
        chips={SCOPE_CHIPS}
        countFor={(id) => filterBarCounts.get(id) ?? null}
        isActive={isActive}
        onPress={press}
      />
      <span className="mx-0.5 h-4 w-px shrink-0 bg-border" aria-hidden="true" />
      <ChipGroup
        legend="Attention"
        chips={FOCUS_CHIPS}
        countFor={(id) => filterBarCounts.get(id) ?? null}
        isActive={isActive}
        onPress={press}
      />
    </fieldset>
  );
}
