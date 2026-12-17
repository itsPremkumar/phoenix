/**
 * Draft decisions shared by the `/` palette and the send path.
 *
 * The palette used to own Enter unconditionally: with a row highlighted it
 * rewrote the whole draft to the bare row command, so
 * `/bot:create helper-bot Helps with small tasks` became `/bot:create ` and
 * the arguments never reached the server (D-24). A draft that already carries
 * arguments is a command LINE to submit, not a token to complete, so the
 * decision lives here as a pure predicate instead of inside the key handler.
 */

/** One `/` draft, split at the first whitespace run. */
export interface ParsedSlashDraft {
  /** The command token, e.g. `/bot:create`. */
  command: string;
  /** Everything after it, whitespace-collapsed, e.g. `helper-bot Helps`. */
  args: string;
}

/** Collapse whitespace runs and trim, so ` /goal  create ` parses like `/goal create`. */
export function normaliseSlashDraft(draft: string): string {
  return draft.replace(/\s+/g, " ").trim();
}

/**
 * Parse a draft as a `/` command line.
 *
 * Returns `null` for a draft that is not a slash command at all: the palette is
 * only applicable to `/` tokens, and a plain sentence must never be read as a
 * command with arguments. The command token is returned verbatim (case and
 * spelling included) because the server, not the composer, owns aliases and
 * canonicalisation.
 */
export function parseSlashDraft(draft: string): ParsedSlashDraft | null {
  const text = normaliseSlashDraft(draft);
  if (!text.startsWith("/")) return null;
  const space = text.indexOf(" ");
  if (space === -1) return { command: text, args: "" };
  return { command: text.slice(0, space), args: text.slice(space + 1).trim() };
}

/**
 * Whether the draft is a command plus arguments rather than one command token.
 *
 * This is the Enter decision in the palette: while the draft is still a single
 * token, accepting a row is a completion; once arguments are present,
 * accepting would discard them, so the line is submitted intact instead.
 * A trailing space is not an argument (`/bot:create ` still completes), and a
 * draft that is not a slash command is never treated as one.
 */
export function hasSlashArguments(draft: string): boolean {
  const parsed = parseSlashDraft(draft);
  return parsed !== null && parsed.args.length > 0;
}
