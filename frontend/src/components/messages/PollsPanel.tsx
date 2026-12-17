"use client";

// The Polls tab: the open room's durable polls with vote / close, and the
// creation sheet.
//
// A failed read keeps the server's reason and offers Retry - it is never "no
// polls". Each poll is its own card with its own busy/error state, so one
// failed vote cannot replace the list with an error screen.

import { useState } from "react";
import { Plus } from "lucide-react";
import { Btn, EmptyState, ErrorBox, SkeletonList } from "@/components/ui";
import { railReadState } from "./context-rail";
import { PollCard } from "./PollCard";
import { PollComposer } from "./PollComposer";
import type { MessagesModel } from "./useMessagesWorkspace";

export function PollsPanel({ model }: { model: MessagesModel }) {
  const {
    closeRoomPoll,
    createRoomPoll,
    loadPolls,
    polls,
    pollsError,
    pollsLoading,
    sel,
    voteRoomPoll,
  } = model;
  const [composerOpen, setComposerOpen] = useState(false);

  if (!sel) return null;
  const room = sel.kind === "group" ? sel.name : null;

  if (!room) {
    return (
      <EmptyState
        title="Polls live in group rooms"
        hint="Open a group conversation to read its polls, vote, or ask a question."
      />
    );
  }

  const pollState = railReadState({
    error: pollsError,
    loading: pollsLoading,
    count: polls.length,
  });

  return (
    <div className="space-y-3">
      {pollState === "error" ? (
        <ErrorBox
          message={`Polls could not be read: ${pollsError ?? ""}`}
          onRetry={() => void loadPolls(room)}
        />
      ) : pollState === "loading" ? (
        <SkeletonList rows={2} />
      ) : pollState === "empty" ? (
        <EmptyState
          title="No polls yet"
          hint="Ask the room a question with two or more options."
        />
      ) : (
        <div className="space-y-2">
          {polls.map((poll) => (
            <PollCard
              key={poll.id}
              poll={poll}
              onVote={(choice) => voteRoomPoll(poll.id, choice)}
              onClose={() => closeRoomPoll(poll.id)}
            />
          ))}
        </div>
      )}

      {/* Creation is not a state of the list: the action stays reachable
          while the read is loading, failed or empty. */}
      <Btn variant="ghost" onClick={() => setComposerOpen(true)}>
        <Plus className="size-3.5" aria-hidden="true" /> New poll
      </Btn>

      <PollComposer
        key={room}
        open={composerOpen}
        onClose={() => setComposerOpen(false)}
        onCreate={(question, options) => createRoomPoll(question, options)}
      />
    </div>
  );
}
