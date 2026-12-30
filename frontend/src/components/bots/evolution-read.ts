/**
 * Settling helpers for the evolution ledger's two independent reads.
 *
 * `BotEvolutionPanel` reads soul proposals and soul revisions separately. When
 * one of them fails, folding it into `[]` is the same lie the rest of the bot
 * detail page exists to avoid: the panel would print "No proposals yet" over a
 * read that never answered. These helpers keep "the server sent an empty list"
 * apart from "the read failed", so the panel can say which one happened.
 *
 * The row readers at the bottom replace the panel's `as` casts: each field is
 * read explicitly, so an absent or mistyped one stays absent instead of being
 * promised by a type assertion and crashing (or inventing a value) at render.
 */

import { asRecord, optNum, optStr } from "@/lib/api-envelope";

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
 * The rows of a `{data: [...]}` ledger envelope, as the server sent them.
 *
 * A 200 without a `data` list is an unreadable answer, not an empty ledger:
 * throwing here turns it into the same failed-read state a rejection gets,
 * instead of rendering it as "no proposals yet". The rows stay `unknown[]` -
 * a row reader is the only thing that turns one into a typed row.
 */
export function ledgerRows(body: unknown): unknown[] {
  const record = asRecord(body);
  const list = record === null ? null : record["data"];
  if (!Array.isArray(list)) throw new Error("the Gateway sent no list for this section");
  return list;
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

/* ---------------------------------------------------------------------- */
/* Typed rows (the readers that replace the panel's `as` casts)            */
/* ---------------------------------------------------------------------- */

/** One soul proposal, as `GET /bots/{name}/profile/proposals` answers it. */
export interface SoulProposal {
  id: string;
  bot_id: string;
  /** Null when the route did not report the version it was drafted from. */
  base_version: number | null;
  proposed_soul: string | null;
  rationale: string;
  evidence: string | null;
  proposer: string | null;
  /** The server's state word, verbatim; null when it sent none. */
  state: string | null;
  reviewer: string | null;
  review_note: string | null;
  created_at: string;
  reviewed_at: string | null;
}

/** One soul revision, as `GET /bots/{name}/profile/revisions` answers it. */
export interface SoulRevision {
  /** Null when the route did not number the revision. */
  revision: number | null;
  soul: string | null;
  source: string;
  author: string;
  note: string | null;
  created_at: string;
}

/** Map one proposal row (exported for tests). */
export function soulProposalFrom(value: unknown): SoulProposal {
  const row = asRecord(value) ?? {};
  return {
    id: optStr(row["id"]) ?? "",
    bot_id: optStr(row["bot_id"]) ?? "",
    base_version: optNum(row["base_version"]),
    proposed_soul: optStr(row["proposed_soul"]),
    rationale: optStr(row["rationale"]) ?? "",
    evidence: optStr(row["evidence"]),
    proposer: optStr(row["proposer"]),
    state: optStr(row["state"]),
    reviewer: optStr(row["reviewer"]),
    review_note: optStr(row["review_note"]),
    created_at: optStr(row["created_at"]) ?? "",
    reviewed_at: optStr(row["reviewed_at"]),
  };
}

/** Map one revision row (exported for tests). */
export function soulRevisionFrom(value: unknown): SoulRevision {
  const row = asRecord(value) ?? {};
  return {
    revision: optNum(row["revision"]),
    soul: optStr(row["soul"]),
    source: optStr(row["source"]) ?? "not reported",
    author: optStr(row["author"]) ?? "not reported",
    note: optStr(row["note"]),
    created_at: optStr(row["created_at"]) ?? "",
  };
}

/** The proposal list of one ledger answer; throws when no list was sent. */
export function proposalRows(body: unknown): SoulProposal[] {
  return ledgerRows(body).map(soulProposalFrom);
}

/** The revision list of one ledger answer; throws when no list was sent. */
export function revisionRows(body: unknown): SoulRevision[] {
  return ledgerRows(body).map(soulRevisionFrom);
}

/** What a proposal's evidence JSON can contribute to the card. */
export interface ProposalEvidence {
  runs: number | null;
  errors: number | null;
  suggestedSkills: string[];
}

/**
 * Parse the evidence blob without trusting it.
 *
 * It is server-stored free text: it may be absent, not JSON, a JSON scalar, or
 * carry fields of the wrong type. Each field is read on its own, so one bad
 * entry never discards the ones that did parse - and nothing is invented from
 * a plausible key.
 */
export function parseEvidence(evidence: string | null): ProposalEvidence {
  const empty: ProposalEvidence = { runs: null, errors: null, suggestedSkills: [] };
  if (evidence === null) return empty;
  let parsed: unknown;
  try {
    parsed = JSON.parse(evidence);
  } catch {
    return empty;
  }
  const record = asRecord(parsed);
  if (record === null) return empty;
  const skills: unknown[] = Array.isArray(record["suggested_skills"])
    ? record["suggested_skills"]
    : [];
  return {
    runs: optNum(record["runs"]),
    errors: optNum(record["errors"]),
    suggestedSkills: skills.flatMap((entry: unknown) => {
      const row = asRecord(entry);
      const name = row === null ? null : optStr(row["name"]);
      return name === null || name === "" ? [] : [name];
    }),
  };
}
