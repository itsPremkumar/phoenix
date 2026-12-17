// The composer diet: what stays in the core row and where everything else
// lives. Pure, so the test can drive the lists and the observe-only state
// without mounting React.
//
// The rule the composer must never break: in a room where the header proves
// you are not a participant, watching must not look like speaking. The state
// below is the one answer both the input and its notice read.

import { directFlow } from "./room-header";

/** The sentence an observer sees instead of a silent input. */
export const OBSERVE_ONLY_NOTICE = "Observe only - sending joins the room";

/**
 * The default row, exactly: the message field, @ mention, attach and send.
 *
 * Everything else - the message type, the room modes, the stream status, the
 * escalation and the transcript export - is one level down in the overflow,
 * and the project/company bindings are one level down in Attach context.
 */
export const COMPOSER_CORE_ROW = [
  "message",
  "mention",
  "attach",
  "send",
] as const;

export type ComposerCoreAction = (typeof COMPOSER_CORE_ROW)[number];

/** What the Attach context menu carries: the bindings and the details rail. */
export const COMPOSER_ATTACH_ACTIONS = ["project", "company", "details"] as const;

/** What the overflow carries: the type picker and every room tool. */
export const COMPOSER_OVERFLOW_ACTIONS = [
  "kind",
  "stream",
  "broadcast",
  "open",
  "escalate",
  "export",
] as const;

/** One open conversation, as the composer reads it. */
export interface ComposerStateInput {
  kind: "group" | "dm" | "link";
  messages: readonly { sender: string; to?: string | null }[];
  me: string;
  title: string;
}

/** The composer's honest state: whether you speak, and what it says. */
export interface ComposerState {
  observeOnly: boolean;
  notice: string | null;
  placeholder: string;
}

/**
 * Derive the composer's voice.
 *
 * A group or a Link thread is always yours to write in. A direct thread is
 * observe-only exactly when the header would say A2A - the same `directFlow`
 * rule, so the header and the composer can never disagree about who is in the
 * room.
 */
export function composerState(input: ComposerStateInput): ComposerState {
  const observeOnly =
    input.kind === "dm" && directFlow(input.messages, input.me) === "a2a";
  return {
    observeOnly,
    notice: observeOnly ? OBSERVE_ONLY_NOTICE : null,
    placeholder: observeOnly
      ? OBSERVE_ONLY_NOTICE
      : `Message ${input.kind === "group" ? "the group" : input.title}…`,
  };
}

/**
 * Insert `insert` at `caret`, clamped to the text.
 *
 * The @ button used to append at the end, so pressing it mid-sentence moved
 * the tag - and the operator's next words - away from where they were writing.
 * The returned caret follows the inserted text; an out-of-range offset is
 * clamped rather than trusted, because the draft may have changed since the
 * caret was recorded.
 */
export function insertAtCaret(
  text: string,
  caret: number,
  insert: string,
): { text: string; caret: number } {
  const at = Math.max(0, Math.min(caret, text.length));
  return {
    text: `${text.slice(0, at)}${insert}${text.slice(at)}`,
    caret: at + insert.length,
  };
}
