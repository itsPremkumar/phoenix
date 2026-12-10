"use client";

// The Polls tab: the open room's durable polls with vote / close, and the
// creation form.
//
// The poll block moved here from the composer so one rail owns it. A failed
// read keeps the server's reason and offers Retry - it is never "no polls".

import { useState } from "react";
import { Plus } from "lucide-react";
import {
  closeRoomPoll,
  createRoomPoll,
  OPERATOR,
  voteRoomPoll,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { Badge, Btn, EmptyState, ErrorBox, SkeletonList, inputCls } from "@/components/ui";
import { railReadState } from "./context-rail";
import type { MessagesModel } from "./useMessagesWorkspace";

export function PollsPanel({ model }: { model: MessagesModel }) {
  const {
    loadPolls,
    pollBusy,
    pollOptions,
    pollQuestion,
    polls,
    pollsError,
    pollsLoading,
    sel,
    setError,
    setPollBusy,
    setPollOptions,
    setPollQuestion,
    setPolls,
  } = model;
  const [creating, setCreating] = useState(false);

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

  const vote = (pollId: string, index: number) => {
    setPollBusy(true);
    void voteRoomPoll(room, pollId, index, OPERATOR)
      .then((updated) => {
        if (updated) {
          setPolls((prev) => prev.map((row) => (row.id === updated.id ? updated : row)));
        }
      })
      .catch((e) => setError(errMsg(e)))
      .finally(() => setPollBusy(false));
  };

  const close = (pollId: string) => {
    void closeRoomPoll(room, pollId, OPERATOR)
      .then((updated) => {
        if (updated) {
          setPolls((prev) => prev.map((row) => (row.id === updated.id ? updated : row)));
        }
      })
      .catch((e) => setError(errMsg(e)));
  };

  const create = () => {
    const options = pollOptions
      .split(",")
      .map((part) => part.trim())
      .filter(Boolean);
    if (options.length < 2) {
      setError("A poll needs at least two options.");
      return;
    }
    setPollBusy(true);
    void createRoomPoll(room, pollQuestion.trim(), options, OPERATOR)
      .then((created) => {
        setPolls((prev) => [created, ...prev]);
        setPollQuestion("");
        setPollOptions("");
        setCreating(false);
      })
      .catch((e) => setError(errMsg(e)))
      .finally(() => setPollBusy(false));
  };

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
          {polls.map((poll) => {
            const counts = poll.options.map(
              (_, index) =>
                Object.values(poll.votes).filter((choice) => choice === index)
                  .length,
            );
            return (
              <div
                key={poll.id}
                className="rounded-lg border border-border/50 p-2 space-y-1"
              >
                <p className="text-xs font-semibold flex items-center gap-2">
                  {poll.question}
                  {poll.closed && <Badge tone="gray">closed</Badge>}
                </p>
                {poll.options.map((option, index) => (
                  <button
                    key={index}
                    type="button"
                    disabled={poll.closed || pollBusy}
                    onClick={() => vote(poll.id, index)}
                    className={`w-full text-left text-xs rounded-md border px-2 py-1 hover:bg-muted/40 disabled:opacity-50 cursor-pointer ${poll.votes[OPERATOR] === index ? "border-primary/60" : "border-border/50"}`}
                  >
                    {option}
                    <span className="ml-1 text-muted-foreground">
                      {counts[index]} vote{counts[index] === 1 ? "" : "s"}
                    </span>
                  </button>
                ))}
                <div className="flex items-center gap-2">
                  <span className="text-xs text-muted-foreground">
                    {Object.keys(poll.votes).length} voted · by {poll.created_by}
                  </span>
                  <span className="flex-1" />
                  {!poll.closed && (
                    <button
                      type="button"
                      onClick={() => close(poll.id)}
                      className="text-xs text-muted-foreground hover:text-foreground cursor-pointer"
                    >
                      Close poll
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {creating ? (
        <div className="rounded-xl border border-border/60 bg-card/40 p-2.5 space-y-2">
          <input
            value={pollQuestion}
            onChange={(e) => setPollQuestion(e.target.value)}
            placeholder="Ask the room…"
            aria-label="Poll question"
            className={inputCls}
          />
          <input
            value={pollOptions}
            onChange={(e) => setPollOptions(e.target.value)}
            placeholder="Option A, Option B, Option C"
            aria-label="Poll options, comma-separated"
            className={inputCls}
          />
          <div className="flex gap-2">
            <Btn
              variant="ghost"
              disabled={pollBusy || !pollQuestion.trim()}
              onClick={create}
            >
              Ask
            </Btn>
            <Btn variant="ghost" onClick={() => setCreating(false)}>
              Cancel
            </Btn>
          </div>
        </div>
      ) : (
        <Btn variant="ghost" onClick={() => setCreating(true)}>
          <Plus className="size-3.5" aria-hidden="true" /> New poll
        </Btn>
      )}
    </div>
  );
}
