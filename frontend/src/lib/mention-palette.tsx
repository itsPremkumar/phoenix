/**
 * Section grouping for the `@` mention palette.
 *
 * Both the chat composer and the Messages section render the same palette
 * body: filtered rows bucketed under "Bots", "Switch this chat's agent" and
 * "Broad tags", in that order, with the flat row index preserved so keyboard
 * navigation and `aria-selected` stay in sync with the filtered list.
 *
 * BOTS AND AGENT PERSONAS ARE DIFFERENT ROSTERS, and this palette never merges
 * them. `@` resolves the bot roster (`BotProfile.name`, the team profiles the
 * server's mention grammar knows); the personas managed in Agents are a
 * separate catalog used for delegation. The headings therefore say "bots":
 * an operator sent to Agents by a palette that said "Tag an agent" would find
 * a list this palette never showed.
 *
 * The body was byte-identical in both callers; it lives here so a change to
 * one palette cannot silently leave the other behind.
 *
 * The empty state is owned here too, because the callers render this list and
 * nothing else: a palette that returns no sections is silence on screen, and
 * silence is indistinguishable from a picker that failed to open. The
 * explanatory section is additive - real rows stay rendered, so the
 * `aria-activedescendant` id a caller points at still exists.
 */

import { ArrowLeftRight, AtSign, Users } from "lucide-react";
import type { ReactNode } from "react";
import type { MentionRow } from "@/lib/agent-mentions";

export interface MentionSection {
  id: string;
  label: string;
  icon: ReactNode;
  rows: Array<{ row: MentionRow; index: number }>;
}

/** A heading-only section: the palette's explanation, never an option. */
function emptySection(label: string): MentionSection {
  return {
    id: "empty",
    label,
    icon: <AtSign className="size-3.5 text-primary" />,
    rows: [],
  };
}

/** How a roster read stands, from the caller that owns it. */
export type MentionRosterState = "loading" | "ready" | "unavailable";

/**
 * Rows grouped under their section heading, for the palette body.
 *
 * `rosterState` is load-bearing: the "No bots available" heading is a claim
 * about the fleet, and it may only be made from a roster that was actually
 * read. While the read is in flight, or after it failed, the caller already
 * says which state it is in ("Reading the bot roster…" / "Bot roster
 * unavailable — …"); repeating the empty-roster claim beside that note would
 * contradict it. The default keeps every caller that has no roster state to
 * report (the Messages palette) exactly as it was.
 */
export function mentionSections(
  rows: MentionRow[],
  rosterState: MentionRosterState = "ready",
): MentionSection[] {
  if (rows.length === 0) {
    // A query that matched nothing says so. It must not claim the roster is
    // empty: the same silence is produced by a typo against a full roster.
    // It also names Bots, not Agents: only the bot roster can satisfy a tag.
    return [emptySection("Type a name, or create a bot in Bots")];
  }
  const groups: MentionSection[] = [
    {
      id: "tag",
      label: "Bots — tag by handle",
      icon: <AtSign className="size-3.5 text-primary" />,
      rows: [],
    },
    {
      id: "mode",
      label: "Switch this chat's agent (bot mode)",
      icon: <ArrowLeftRight className="size-3.5 text-primary" />,
      rows: [],
    },
    {
      id: "broad",
      label: "Broad tags",
      icon: <Users className="size-3.5 text-primary" />,
      rows: [],
    },
  ];
  rows.forEach((row, index) => {
    const bucket = row.mode === "switch" ? 1 : row.mode === "mention" ? 0 : 2;
    const section = groups[bucket];
    if (!section) return;
    // One row per id per group. A repeated row is a dead option - the second can
    // only repeat the first - so it is not rendered. Dedupe stays per group on
    // purpose: a bot's tag row and switch row are different actions, and the
    // switch row's text says so.
    if (section.rows.some((entry) => entry.row.id === row.id)) return;
    section.rows.push({ row, index });
  });
  const sections = groups.filter((g) => g.rows.length > 0);
  // `buildMentionRows` always emits an `@everyone` row, even for an empty
  // roster, where it resolves nobody and is refused. A lone refused row is a
  // dead end; the roster being empty is known from its zero targets, so the
  // palette also says how to make the next tag possible. That inference is only
  // valid for a roster that was read: an unreadable one also produces zero
  // targets, and "create one in Bots" would be advice based on a failed read.
  if (
    rosterState === "ready" &&
    rows.every((row) => row.mode === "everyone" && row.resolves.length === 0)
  ) {
    sections.unshift(emptySection("No bots available - create one in Bots"));
  }
  return sections;
}
