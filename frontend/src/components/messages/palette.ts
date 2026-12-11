/**
 * The room switcher's rules: which conversations the palette lists and how
 * its keyboard selection moves.
 *
 * The palette is a search over the inbox the workspace already loaded - rooms
 * and threads alike, from `allConvs` - so it owns no read of its own and can
 * never disagree with the list behind it. Pure and dependency-free: the test
 * transpiles this file and evaluates it with a `require` that throws.
 */

import type { Conv } from "./types";

/** How a palette row is filed: a group room or a direct/link thread. */
export type PaletteKind = "room" | "thread";

/** One selectable row: the conversation plus what the listbox renders. */
export interface PaletteEntry {
  id: string;
  title: string;
  subtitle: string;
  kind: PaletteKind;
  /** The row this entry opens, unchanged from the inbox's own model. */
  conv: Conv;
}

/** The two labelled groups the listbox renders, in that order. */
export interface PaletteGroups {
  rooms: PaletteEntry[];
  threads: PaletteEntry[];
}

/**
 * Narrow the inbox to the palette's two groups.
 *
 * Matching is the inbox's own habit: case-insensitive over the title, the
 * subtitle and the last line. An empty query lists everything; a query with no
 * match returns empty groups - never the whole list dressed up as a result.
 */
export function paletteGroups(
  convs: readonly Conv[],
  query: string,
): PaletteGroups {
  const needle = query.trim().toLowerCase();
  const groups: PaletteGroups = { rooms: [], threads: [] };
  for (const conv of convs) {
    const haystack = `${conv.title} ${conv.subtitle} ${conv.lastText}`.toLowerCase();
    if (needle && !haystack.includes(needle)) continue;
    const entry: PaletteEntry = {
      id: conv.id,
      title: conv.title,
      subtitle: conv.subtitle,
      kind: conv.kind === "group" ? "room" : "thread",
      conv,
    };
    if (conv.kind === "group") groups.rooms.push(entry);
    else groups.threads.push(entry);
  }
  return groups;
}

/** The listbox order: rooms first, then threads - the order ArrowDown walks. */
export function flattenPalette(groups: PaletteGroups): PaletteEntry[] {
  return [...groups.rooms, ...groups.threads];
}

/**
 * Move the active option by `delta`, wrapping at both ends.
 *
 * Wrapping is right here (unlike the conversation list's Alt+Arrow): the
 * palette is a short, closed set and the operator expects Down from the last
 * row to return to the first.
 */
export function stepPaletteIndex(
  index: number,
  delta: 1 | -1,
  count: number,
): number {
  if (count <= 0) return 0;
  const here = Math.min(Math.max(index, 0), count - 1);
  return (here + delta + count) % count;
}
