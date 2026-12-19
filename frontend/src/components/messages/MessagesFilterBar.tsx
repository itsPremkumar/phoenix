"use client";

// The inbox's one filter control, at the top of the page.
//
// Two composing rows instead of the old preset row plus a hidden "More"
// panel: **Where** picks the family of conversation (a scope) and **Focus**
// picks the slice inside it (a lens). Every chip is visible, carries its
// measured count, and dims at zero rather than disappearing - a chip that
// vanishes takes its zero with it. Both rows start on All.
//
// The counts come from `filterBarCounts`, which applies the OTHER row's
// current choice, so each number is what pressing the chip would show.

import { FILTER_LABELS, INBOX_SCOPES, SCOPE_LABELS, type InboxScope } from "./inbox";
import type { Filter } from "./types";
import type { MessagesModel } from "./useMessagesWorkspace";

/**
 * The focus chips, in reading order. `all` is the default.
 *
 * `direct` is the chip the vocabulary calls **A2A** - the whole direct
 * mailbox - and `a2u` is the same mailbox narrowed to mail addressed to the
 * operator. They stay adjacent: the pair names the two directions of one list.
 */
const FOCUS: readonly Filter[] = [
  "all",
  "unread",
  "needs-you",
  "direct",
  "a2u",
  "decisions",
  "blockers",
];

const CHIP_CLASS =
  "shrink-0 text-xs px-2.5 py-1 rounded-full font-semibold inline-flex items-center gap-1 motion-safe:transition-colors motion-reduce:transition-none dur-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/60 [@media(pointer:coarse)]:min-h-11";

function Chip(props: {
  label: string;
  count: number;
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
          : count === 0
            ? "bg-muted/40 text-muted-foreground/70 hover:text-foreground hover:bg-muted/60"
            : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted"
      }`}
    >
      {label}
      <span
        className={`text-xs font-bold tabular-nums ${active ? "text-primary-foreground/80" : "text-muted-foreground/80"}`}
      >
        {count}
      </span>
    </button>
  );
}

function ChipRow(props: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <div className="flex items-center gap-2 min-w-0">
      <span className="w-10 shrink-0 text-xs font-bold uppercase tracking-wider text-muted-foreground">
        {props.label}
      </span>
      <fieldset
        className="m-0 min-w-0 border-0 p-0 flex gap-1 overflow-x-auto flex-nowrap min-w-0 -mx-0.5 px-0.5 pb-0.5"
        aria-label={props.label}
      >
        {props.children}
      </fieldset>
    </div>
  );
}

export function MessagesFilterBar({ model }: { model: MessagesModel }) {
  const { scope, setScope, filter, setFilter, filterBarCounts } = model;

  return (
    <div className="space-y-1" data-messages-filter-bar>
      <ChipRow label="Where">
        {INBOX_SCOPES.map((s: InboxScope) => (
          <Chip
            key={s}
            label={SCOPE_LABELS[s]}
            count={filterBarCounts.where[s]}
            active={scope === s}
            onClick={() => setScope(s)}
          />
        ))}
      </ChipRow>
      <ChipRow label="Focus">
        {FOCUS.map((f) => (
          <Chip
            key={f}
            label={FILTER_LABELS[f]}
            count={filterBarCounts.focus[f]}
            active={filter === f}
            onClick={() => setFilter(f)}
          />
        ))}
      </ChipRow>
    </div>
  );
}
