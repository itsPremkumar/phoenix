"use client";

// The open room's activity reads and the workspace's visibility-aware refresh
// poll.
//
// Moved verbatim out of `useMessagesWorkspace`. Presence ("who is enrolled")
// stays in its own hook; this one answers "what are they doing, and did they
// die?", plus the 10s workspace refresh that follows the window's visibility.

import { useEffect, useState } from "react";
import { roomActivity } from "@/lib/comm";
import { followVisibility } from "@/lib/visibility";
import type { Selection } from "./types";
import { useRoomRead } from "./use-room-read";

/** The workspace values the activity reads and the refresh poll depend on. */
export interface RoomActivityInput {
  /** The open conversation; activity is read for its group room. */
  sel: Selection | null;
  /** Whether live polling is on. */
  live: boolean;
}

/** Live activity for the open room, and the 10s refresh while the tab is visible. */
export function useRoomActivity({ sel, live }: RoomActivityInput) {
  /**
   * Live activity per room, kept apart from `membersByRoom` on purpose.
   * Presence says "who is enrolled"; activity says "what are they doing, and
   * did they die?". Merging them is what made a crashed agent indistinguishable
   * from a finished one, because both resolved to `idle`.
   *
   * A key that is absent means "not read yet" — which the panel renders as
   * *reading…*, never as an empty room. A failed read records its reason.
   */
  const [activityBusy, setActivityBusy] = useState(false);
  /** Older Gateways may lack the activity route, whose read reason stays visible per room. */
  const {
    byRoom: activityByRoom,
    errors: activityError,
    load: loadActivity,
    setByRoom: setActivityByRoom,
    setErrors: setActivityError,
  } = useRoomRead(roomActivity);

  // External sync: the open room's activity is read from the Gateway on open
  // and re-polled every 10s while the workspace is live; the poll is cleared
  // with the room, so a crash notice is at most one poll late - the same
  // latency the presence dots already have. It also pauses in a hidden tab and
  // re-reads immediately on show, so the first frame back is current.
  const activityRoom = sel?.kind === "group" ? sel.name : null;
  useEffect(() => {
    if (!activityRoom || !live) return;
    // External sync (Gateway): the read settles asynchronously, so its state
    // writes are the fetch's result, not render-derivable state.
    void loadActivity(activityRoom);
    return followVisibility(
      () => window.setInterval(() => void loadActivity(activityRoom), 10000),
      () => void loadActivity(activityRoom),
    );
  }, [activityRoom, live, loadActivity]);

  return {
    activityBusy,
    activityByRoom,
    activityError,
    activityRoom,
    loadActivity,
    setActivityBusy,
    setActivityByRoom,
    setActivityError,
  };
}

/** The values activity hands the workspace and the list model. */
export type RoomActivityApi = ReturnType<typeof useRoomActivity>;
