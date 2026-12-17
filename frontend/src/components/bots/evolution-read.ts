/**
 * Settling helpers for the evolution ledger's two independent reads.
 *
 * `BotEvolutionPanel` reads soul proposals and soul revisions separately. When
 * one of them fails, folding it into `[]` is the same lie the rest of the bot
 * detail page exists to avoid: the panel would print "No proposals yet" over a
 * read that never answered. These helpers keep "the server sent an empty list"
 * apart from "the read failed", so the panel can say which one happened.
 */

/** One settled ledger read: the rows when it answered, the reason when it did not. */
export interface LedgerRead<T> {
  /** The list the server sent, or `null` when the read did not answer. */
  rows: T[] | null;
  /** The server's own reason, or `null` when the read answered. */
  error: string | null;
}

function reasonOf(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  return String(error);
}

/**
 * The rows of a `{data: [...]}` ledger envelope.
 *
 * A 200 without a `data` list is an unreadable answer, not an empty ledger:
 * throwing here turns it into the same failed-read state a rejection gets,
 * instead of rendering it as "no proposals yet".
 */
export function ledgerRows<T>(body: { data?: T[] }): T[] {
  if (!Array.isArray(body.data)) throw new Error("the Gateway sent no list for this section");
  return body.data;
}

/** Map a `Promise.allSettled` entry onto a `LedgerRead`, never dropping a rejection. */
export function ledgerRead<T>(result: PromiseSettledResult<T[]>): LedgerRead<T> {
  if (result.status === "fulfilled") return { rows: result.value, error: null };
  return { rows: null, error: reasonOf(result.reason) };
}

/**
 * Whether the ledger may claim it has nothing to show.
 *
 * Only when BOTH reads answered with empty lists. A failed read is unknown, so
 * it can never be counted as empty - that is the difference between "this bot
 * has no proposals" and "we could not find out".
 */
export function ledgerIsEmpty(
  proposals: LedgerRead<unknown>,
  revisions: LedgerRead<unknown>,
): boolean {
  return (
    proposals.rows !== null &&
    revisions.rows !== null &&
    proposals.rows.length === 0 &&
    revisions.rows.length === 0
  );
}
