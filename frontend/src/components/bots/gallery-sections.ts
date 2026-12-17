/**
 * Section filing for `BotGallery`.
 *
 * The per-bot section picker used to offer "+ New section" as a plain
 * `<option value="New section">`, so choosing it filed the bot under a section
 * literally named "New section" - a create action that only wrote junk data,
 * with no way to rename it afterwards. The option is now a sentinel that opens
 * a naming input, and these helpers keep the sentinel from ever becoming a
 * stored section name.
 */

/** The picker value that opens the naming input instead of filing the bot. */
export const NEW_SECTION_OPTION = "__new__";

/**
 * The section name to store for a typed draft, or `null` when there is none.
 *
 * A blank draft is a cancel, and the sentinel is a control value, never a
 * name - even if it is somehow typed into the input.
 */
export function namedSection(raw: string): string | null {
  const name = raw.trim();
  if (!name || name === NEW_SECTION_OPTION) return null;
  return name;
}

/** The sections map after filing one bot, or clearing its section. */
export function filedSections(
  current: Record<string, string>,
  botName: string,
  section: string,
): Record<string, string> {
  const next = { ...current };
  const name = namedSection(section);
  if (name === null) delete next[botName];
  else next[botName] = name;
  return next;
}
