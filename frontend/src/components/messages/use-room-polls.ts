"use client";

// The open room's durable polls: the guarded list read, the shared action
// factory and the one creation path.
//
// Moved verbatim out of `useMessagesWorkspace`. The room subscription
// (use-room-sse.ts) still re-reads this list on poll frames and resets it when
// the open room changes, so the hook exposes those internals beside the model
// keys it owns.

import { useCallback, useMemo, useRef, useState } from "react";
import {
  listRoomPolls,
  createRoomPoll as createRoomPollRequest,
  voteRoomPoll as voteRoomPollRequest,
  closeRoomPoll as closeRoomPollRequest,
  OPERATOR,
  type RoomPoll,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { createPollActions } from "./poll-actions";
import { validatePollDraft } from "./poll-card";
import type { Selection } from "./types";

/** The workspace values the poll list and its actions read. */
export interface RoomPollsInput {
  /** The open conversation; polls live in its group room. */
  sel: Selection | null;
}

/** The open room's polls: the model keys, and the internals the stream needs. */
export function useRoomPolls({ sel }: RoomPollsInput) {
  /** The open room's durable polls. */
  const [polls, setPolls] = useState<RoomPoll[]>([]);
  // A failed read is NOT "no polls". Keep the server's reason (or the
  // transport's) so an empty list is never presented as an empty room.
  const [pollsError, setPollsError] = useState<string | null>(null);
  /** Which room the poll list belongs to; guards responses across switches. */
  const pollsRoom = useRef<string | null>(null);
  const applyPolls = useCallback((name: string, rows: RoomPoll[]) => {
    if (pollsRoom.current !== name) return;
    setPolls(rows);
    setPollsError(null);
  }, []);
  const failPolls = useCallback((name: string, cause: unknown) => {
    if (pollsRoom.current !== name) return;
    setPollsError(errMsg(cause));
  }, []);
  // An unread list is not an empty one: the Polls tab shows a skeleton while
  // this is true and only claims "no polls yet" once the read answered.
  const [pollsLoading, setPollsLoading] = useState(false);
  /**
   * Read one room's polls.
   *
   * The one path used by the room switch, the poll stream frames and the tab's
   * Retry, so a failure is recorded with its reason in every case. The
   * `pollsRoom` guard makes a superseded answer a no-op.
   */
  const loadPolls = useCallback(async (name: string) => {
    if (pollsRoom.current !== name) return;
    setPollsLoading(true);
    try {
      const rows = await listRoomPolls(name);
      applyPolls(name, rows);
    } catch (cause) {
      failPolls(name, cause);
    } finally {
      if (pollsRoom.current === name) setPollsLoading(false);
    }
  }, [applyPolls, failPolls]);

  /**
   * The one path a poll mutation takes.
   *
   * Both the transcript card and the Polls tab call these actions; the factory
   * dedupes a poll already in flight, so one vote is one request no matter
   * which surface (or how many clicks) asked for it.
   */
  const pollActions = useMemo(
    () =>
      createPollActions({
        vote: voteRoomPollRequest,
        close: closeRoomPollRequest,
      }),
    [],
  );
  /** One creation at a time: the button disables, and this guard is the race. */
  const pollCreateInFlight = useRef(false);
  const applyPollUpdate = (updated: RoomPoll) => {
    setPolls((prev) =>
      prev.map((row) => (row.id === updated.id ? updated : row)),
    );
  };

  /** Create in the open room; rejects with the validation or server reason. */
  const createRoomPoll = async (
    question: string,
    options: string[],
  ): Promise<RoomPoll> => {
    if (sel?.kind !== "group") {
      throw new Error("Polls live in group rooms.");
    }
    const draft = validatePollDraft(question, options);
    if (!draft.ok) throw new Error(draft.reason);
    if (pollCreateInFlight.current) {
      throw new Error("A poll is already being created.");
    }
    const room = sel.name;
    pollCreateInFlight.current = true;
    try {
      const created = await createRoomPollRequest(
        room,
        draft.question,
        draft.options,
        OPERATOR,
      );
      setPolls((prev) => [
        created,
        ...prev.filter((row) => row.id !== created.id),
      ]);
      return created;
    } finally {
      pollCreateInFlight.current = false;
    }
  };

  /**
   * The one sentence for a poll action that lost a race.
   *
   * The factory already refuses the second call; swallowing that answer would
   * let the UI report success for a request that never left, so both handlers
   * reject with this reason and the card (vote) or confirm dialog (close)
   * renders it inline.
   */
  const POLL_BUSY_REASON =
    "This poll is still updating. Try again in a moment.";

  const voteRoomPoll = async (pollId: string, choice: number): Promise<void> => {
    if (sel?.kind !== "group") return;
    const result = await pollActions.vote(sel.name, pollId, choice, OPERATOR);
    if (!result.ran) throw new Error(POLL_BUSY_REASON);
    if (result.poll) applyPollUpdate(result.poll);
  };

  const closeRoomPoll = async (pollId: string): Promise<void> => {
    if (sel?.kind !== "group") return;
    const result = await pollActions.close(sel.name, pollId, OPERATOR);
    if (!result.ran) throw new Error(POLL_BUSY_REASON);
    if (result.poll) applyPollUpdate(result.poll);
  };

  return {
    exposed: {
      polls,
      pollsError,
      pollsLoading,
      loadPolls,
      createRoomPoll,
      voteRoomPoll,
      closeRoomPoll,
      setPolls,
    },
    internal: {
      pollsRoom,
      setPollsError,
      setPollsLoading,
    },
  };
}
