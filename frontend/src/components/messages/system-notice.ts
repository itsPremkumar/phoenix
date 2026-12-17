// System-authored transcript rows are notices, not messages.
//
// The host writes a `system_ack` row when a bot acknowledges a mention
// ("@operator Acknowledged by @researcher-bot…"), and `system` for its other
// own-voice lines. They belong in the transcript - they are part of the room's
// history and a search hit can point at one - but they have no author to
// reply to, react to, edit, forward or delete. Rendering them as ordinary
// bubbles put a hover toolbar of actions that cannot succeed over a sentence
// nobody wrote.
//
// Pure and dependency-free so the classification is driven by a test.

/** Kinds the host writes as its own voice, lowercased. */
const SYSTEM_KINDS: ReadonlySet<string> = new Set(["system_ack", "system"]);

/** True when a transcript row is a system notice rather than a message. */
export function isSystemNotice(row: { kind?: string | null }): boolean {
  const kind = (row.kind ?? "").trim().toLowerCase();
  return SYSTEM_KINDS.has(kind);
}
