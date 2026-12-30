"use client";

// The open room's live stream subscription and its typing state.
//
// Moved verbatim out of `useMessagesWorkspace`, which calls this hook at the
// position the subscription effect used to occupy. The hook owns the stream
// status, the typing indicator and its auto-clear timer; the workspace keeps
// the selection, the poll list and the room reads the stream triggers.

import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useEffect,
  useRef,
  useState,
} from "react";
import { objectOr, text } from "@/lib/api-envelope";
import { OPERATOR, type RoomPoll, subscribeRoomEvents } from "@/lib/comm";
import { skipFirstOpen } from "@/lib/sse-channel";
import { TYPING_CLEAR_MS } from "@/lib/timings";
import type { Selection } from "./types";

/**
 * The `data` block of a typing frame. `is_typing` is the one key read; the
 * index signature keeps any other frame key readable.
 */
interface TypingFrameData {
  is_typing?: unknown;
  [key: string]: unknown;
}

/** The workspace values the room subscription reads and writes. */
export interface RoomSseInput {
  /** The open conversation; the subscription follows it. */
  sel: Selection | null;
  /** Re-read the open room after a stream frame. */
  openRoom: (name: string) => Promise<void>;
  /** Re-read the open room's polls after a poll frame. */
  loadPolls: (name: string) => Promise<void>;
  /**
   * Which room the poll list belongs to; guards responses across switches.
   *
   * A ref shared with the poll hook, not a render input: its `.current` is
   * read and written by the subscription below, so the ref is deliberately
   * not an effect dependency (its identity never changes).
   */
  pollsRoom: RefObject<string | null>;
  /** The open room's durable polls and their read state. */
  setPolls: Dispatch<SetStateAction<RoomPoll[]>>;
  setPollsError: Dispatch<SetStateAction<string | null>>;
  setPollsLoading: Dispatch<SetStateAction<boolean>>;
}

/** The open room's stream status and who is typing in it right now. */
export function useRoomSse({
  sel,
  openRoom,
  loadPolls,
  // The boundary keeps the prop name; locally it is a ref, and the `Ref`
  // suffix is what tells the compiler it is a ref - mutable across renders,
  // never a dependency.
  pollsRoom: pollsRoomRef,
  setPolls,
  setPollsError,
  setPollsLoading,
}: RoomSseInput) {
  /** Live-stream state for the open room: the status is the single source. */
  const [roomStreamStatus, setRoomStreamStatus] = useState<"connecting" | "online" | "offline">(
    "offline",
  );
  const roomLive = roomStreamStatus === "online";
  /** Who is typing in the open room right now (live SSE + TTL). */
  const [typingWho, setTypingWho] = useState<string | null>(null);
  /** Typing indicator's auto-clear timer. */
  const typingTimer = useRef<number | null>(null);

  /**
   * Live room delivery: messages, edits, reactions, membership, typing and
   * poll changes stream in over SSE. Durable history stays in the tables —
   * this only makes an open room reflect them the moment they happen. A
   * `resync` frame re-reads the room. There is no poll of the open transcript:
   * when the stream is offline the composer says so and offers a refresh.
   */
  useEffect(() => {
    const current = sel;
    if (current?.kind !== "group") {
      pollsRoomRef.current = null;
      // External sync (SSE): leaving the room drops its Gateway poll
      // snapshot; the subscription below owns the poll list while open.
      setPolls([]);
      setPollsError(null);
      setPollsLoading(false);
      return;
    }
    const name = current.name;
    if (pollsRoomRef.current !== name) {
      pollsRoomRef.current = name;
      setPolls([]);
      setPollsError(null);
    }
    let lastLoad = 0;
    const reloadRoom = () => {
      const now = Date.now();
      if (now - lastLoad < 1500) return;
      lastLoad = now;
      void openRoom(name);
    };
    // onReopen fires on the subscription's first open too, and openRoom
    // already read the room when it was opened; only an actual reconnect
    // needs the refetch.
    const reloadAfterReconnect = skipFirstOpen(reloadRoom);
    const close = subscribeRoomEvents(
      name,
      (event) => {
        const kind = text(event["type"]);
        if (kind === "resync") {
          reloadRoom();
          return;
        }
        if (kind === "typing") {
          const actor = text(event["actor"]);
          if (actor && actor !== OPERATOR) {
            // The frame is {type:"typing", actor, data:{is_typing}}. A
            // retraction is the actor saying they stopped; showing them for
            // another 3 seconds contradicts it. Only an explicit false
            // retracts - a legacy frame without the field still means typing.
            const payload: TypingFrameData = objectOr(event["data"]);
            const isTyping = payload.is_typing;
            if (isTyping === false) {
              setTypingWho((prev) => (prev === actor ? null : prev));
              if (typingTimer.current) {
                window.clearTimeout(typingTimer.current);
                typingTimer.current = null;
              }
            } else {
              setTypingWho(actor);
              if (typingTimer.current) window.clearTimeout(typingTimer.current);
              typingTimer.current = window.setTimeout(() => setTypingWho(null), TYPING_CLEAR_MS);
            }
          }
          return;
        }
        if (kind === "poll" || kind === "poll_vote" || kind === "poll_closed") {
          void loadPolls(name);
          return;
        }
        reloadRoom();
      },
      setRoomStreamStatus,
      reloadAfterReconnect,
    );
    void loadPolls(name);
    return () => {
      close();
      // The typing auto-clear is this subscription's timer: release it with
      // the subscription, and clear the indicator it would have cleared, so
      // neither the ref nor a stale "is typing" outlives the effect.
      if (typingTimer.current) {
        window.clearTimeout(typingTimer.current);
        typingTimer.current = null;
        setTypingWho(null);
      }
      setRoomStreamStatus("offline");
    };
  }, [sel, loadPolls, openRoom, setPolls, setPollsError, setPollsLoading]);

  return {
    roomStreamStatus,
    setRoomStreamStatus,
    roomLive,
    typingWho,
    setTypingWho,
    typingTimer,
  };
}
