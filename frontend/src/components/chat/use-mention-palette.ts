import { useMemo } from "react";
import {
  filterMentionRows,
  findMentionAtCaret,
  type MentionFilter,
  type MentionRow,
  type MentionTrigger,
} from "@/lib/agent-mentions";
import {
  mentionSections,
  type MentionRosterState,
  type MentionSection,
} from "@/lib/mention-palette";

export interface MentionPaletteInput {
  text: string;
  caret: number;
  dismissed: boolean;
  rosterRows: MentionRow[];
  rosterState?: MentionRosterState;
}

export interface MentionPaletteState {
  trigger: MentionTrigger | null;
  filter: MentionFilter | null;
  rows: MentionRow[];
  sections: MentionSection[];
}

/** Keep the shared composer and Messages palette derivation in one place. */
export function useMentionPalette({
  text,
  caret,
  dismissed,
  rosterRows,
  rosterState,
}: MentionPaletteInput): MentionPaletteState {
  const trigger = useMemo(
    () => (dismissed ? null : findMentionAtCaret(text, caret)),
    [text, caret, dismissed],
  );
  const filter = useMemo(
    () => (trigger ? filterMentionRows(rosterRows, trigger) : null),
    [rosterRows, trigger],
  );
  const rows = useMemo(() => (filter ? filter.visible : []), [filter]);
  const sections = useMemo(
    () => mentionSections(rows, rosterState),
    [rows, rosterState],
  );
  return { trigger, filter, rows, sections };
}
