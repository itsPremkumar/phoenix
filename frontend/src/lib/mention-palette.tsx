/**
 * Section grouping for the `@` mention palette.
 *
 * Both the chat composer and the Messages section render the same palette
 * body: filtered rows bucketed under "Tag an agent", "Bot mode" and "Broad
 * tags", in that order, with the flat row index preserved so keyboard
 * navigation and `aria-selected` stay in sync with the filtered list.
 *
 * The body was byte-identical in both callers; it lives here so a change to
 * one palette cannot silently leave the other behind.
 */
import type { ReactNode } from "react";
import { ArrowLeftRight, AtSign, Users } from "lucide-react";
import type { MentionRow } from "@/lib/agent-mentions";

export interface MentionSection {
  id: string;
  label: string;
  icon: ReactNode;
  rows: Array<{ row: MentionRow; index: number }>;
}

/** Rows grouped under their section heading, for the palette body. */
export function mentionSections(rows: MentionRow[]): MentionSection[] {
  if (rows.length === 0) return [];
  const groups: MentionSection[] = [
    { id: "tag", label: "Tag an agent", icon: <AtSign className="size-3.5 text-primary" />, rows: [] },
    { id: "mode", label: "Bot mode — switch this chat's agent", icon: <ArrowLeftRight className="size-3.5 text-primary" />, rows: [] },
    { id: "broad", label: "Broad tags", icon: <Users className="size-3.5 text-primary" />, rows: [] },
  ];
  rows.forEach((row, index) => {
    const bucket = row.mode === "switch" ? 1 : row.mode === "mention" ? 0 : 2;
    const section = groups[bucket];
    if (section) section.rows.push({ row, index });
  });
  return groups.filter((g) => g.rows.length > 0);
}
