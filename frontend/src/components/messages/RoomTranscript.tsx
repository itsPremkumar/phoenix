"use client";

// The open conversation's transcript: runs, bubbles, their actions and states.
// Moved verbatim from the Messages section.

import React from "react";
import {
  Check,
  CheckCheck,
  Copy,
  CornerUpLeft,
  Forward,
  Pencil,
  Pin,
  Smile,
  Trash2,
} from "lucide-react";
import { OPERATOR, REACTION_EMOJI, kindTone, senderColor, type ChatMsg, type RoomPoll } from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { createPluginCard, updatePluginCard } from "@/lib/kanban";
import { groupMessageRuns, roomBoardId, type MessageRun } from "@/lib/messages-view";
import { absoluteStamp } from "@/lib/time";
import { Btn, EmptyState, ErrorBox, Notice } from "@/components/ui";
import { Avatar } from "./Avatar";
import { BubbleAction } from "./shared";
import { PollCard } from "./PollCard";
import { interleavePollRuns } from "./poll-card";
import { targetIsOpen } from "./search";
import { isSystemNotice } from "./system-notice";
import type { MessagesModel } from "./useMessagesWorkspace";

/** One transcript row: a grouped run of messages, or a poll card. */
type TranscriptItem =
  | { kind: "run"; key: string; run: MessageRun<ChatMsg> }
  | { kind: "poll"; key: string; poll: RoomPoll };

export function RoomTranscript({ model }: { model: MessagesModel }) {
  const {
    activeCompany,
    activeConv,
    activeMsgs,
    activeProject,
    answerCard,
    atBottomRef,
    avatarByName,
    bottomRef,
    busyMsg,
    clearJumpTarget,
    closeRoomPoll,
    copied,
    dayLabel,
    editing,
    fmtTime,
    jumpTarget,
    loadPolls,
    onCopy,
    onReact,
    onSaveEdit,
    onTranscriptScroll,
    openRoom,
    polls,
    pollsError,
    quoted,
    reactingTo,
    roomRead,
    roomReadError,
    roomSearch,
    savingEdit,
    sel,
    setDeletingMsg,
    setEditing,
    setError,
    setForwarding,
    setForwardRoom,
    setReactingTo,
    setReplyTo,
    transcriptRef,
    voteRoomPoll,
  } = model;

  // ── Search-hit jump ──
  // A search hit carries a message id; this reveals it once (scroll plus a
  // short highlight), or says so when the loaded transcript does not contain
  // it. The hooks run before the `!sel` guard below so their order never
  // depends on whether a conversation is open.
  const [flash, setFlash] = React.useState<string | null>(null);
  const [jumpMiss, setJumpMiss] = React.useState<string | null>(null);
  // Confirmation for an action whose effect lands on another surface (the
  // kanban card). The board is a different view, so "nothing happened" and
  // "the card went to another board" looked identical without this.
  const [cardNotice, setCardNotice] = React.useState<string | null>(null);
  const openKey = sel
    ? `${sel.kind}:${sel.kind === "group" ? sel.name : sel.peer}`
    : "";

  // Navigating away ends any highlight or miss notice from the last room.
  React.useEffect(() => {
    setFlash(null);
    setJumpMiss(null);
    setCardNotice(null);
  }, [openKey]);

  // The card confirmation is transient: it reports where the card landed,
  // it is not a second status line for the room.
  React.useEffect(() => {
    if (!cardNotice) return;
    const timer = window.setTimeout(() => setCardNotice(null), 4000);
    return () => window.clearTimeout(timer);
  }, [cardNotice]);

  // The highlight is transient: it marks where the hit landed, it is not a
  // second selection.
  React.useEffect(() => {
    if (!flash) return;
    const timer = window.setTimeout(() => setFlash(null), 2600);
    return () => window.clearTimeout(timer);
  }, [flash]);

  React.useEffect(() => {
    if (!jumpTarget || !sel) return;
    if (!targetIsOpen(jumpTarget.target, sel)) return;
    // A group transcript arrives asynchronously; "not found" is only a fact
    // once the read has settled. A failed read still settles: the row may be
    // absent because the fetch failed, and the notice says it could not be
    // located rather than pretending it was seen.
    if (
      sel.kind === "group" &&
      roomRead?.state !== "ok" &&
      roomRead?.state !== "failed"
    )
      return;
    const rows = transcriptRef.current?.querySelectorAll<HTMLElement>(
      "[data-message-id]",
    );
    const row = rows
      ? Array.from(rows).find(
          (el) => el.dataset.messageId === jumpTarget.messageId,
        )
      : undefined;
    if (row) {
      // The operator asked for this row, not the newest one: keep the
      // auto-follow effect from pulling the viewport back to the bottom.
      atBottomRef.current = false;
      row.scrollIntoView({ behavior: "smooth", block: "center" });
      setFlash(jumpTarget.messageId);
      setJumpMiss(null);
    } else {
      setJumpMiss(jumpTarget.messageId);
    }
    clearJumpTarget();
  }, [jumpTarget, sel, roomRead?.state, clearJumpTarget, transcriptRef.current?.querySelectorAll, // The operator asked for this row, not the newest one: keep the
      // auto-follow effect from pulling the viewport back to the bottom.
      atBottomRef]);

  // The shell mounts this transcript only for an open conversation.
  if (!sel) return null;

  // The newest message, for the polite live region below. The transcript is a
  // scrolling region, not a live one: announcing the whole log on every change
  // would bury the one new line, so only this sentence is updated.
  const latestMessage = activeMsgs.at(-1);

  // Polls are room entities, not messages: they are merged into the flow by
  // their own timestamp, and hidden while a transcript search narrows it.
  const pollRoom = sel.kind === "group" ? sel.name : null;
  const showPolls = pollRoom !== null && !roomSearch.trim();
  const pollCards = showPolls ? polls : [];
  // The no-poll path is the original grouping untouched; with polls, each
  // message segment between them is grouped by the same run rule, so a poll
  // visibly breaks the run it lands in.
  const timeline: TranscriptItem[] =
    pollCards.length === 0
      ? groupMessageRuns(activeMsgs, (m) => dayLabel(m.at)).map((run, index) => ({
          kind: "run",
          key: `run-${index}`,
          run,
        }))
      : interleavePollRuns(activeMsgs, pollCards, (rows) =>
          groupMessageRuns(rows, (m) => dayLabel(m.at)),
        );

  let lastDay = "";

  return (
    <>
      <p
        className="sr-only"
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-message-live
      >
        {latestMessage
          ? `New message from ${latestMessage.sender}: ${latestMessage.content}`
          : ""}
      </p>
      {jumpMiss && (
        <div
          role="status"
          data-message-jump-miss
          className="shrink-0 mx-4 sm:mx-8 mt-3 px-3 py-2 rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 text-xs text-agent-status-attention flex items-start gap-2"
        >
          <span className="flex-1">
            The message this search hit pointed at is not in the loaded
            transcript, so it could not be located.
          </span>
          <button
            type="button"
            onClick={() => setJumpMiss(null)}
            className="underline shrink-0"
          >
            Dismiss
          </button>
        </div>
      )}
      {cardNotice && (
        <div
          role="status"
          data-kanban-card-notice
          className="shrink-0 mx-4 sm:mx-8 mt-3"
        >
          <Notice message={cardNotice} />
        </div>
      )}
              <div
                ref={transcriptRef}
                onScroll={onTranscriptScroll}
                className="flex-1 overflow-y-auto px-4 sm:px-8 py-4 space-y-1.5"
              >
                {pollRoom && pollsError && showPolls && (
                  <ErrorBox
                    message={`Polls could not be read: ${pollsError}`}
                    onRetry={() => void loadPolls(pollRoom)}
                  />
                )}
                {/* Three states. `activeMsgs` is `[]` for a FAILED read and
                    for a genuinely quiet room, so the empty state is gated on
                    the read having succeeded — otherwise a down Gateway or a
                    renamed route showed "No messages yet" for a room full of
                    history the client simply never fetched. */}
                {sel.kind === "group" && roomRead?.state === "failed" ? (
                  <div className="h-full flex items-center justify-center p-4">
                    <ErrorBox
                      message={`Could not read this room. This is a fetch failure, not an empty room. The server said: ${roomReadError ?? "no reason given"}`}
                      onRetry={() => {
                        if (sel.kind === "group") void openRoom(sel.name);
                      }}
                    />
                  </div>
                ) : sel.kind === "group" && roomRead?.state === "loading" ? (
                  <div className="h-full flex items-center justify-center">
                    <p className="text-xs text-muted-foreground">
                      Reading {sel.name}…
                    </p>
                  </div>
                ) : timeline.length === 0 ? (
                  <div className="h-full flex items-center justify-center">
                    <EmptyState
                      title="No messages yet"
                      hint="Say hello below — agents reply here and the run history stays attached."
                    />
                  </div>
                ) : (
                  /* Runs first, messages second: consecutive rows from one
                     author on one day are ONE utterance. `groupMessageRuns`
                     breaks on author, on day, and on a deleted row (a
                     tombstone renders as its own italic line, so sharing a
                     header with the message above it would imply the two were
                     written together). A poll between two rows breaks the run
                     for the same reason: it is a different thing on screen. */
                  timeline.map((item, ti) => {
                    if (item.kind === "poll") {
                      return (
                        <PollCard
                          key={item.key}
                          poll={item.poll}
                          onVote={(choice) =>
                            voteRoomPoll(item.poll.id, choice)
                          }
                          onClose={() => closeRoomPoll(item.poll.id)}
                        />
                      );
                    }
                    const run = item.run;
                    const showDay = Boolean(run.day) && run.day !== lastDay;
                    if (showDay) lastDay = run.day;
                    return (
                      <React.Fragment
                        key={`run-${ti}-${run.items[0]?.id ?? ti}`}
                      >
                          {showDay && (
                            <div className="flex justify-center py-2.5">
                              <span className="text-xs font-semibold px-3 py-1 rounded-full bg-muted/70 border border-border/50 text-muted-foreground">
                                {run.day}
                              </span>
                            </div>
                          )}
                          {/* Gap-0.5 inside a run against the scroller's
                            space-y-1.5 between them: the cluster is visibly one
                            block without drawing a box around it. The avatar in
                            the gutter repeats the sender the bubble already
                            names — a mark, never a second identity claim. */}
                          <div className="flex items-start gap-2">
                            {run.items[0] &&
                            run.items[0].sender !== OPERATOR &&
                            !isSystemNotice(run.items[0]) ? (
                              <Avatar
                                name={run.items[0].sender}
                                 avatar={avatarByName[run.items[0].sender] ?? null}
                                size="sm"
                                className="mt-1"
                              />
                            ) : null}
                            <div className="flex flex-col gap-0.5 flex-1 min-w-0">
                            {run.items.map((m, i) => {
                              const mine = m.sender === OPERATOR;
                              /* The sender is named on the run's first bubble
                               only — an agent answering six times in a row
                               used to print its name six times, which reads as
                               six speakers rather than one continuing one. */
                              const showSender = i === 0;
                              return (
                                <React.Fragment key={`${m.id}-${i}`}>
                                  {(() => {
                                    const dmMatch = m.content?.match(
                                      /^\[DM from ([^\]]+)\]\s*([\s\S]*)$/,
                                    );
                                    const isA2A = Boolean(dmMatch);
                                    const a2aSender = dmMatch
                                      ? dmMatch[1]
                                      : null;
                                    const cleanContent = dmMatch
                                      ? dmMatch[2]
                                      : m.content;
                                    /* A system/ack row is the host talking,
                                       not a participant: it stays in the
                                       transcript (search can land on it) as
                                       one compact notice, with no bubble and
                                       no per-message actions - there is no
                                       author to reply to, edit or delete. */
                                    if (isSystemNotice(m)) {
                                      return (
                                        <div
                                          data-message-id={m.id}
                                          data-system-notice
                                          role="note"
                                          className="flex items-baseline gap-2 rounded-md border-l-2 border-border/70 bg-muted/30 px-2 py-1 text-xs text-muted-foreground"
                                        >
                                          <span className="shrink-0 font-semibold uppercase tracking-wide">
                                            System
                                          </span>
                                          <span
                                            className="min-w-0 flex-1 truncate"
                                            title={cleanContent}
                                          >
                                            {cleanContent}
                                          </span>
                                          {m.at && (
                                            <span className="shrink-0 tabular-nums">
                                              {fmtTime(m.at)}
                                            </span>
                                          )}
                                        </div>
                                      );
                                    }
                                    const isEditing = editing?.id === m.id;
                                    const busy = !!busyMsg[m.id];
                                    const replyQuote = quoted(m);
                                    const reactions = m.reactions ?? {};
                                    const reactionEntries = Object.entries(
                                      reactions,
                                    ).filter(([, who]) => who.length > 0);

                                    return (
                                      <div
                                        className={`flex ${mine ? "justify-end" : "justify-start"} group/bubble`}
                                      >
                                        <div
                                          data-message-id={m.id}
                                          className={`max-w-[80%] sm:max-w-[70%] rounded-2xl px-3.5 py-2 elev-1 relative ${
                                            mine
                                              ? "bg-primary text-primary-foreground rounded-br-md"
                                              : isA2A
                                                ? "bg-card border border-agent-status-busy/40 rounded-bl-md"
                                                : "bg-card border border-border/60 rounded-bl-md"
                                          }${flash === m.id ? " ring-2 ring-primary/70 ring-offset-2 ring-offset-background" : ""}`}
                                        >
                                          {!mine && (showSender || isA2A) && (
                                            <div className="flex items-center gap-1.5 flex-wrap mb-0.5">
                                              {showSender && (
                                                <p
                                                  className="text-xs font-bold"
                                                  style={{
                                                    color: senderColor(
                                                      m.sender,
                                                    ),
                                                  }}
                                                >
                                                  {m.sender}
                                                </p>
                                              )}
                                              {/* Per-message provenance, so it stays on
                                                every row of the run even after the
                                                name above stopped repeating. */}
                                              {isA2A && (
                                                <span className="text-xs font-mono px-1 py-0.5 rounded bg-agent-status-busy/15 text-agent-status-busy">
                                                  ⚡ from @{a2aSender}
                                                </span>
                                              )}
                                            </div>
                                          )}

                                          {/* Forward provenance: stated, because a message
                                            that crossed rooms is a different claim
                                            from one authored here. */}
                                          {m.forwardedFrom && (
                                            <p
                                              className={`text-xs italic mb-1 ${mine ? "text-primary-foreground/75" : "text-muted-foreground"}`}
                                            >
                                              ↪ forwarded from #
                                              {m.forwardedFrom.room}
                                              {m.forwardedFrom.sender
                                                ? ` by ${m.forwardedFrom.sender}`
                                                : ""}
                                            </p>
                                          )}

                                          {/* Structured message cards: requests,
                                              handoffs, and reviews render as
                                              actionable cards, not prose — the
                                              verdict is a structured reply other
                                              agents consume programmatically. */}
                                          {(m.kind === "task_request" ||
                                            m.kind === "handoff" ||
                                            m.kind === "review") && (
                                            <div
                                              className={`mb-1.5 rounded-xl border p-2 space-y-1.5 ${
                                                mine
                                                  ? "border-primary-foreground/30 bg-primary-foreground/10"
                                                  : "border-primary/40 bg-primary/5"
                                              }`}
                                            >
                                              <p
                                                className={`text-xs font-bold uppercase tracking-wide ${
                                                  mine ? "text-primary-foreground/80" : "text-primary"
                                                }`}
                                              >
                                                {m.kind === "task_request"
                                                  ? "🧾 Task request"
                                                  : m.kind === "handoff"
                                                    ? "🤝 Handoff"
                                                    : "🔍 Review"}
                                              </p>
                                              <div className="flex items-center gap-1.5 flex-wrap">
                                                {m.kind === "review" ? (
                                                  <>
                                                    <button
                                                      type="button"
                                                      onClick={() =>
                                                                        void answerCard(m, "approve")
                                                      }
                                                      className="rounded-md border border-agent-status-online/50 px-2 py-0.5 text-xs text-agent-status-online hover:bg-agent-status-online/10 cursor-pointer"
                                                      onKeyDown={(event) => event.stopPropagation()}
                                                    >
                                                      Approve
                                                    </button>
                                                    <button
                                                      type="button"
                                                      onClick={() => void answerCard(m, "reject")}
                                                      className="rounded-md border border-destructive/50 px-2 py-0.5 text-xs text-destructive hover:bg-destructive/10 cursor-pointer"
                                                      onKeyDown={(event) => event.stopPropagation()}
                                                    >
                                                      Reject
                                                    </button>
                                                  </>
                                                ) : (
                                                  <>
                                                    <button
                                                      type="button"
                                                      onClick={() => void answerCard(m, "accept")}
                                                      className="rounded-md border border-agent-status-online/50 px-2 py-0.5 text-xs text-agent-status-online hover:bg-agent-status-online/10 cursor-pointer"
                                                      onKeyDown={(event) => event.stopPropagation()}
                                                    >
                                                      Accept
                                                    </button>
                                                    <button
                                                      type="button"
                                                      onClick={() => void answerCard(m, "decline")}
                                                      className="rounded-md border border-destructive/50 px-2 py-0.5 text-xs text-destructive hover:bg-destructive/10 cursor-pointer"
                                                      onKeyDown={(event) => event.stopPropagation()}
                                                    >
                                                      Decline
                                                    </button>
                                                  </>
                                                )}
                                              </div>
                                            </div>
                                          )}

                                          {/* A reply quotes its target. A target that is
                                            gone says so instead of rendering an empty
                                            quote box. */}
                                          {m.replyTo && (
                                            <div
                                              className={`text-xs mb-1 pl-2 border-l-2 rounded-r ${
                                                mine
                                                  ? "border-primary-foreground/50 text-primary-foreground/80"
                                                  : "border-primary/50 text-muted-foreground"
                                              }`}
                                            >
                                              {replyQuote ? (
                                                <>
                                                  <span className="font-bold">
                                                    {replyQuote.sender}
                                                  </span>
                                                  {": "}
                                                  {replyQuote.deleted ? (
                                                    <em>message deleted</em>
                                                  ) : (
                                                    replyQuote.content.slice(
                                                      0,
                                                      120,
                                                    )
                                                  )}
                                                </>
                                              ) : (
                                                <em>
                                                  original message not available
                                                </em>
                                              )}
                                            </div>
                                          )}

                                          {m.kind !== "discussion" && (
                                            <span
                                              className={`inline-block text-xs font-bold px-1.5 py-0.5 rounded-md mt-0.5 mb-1 ${kindTone(m.kind) === "green" ? "bg-agent-status-online/15 text-agent-status-online" : kindTone(m.kind) === "amber" ? "bg-agent-status-attention/15 text-agent-status-attention" : kindTone(m.kind) === "blue" ? "bg-primary/15 text-primary" : "bg-muted text-muted-foreground"}`}
                                            >
                                              {m.kind
                                                .replace(/_/g, " ")
                                                .toUpperCase()}
                                            </span>
                                          )}

                                          {m.deleted ? (
                                            <p
                                              className={`text-[13px] italic ${mine ? "text-primary-foreground/70" : "text-muted-foreground"}`}
                                            >
                                              This message was deleted.
                                            </p>
                                          ) : isEditing ? (
                                            <div className="space-y-1.5">
                                              <textarea
                                                value={editing.text}
                                                onChange={(e) =>
                                                  setEditing({
                                                    id: m.id,
                                                    text: e.target.value,
                                                  })
                                                }
                                                onKeyDown={(e) => {
                                                  if (
                                                    e.key === "Enter" &&
                                                    (e.metaKey || e.ctrlKey)
                                                  )
                                                    onSaveEdit(m.id);
                                                  if (e.key === "Escape") {
                                                    // The editor owns
                                                    // Escape: cancelling the
                                                    // edit must not clear the
                                                    // composer draft too.
                                                    e.stopPropagation();
                                                    setEditing(null);
                                                  }
                                                }}
                                                rows={3}
                                                aria-label="Edit message"
                                                className="w-full text-[13px] rounded-lg border border-border bg-background p-2 focus:outline-none focus:ring-1 focus:ring-primary/40"
                                              />
                                              <div className="flex items-center gap-2 justify-end">
                                                <Btn
                                                  variant="ghost"
                                                  onClick={() =>
                                                    setEditing(null)
                                                  }
                                                >
                                                  Cancel
                                                </Btn>
                                                <Btn
                                                  onClick={() =>
                                                    onSaveEdit(m.id)
                                                  }
                                                  disabled={
                                                    savingEdit ||
                                                    !editing.text.trim()
                                                  }
                                                >
                                                  {savingEdit
                                                    ? "Saving…"
                                                    : "Save"}
                                                </Btn>
                                              </div>
                                            </div>
                                          ) : (
                                            <p className="text-[13px] leading-relaxed whitespace-pre-wrap break-words">
                                              {cleanContent}
                                            </p>
                                          )}

                                          {/* Reactions render only what the server
                                            returned. An absent set renders nothing at
                                            all rather than an empty strip. */}
                                          {reactionEntries.length > 0 && (
                                            <div className="flex flex-wrap gap-1 mt-1.5">
                                              {reactionEntries.map(
                                                ([emoji, who]) => (
                                                  <button
                                                    key={emoji}
                                                    type="button"
                                                    onClick={() =>
                                                      onReact(m, emoji)
                                                    }
                                                    disabled={busy}
                                                    title={who.join(", ")}
                                                    aria-label={`${emoji} reacted by ${who.join(", ")}`}
                                                    className={`text-xs px-2 py-0.5 rounded-full border motion-safe:transition-colors motion-reduce:transition-none dur-fast disabled:opacity-50 ${
                                                      who.includes(OPERATOR)
                                                        ? "border-primary/60 bg-primary/15"
                                                        : "border-border/60 bg-muted/40 hover:bg-muted"
                                                    }`}
                                                  >
                                                    {emoji} {who.length}
                                                  </button>
                                                ),
                                              )}
                                            </div>
                                          )}

                                          {reactingTo === m.id &&
                                            !m.deleted && (
                                              <div className="flex flex-wrap gap-1 mt-1.5 p-1.5 rounded-lg bg-muted/60 border border-border/60">
                                                {REACTION_EMOJI.map((emoji) => (
                                                  <button
                                                    key={emoji}
                                                    type="button"
                                                    onClick={() =>
                                                      onReact(m, emoji)
                                                    }
                                                    disabled={busy}
                                                    aria-label={`React with ${emoji}`}
                                                    className="text-sm px-1 rounded hover:bg-muted disabled:opacity-50"
                                                  >
                                                    {emoji}
                                                  </button>
                                                ))}
                                              </div>
                                            )}

                                          <p
                                            className={`text-xs mt-1 flex items-center gap-1 justify-end ${mine ? "text-primary-foreground/70" : "text-muted-foreground"}`}
                                          >
                                            {/* Pin state comes from the server's
                                              `pinned` boolean — a pinned message
                                              must say so here, or the room's pin
                                              is invisible in the transcript. */}
                                            {m.pinned && (
                                              <span
                                                className="inline-flex items-center gap-0.5 text-agent-status-attention/90 font-medium"
                                                title="Pinned to this room"
                                              >
                                                <Pin
                                                  className="size-3"
                                                  aria-hidden="true"
                                                />
                                                pinned
                                              </span>
                                            )}
                                            {m.editedAt && !m.deleted && (
                                              <span
                                                title={`Edited ${absoluteStamp(m.editedAt) ?? ""}`}
                                              >
                                                edited
                                              </span>
                                            )}
                                            <span
                                              title={
                                                absoluteStamp(m.at) ??
                                                "no recorded time"
                                              }
                                            >
                                              {fmtTime(m.at)}
                                            </span>
                                            {mine &&
                                              !m.deleted &&
                                              (m.read ? (
                                                <CheckCheck className="size-3" />
                                              ) : (
                                                <Check className="size-3" />
                                              ))}
                                          </p>

                                          {/* Per-message actions. Hover-revealed on
                                            pointer devices, always present for keyboard
                                            and touch so the control is reachable.
                                            `max-w` + wrap on the strip: it is wider than a
                                            narrow bubble, and without a bound it spilled
                                            left over the bubble's own sender line. */}
                                          {!m.deleted && (
                                            <div className="flex flex-wrap justify-end gap-0.5 absolute -top-3 right-2 max-w-[calc(100%-0.5rem)] rounded-2xl border border-border/70 bg-popover/95 backdrop-blur px-1 py-0.5 elev-3 opacity-0 focus-within:opacity-100 group-hover/bubble:opacity-100 [@media(pointer:coarse)]:opacity-100 motion-safe:transition-opacity motion-reduce:transition-none">
                                              <BubbleAction
                                                title="Reply"
                                                onClick={() => setReplyTo(m)}
                                              >
                                                <CornerUpLeft
                                                  className="size-3"
                                                  aria-hidden="true"
                                                />
                                                <span className="sr-only">
                                                  Reply to {m.sender}
                                                </span>
                                              </BubbleAction>
                                              <BubbleAction
                                                title="React"
                                                onClick={() =>
                                                  setReactingTo((cur) =>
                                                    cur === m.id ? null : m.id,
                                                  )
                                                }
                                              >
                                                <Smile
                                                  className="size-3"
                                                  aria-hidden="true"
                                                />
                                                <span className="sr-only">
                                                  React to message from{" "}
                                                  {m.sender}
                                                </span>
                                              </BubbleAction>
                                              {sel.kind === "group" && (
                                                <>
                                                  <BubbleAction
                                                    title="Edit"
                                                    onClick={() =>
                                                      setEditing({
                                                        id: m.id,
                                                        text: m.content,
                                                      })
                                                    }
                                                  >
                                                    <Pencil
                                                      className="size-3"
                                                      aria-hidden="true"
                                                    />
                                                    <span className="sr-only">
                                                      Edit message from{" "}
                                                      {m.sender}
                                                    </span>
                                                  </BubbleAction>
                                                  <BubbleAction
                                                    title="Forward"
                                                    onClick={() => {
                                                      setForwarding(m);
                                                      setForwardRoom("");
                                                    }}
                                                  >
                                                    <Forward
                                                      className="size-3"
                                                      aria-hidden="true"
                                                    />
                                                    <span className="sr-only">
                                                      Forward message from{" "}
                                                      {m.sender}
                                                    </span>
                                                  </BubbleAction>
                                                  {sel?.kind === "group" && (
                                                    <BubbleAction
                                                      title="Make this a kanban card — the message becomes the card's description and evidence"
                                                      onClick={() => {
                                                        if (sel?.kind !== "group") return;
                                                        const roomName = sel.name;
                                                        const cardMsg = m;
                                                        // File the card where the room lives: a
                                                        // project-scoped room's company owns a board,
                                                        // and the card carries the project binding so
                                                        // the board's own filters find it.
                                                        const boardId = roomBoardId(
                                                          activeConv?.companyId ?? null,
                                                        );
                                                        void createPluginCard(boardId, {
                                                          title:
                                                            cardMsg.content.slice(0, 80) ||
                                                            `From #${roomName}`,
                                                          description: cardMsg.content,
                                                          status: "todo",
                                                          assignee: null,
                                                          project_id: activeConv?.projectId ?? null,
                                                          project_name: activeProject?.name ?? null,
                                                          company_id: activeConv?.companyId ?? null,
                                                        })
                                                          .then((created) =>
                                                            updatePluginCard(created.id, {
                                                              evidence: `#${roomName} · by ${cardMsg.sender} · ${cardMsg.id}`,
                                                            }),
                                                          )
                                                          .then(() => {
                                                            setError(null);
                                                            setCardNotice(
                                                              `Card created on ${
                                                                boardId === "default"
                                                                  ? "the shared board"
                                                                  : `${activeCompany?.name ?? boardId} board`
                                                              }${activeProject ? ` · ${activeProject.name}` : ""}.`,
                                                            );
                                                          })
                                                          .catch((e) =>
                                                            setError(errMsg(e)),
                                                          );
                                                      }}
                                                    >
                                                      <span
                                                        className="size-3 leading-none"
                                                        aria-hidden="true"
                                                      >
                                                        🗂
                                                      </span>
                                                      <span className="sr-only">
                                                        Make kanban card from message
                                                        from {m.sender}
                                                      </span>
                                                    </BubbleAction>
                                                  )}
                                                  <BubbleAction
                                                    title="Delete"
                                                    danger
                                                    onClick={() =>
                                                      setDeletingMsg(m)
                                                    }
                                                  >
                                                    <Trash2
                                                      className="size-3"
                                                      aria-hidden="true"
                                                    />
                                                    <span className="sr-only">
                                                      Delete message from{" "}
                                                      {m.sender}
                                                    </span>
                                                  </BubbleAction>
                                                </>
                                              )}
                                              <BubbleAction
                                                title={
                                                  copied === m.id
                                                    ? "Copied"
                                                    : "Copy"
                                                }
                                                onClick={() => onCopy(m)}
                                              >
                                                <Copy
                                                  className="size-3"
                                                  aria-hidden="true"
                                                />
                                                <span className="sr-only">
                                                  Copy message from {m.sender}
                                                </span>
                                              </BubbleAction>
                                            </div>
                                          )}
                                        </div>
                                      </div>
                                    );
                                  })()}
                                </React.Fragment>
                              );
                              })}
                            </div>
                          </div>
                        </React.Fragment>
                      );
                  })
                )}
                <div ref={bottomRef} />
              </div>
    </>
  );
}
