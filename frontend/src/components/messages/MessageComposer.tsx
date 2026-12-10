"use client";

// The composer footer: polls, room modes, forwarding, reply and tag strips, the
// @ palette and the input row. Moved verbatim from the Messages section.

import {
  AtSign,
  Loader2,
  RadioTower,
  Reply,
  Send,
  Users,
  X,
} from "lucide-react";
import {
  DM_MESSAGE_KINDS,
  MESSAGE_KINDS,
  OPERATOR,
  closeRoomPoll,
  createRoomPoll,
  escalateRoom,
  listRoomPolls,
  senderColor,
  setRoomMode,
  voteRoomPoll,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { countMentionTokens } from "@/lib/agent-mentions";
import { Badge, Btn, inputCls } from "@/components/ui";
import { initials } from "./shared";
import type { MessagesModel } from "./useMessagesWorkspace";

export function MessageComposer({ model }: { model: MessagesModel }) {
  const {
    activeMention,
    activeTitle,
    applyPolls,
    chooseMention,
    draft,
    failPolls,
    forwarding,
    forwardingBusy,
    forwardRoom,
    kind,
    live,
    mentionFilter,
    mentionRows,
    onComposerKeyDown,
    onForward,
    pollBusy,
    pollOptions,
    pollQuestion,
    polls,
    pollsError,
    pollsOpen,
    replyTo,
    roomMsgs,
    rooms,
    roomStreamStatus,
    roster,
    sections,
    sel,
    send,
    sending,
    serverPreviewError,
    setCaret,
    setDraft,
    setError,
    setForwarding,
    setForwardRoom,
    setKind,
    setMentionDismissed,
    setMentionIndex,
    setPollBusy,
    setPollOptions,
    setPollQuestion,
    setPolls,
    setPollsOpen,
    setReplyTo,
    tagStrip,
    tagStripFromMirror,
    tagStripFromRoom,
    typingWho,
  } = model;

  // The shell mounts this composer only for an open conversation.
  if (!sel) return null;

  return (
              <footer className="shrink-0 p-3 border-t border-border/60 bg-card/40">
                <div className="max-w-3xl mx-auto space-y-2">
                  {/* Forwarding target picker. Named before the post so it is
                    obvious what "forward" means — the destination room is
                    typed, never guessed from the first room in the list. */}
                  {forwarding && (
                    <div className="rounded-xl border border-border/60 bg-card p-2.5 space-y-2">
                      <p className="text-xs font-semibold">
                        Forward to another group — from {forwarding.sender}
                      </p>
                      <p className="text-xs text-muted-foreground line-clamp-2">
                        {forwarding.deleted
                          ? "This message was deleted."
                          : forwarding.content}
                      </p>
                      <div className="flex items-center gap-2">
                        <input
                          value={forwardRoom}
                          onChange={(e) => setForwardRoom(e.target.value)}
                          placeholder="target-group"
                          aria-label="Target group name"
                          className={inputCls}
                        />
                        <Btn
                          onClick={onForward}
                          disabled={!forwardRoom.trim() || forwardingBusy}
                        >
                          {forwardingBusy ? "Forwarding…" : "Forward"}
                        </Btn>
                        <Btn
                          variant="ghost"
                          onClick={() => setForwarding(null)}
                        >
                          Cancel
                        </Btn>
                      </div>
                      {rooms.length > 0 && (
                        <p className="text-xs text-muted-foreground">
                          Existing groups:{" "}
                          {rooms
                            .filter(
                              (r) =>
                                r.name !==
                                (sel?.kind === "group" ? sel.name : null),
                            )
                            .map((r) => r.name)
                            .slice(0, 8)
                            .join(", ") || "none yet"}
                        </p>
                      )}
                    </div>
                  )}

                  {/* The reply strip. Dismissing it drops the pending reply so
                    the next send is not silently attached to it. */}
                  {replyTo && (
                    <div className="flex items-start gap-2 rounded-xl border border-primary/40 bg-primary/5 px-2.5 py-2">
                      <Reply
                        className="size-3.5 text-primary mt-0.5 shrink-0"
                        aria-hidden="true"
                      />
                      <div className="flex-1 min-w-0">
                        <p className="text-xs font-semibold text-primary">
                          Replying to {replyTo.sender}
                        </p>
                        <p className="text-xs text-muted-foreground line-clamp-2">
                          {replyTo.content}
                        </p>
                      </div>
                      <button
                        type="button"
                        onClick={() => setReplyTo(null)}
                        className="p-1 rounded hover:bg-muted text-muted-foreground"
                        aria-label="Cancel reply"
                      >
                        <X className="size-3.5" aria-hidden="true" />
                      </button>
                    </div>
                  )}

                  {/* The tag strip. A tag that addresses nobody is silent by
                      construction — the server resolves an unknown handle to
                      nothing rather than a near match — so the resolution is
                      previewed here, before the only moment it can still be
                      fixed. Chips carry the exact reason, never a generic
                      "invalid". */}
                  {countMentionTokens(draft) > 0 && (
                    <div className="flex flex-wrap items-center gap-1 rounded-xl border border-border/60 bg-muted/30 px-2.5 py-1.5">
                      <span
                        className="text-xs font-bold uppercase tracking-wide text-muted-foreground mr-0.5"
                        title={
                          sel.kind === "group"
                            ? "Resolved by this room's server preview"
                            : "Resolved by the local roster mirror — the server decides at send"
                        }
                      >
                        Tags address
                      </span>
                      {(tagStrip?.resolvedHandles ?? []).map((handle) => (
                        <span
                          key={handle}
                          className="inline-flex items-center gap-0.5 text-xs font-semibold rounded-full bg-primary/10 text-primary px-2 py-0.5"
                        >
                          <AtSign className="size-2.5" aria-hidden="true" />
                          {handle}
                        </span>
                      ))}
                      {(tagStrip?.unresolved ?? []).map((u) => (
                        <span
                          key={u.raw}
                          title={u.reason}
                          className="inline-flex items-center gap-0.5 text-xs font-semibold rounded-full bg-destructive/10 text-destructive px-2 py-0.5"
                        >
                          {u.raw} — addresses nobody: {u.reason}
                        </span>
                      ))}
                      {sel.kind === "group" && !tagStrip && !serverPreviewError && (
                        <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                          <Loader2 className="size-3 animate-spin" aria-hidden="true" />
                          checking with the room…
                        </span>
                      )}
                      {sel.kind === "group" && serverPreviewError && (
                        <span className="text-xs text-destructive">
                          Room preview failed ({serverPreviewError})
                        </span>
                      )}
                      {tagStripFromRoom && (
                        <span className="ml-auto text-xs text-muted-foreground/80">
                          room roster
                        </span>
                      )}
                      {tagStripFromMirror && (
                        <span
                          className="ml-auto text-xs text-muted-foreground/80"
                          title="The room's preview could not be read, so this is the client's mirror of the roster grammar."
                        >
                          local roster mirror
                        </span>
                      )}
                    </div>
                  )}

                  {sel?.kind === "group" && (
                    <div className="flex items-center gap-2 flex-wrap text-xs mb-1">
                      <span
                        className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 border ${roomStreamStatus === "online" ? "border-agent-status-online/40 text-agent-status-online" : roomStreamStatus === "connecting" ? "border-agent-status-attention/40 text-agent-status-attention" : "border-border/60 text-muted-foreground"}`}
                        title={roomStreamStatus === "online" ? "Live stream connected — the room updates instantly" : roomStreamStatus === "connecting" ? "Connecting to the live stream — polling until confirmed" : "Live stream offline — the room falls back to polling"}
                      >
                        <RadioTower className="size-3" /> {roomStreamStatus === "online" ? "Live" : roomStreamStatus === "connecting" ? "Connecting" : "Polling"}
                      </span>
                      {typingWho && (
                        <span className="text-muted-foreground italic">
                          {typingWho} is typing…
                        </span>
                      )}
                      <span className="flex-1" />
                      <button
                        type="button"
                        onClick={() => {
                          setPollsOpen((prev) => !prev);
                          if (!pollsOpen && sel) {
                            const name = sel.name;
                            void listRoomPolls(name)
                              .then((rows) => applyPolls(name, rows))
                              .catch((cause) => failPolls(name, cause));
                          }
                        }}
                        className="rounded-full border border-border/60 px-2 py-0.5 hover:bg-muted/40 cursor-pointer"
                      >
                        Polls {polls.length > 0 ? `(${polls.length})` : ""}
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          if (!sel) return;
                          void setRoomMode(sel.name, "broadcast")
                            .then(() => setError(null))
                            .catch((e) => setError(errMsg(e)));
                        }}
                        className="rounded-full border border-border/60 px-2 py-0.5 hover:bg-muted/40 cursor-pointer"
                        title="Only the operator and lead members may post in a broadcast room"
                      >
                        Broadcast
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          if (!sel) return;
                          const subject = window.prompt("Escalation subject — what needs the operator?");
                          if (!subject || !subject.trim()) return;
                          void escalateRoom(sel.name, subject.trim(), OPERATOR)
                            .then(() => setError(null))
                            .catch((e) => setError(errMsg(e)));
                        }}
                        className="rounded-full border border-agent-status-attention/50 px-2 py-0.5 text-agent-status-attention hover:bg-agent-status-attention/10 cursor-pointer"
                        title="Post a structured escalation — the operator's needs-you surface"
                      >
                        ⛔ Escalate
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          if (!sel) return;
                          void setRoomMode(sel.name, "open")
                            .then(() => setError(null))
                            .catch((e) => setError(errMsg(e)));
                        }}
                        className="rounded-full border border-border/60 px-2 py-0.5 hover:bg-muted/40 cursor-pointer"
                        title="Everyone in the room may post"
                      >
                        Open
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          if (!sel) return;
                          const rows = roomMsgs[sel.name] ?? [];
                          const blob = new Blob([JSON.stringify(rows, null, 2)], {
                            type: "application/json",
                          });
                          const url = URL.createObjectURL(blob);
                          const anchor = document.createElement("a");
                          anchor.href = url;
                          anchor.download = `${sel.name}-transcript.json`;
                          anchor.click();
                          window.setTimeout(() => URL.revokeObjectURL(url), 5000);
                        }}
                        className="rounded-full border border-border/60 px-2 py-0.5 hover:bg-muted/40 cursor-pointer"
                        title="Download the room's transcript as JSON"
                      >
                        Export
                      </button>
                    </div>
                  )}
                  {sel?.kind === "group" && pollsOpen && (
                    <div className="rounded-xl border border-border/60 bg-card/40 p-2.5 space-y-2 mb-2">
                      {pollsError && (
                        <p className="text-xs text-destructive" role="status">
                          Polls could not be read: {pollsError}
                        </p>
                      )}
                      {!pollsError && polls.length === 0 && (
                        <p className="text-xs text-muted-foreground">
                          No polls yet — ask the room a question with two or more options.
                        </p>
                      )}
                      {polls.map((poll) => {
                        const counts = poll.options.map(
                          (_, index) =>
                            Object.values(poll.votes).filter((choice) => choice === index).length,
                        );
                        return (
                          <div key={poll.id} className="rounded-lg border border-border/50 p-2 space-y-1">
                            <p className="text-xs font-semibold flex items-center gap-2">
                              {poll.question}
                              {poll.closed && <Badge tone="gray">closed</Badge>}
                            </p>
                            {poll.options.map((option, index) => (
                              <button
                                key={index}
                                type="button"
                                disabled={poll.closed || pollBusy}
                                onClick={() => {
                                  if (!sel) return;
                                  setPollBusy(true);
                                  void voteRoomPoll(sel.name, poll.id, index, OPERATOR)
                                    .then((updated) => {
                                      if (updated) {
                                        setPolls((prev) =>
                                          prev.map((row) => (row.id === updated.id ? updated : row)),
                                        );
                                      }
                                    })
                                    .catch((e) => setError(errMsg(e)))
                                    .finally(() => setPollBusy(false));
                                }}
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
                                  onClick={() => {
                                    if (!sel) return;
                                    void closeRoomPoll(sel.name, poll.id, OPERATOR)
                                      .then((updated) => {
                                        if (updated) {
                                          setPolls((prev) =>
                                            prev.map((row) => (row.id === updated.id ? updated : row)),
                                          );
                                        }
                                      })
                                      .catch((e) => setError(errMsg(e)));
                                  }}
                                  className="text-xs text-muted-foreground hover:text-foreground cursor-pointer"
                                >
                                  Close poll
                                </button>
                              )}
                            </div>
                          </div>
                        );
                      })}
                      <div className="flex items-center gap-1.5 flex-wrap pt-1 border-t border-border/50">
                        <input
                          value={pollQuestion}
                          onChange={(e) => setPollQuestion(e.target.value)}
                          placeholder="Ask the room…"
                          aria-label="Poll question"
                          className={`${inputCls} flex-1 min-w-40`}
                        />
                        <input
                          value={pollOptions}
                          onChange={(e) => setPollOptions(e.target.value)}
                          placeholder="Option A, Option B, Option C"
                          aria-label="Poll options, comma-separated"
                          className={`${inputCls} flex-1 min-w-48`}
                        />
                        <Btn
                          variant="ghost"
                          disabled={pollBusy || !pollQuestion.trim()}
                          onClick={() => {
                            if (!sel) return;
                            const options = pollOptions
                              .split(",")
                              .map((part) => part.trim())
                              .filter(Boolean);
                            if (options.length < 2) {
                              setError("A poll needs at least two options.");
                              return;
                            }
                            setPollBusy(true);
                            void createRoomPoll(sel.name, pollQuestion.trim(), options, OPERATOR)
                              .then((created) => {
                                setPolls((prev) => [created, ...prev]);
                                setPollQuestion("");
                                setPollOptions("");
                              })
                              .catch((e) => setError(errMsg(e)))
                              .finally(() => setPollBusy(false));
                          }}
                        >
                          Ask
                        </Btn>
                      </div>
                    </div>
                  )}

                  {/* The composer reads as ONE raised field: the kind picker,
                      the input and send inside a single focus-ring card, so
                      the keyboard focus state is the whole control rather
                      than three adjacent boxes. The @ palette opens above it,
                      anchored to the card. */}
                  <div className="relative rounded-2xl border border-border/70 bg-card elev-1 transition-colors dur-fast focus-within:border-primary/40 focus-within:ring-2 focus-within:ring-primary/20">
                    {mentionRows.length > 0 && (
                      <div
                        id="messages-mention-palette"
                        role="listbox"
                        aria-label="Tag an agent or a role"
                        className="absolute bottom-full left-0 right-0 mb-2 rounded-2xl border border-border/70 bg-popover elev-3 overflow-hidden z-20"
                      >
                        <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-border/60 bg-muted/30">
                          <p className="text-xs font-bold uppercase tracking-wide text-muted-foreground">
                            Tag an agent or a role
                          </p>
                          {mentionFilter && mentionFilter.hidden > 0 && (
                            <p className="text-xs text-muted-foreground">
                              {mentionFilter.hidden} more — keep typing
                            </p>
                          )}
                        </div>
                        <div className="max-h-72 overflow-y-auto py-1">
                          {sections.map((section) => (
                            <div key={section.id}>
                              <p className="flex items-center gap-1.5 px-3 pt-2 pb-1 text-xs font-bold uppercase tracking-wide text-muted-foreground/80">
                                {section.icon}
                                {section.label}
                              </p>
                              {section.rows.map(({ row, index }) => (
                                <button
                                  key={row.id}
                                  id={`messages-mention-option-${index}`}
                                  type="button"
                                  role="option"
                                  aria-selected={index === activeMention}
                                  disabled={!!row.refusal}
                                  title={row.refusal ?? row.token}
                                  onMouseDown={(e) => {
                                    e.preventDefault();
                                    chooseMention(row);
                                  }}
                                  onMouseEnter={() => setMentionIndex(index)}
                                  className={`w-full flex items-center gap-2.5 px-3 py-1.5 text-left transition-colors dur-fast ${
                                    index === activeMention
                                      ? "bg-primary/10"
                                      : "hover:bg-muted/60"
                                  } ${row.refusal ? "opacity-50 cursor-not-allowed" : ""}`}
                                >
                                  <span
                                    className="size-7 rounded-full inline-flex items-center justify-center text-xs font-bold text-primary-foreground shrink-0"
                                    style={{
                                      backgroundColor: senderColor(row.title),
                                    }}
                                    aria-hidden="true"
                                  >
                                    {row.mode === "everyone" ? (
                                      <Users className="size-3.5" />
                                    ) : row.mode === "role" ? (
                                      <AtSign className="size-3.5" />
                                    ) : (
                                      initials(row.title)
                                    )}
                                  </span>
                                  <span className="min-w-0 flex-1">
                                    <span className="flex items-baseline gap-1.5 min-w-0">
                                      <span className="text-xs font-semibold truncate">
                                        {row.title}
                                      </span>
                                      {row.subtitle && (
                                        <span className="text-xs text-muted-foreground truncate">
                                          {row.subtitle}
                                        </span>
                                      )}
                                    </span>
                                    <span className="block text-xs font-mono text-muted-foreground/90 truncate">
                                      {row.token}
                                    </span>
                                  </span>
                                  <span className="shrink-0 text-xs text-muted-foreground rounded-full bg-muted/70 px-1.5 py-0.5">
                                    {row.refusal ? "unavailable" : row.badge}
                                  </span>
                                </button>
                              ))}
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                    <div className="flex items-end gap-1 p-1.5">
                      <select
                        value={kind}
                        onChange={(e) => setKind(e.target.value)}
                        className="text-xs bg-transparent border-0 rounded-xl px-2 py-2.5 font-semibold text-muted-foreground hover:text-foreground hover:bg-muted/60 cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40 shrink-0 transition-colors dur-fast"
                        title="Message type"
                        aria-label="Message type"
                      >
                        {(sel?.kind === "dm" ? DM_MESSAGE_KINDS : MESSAGE_KINDS).map((k) => (
                          <option key={k} value={k}>
                            {k.replace(/_/g, " ")}
                          </option>
                        ))}
                      </select>
                      <input
                        value={draft}
                        onChange={(e) => {
                          setDraft(e.target.value);
                          setCaret(e.target.selectionStart ?? 0);
                          // Fresh input re-opens the palette; only Escape
                          // keeps it closed for the current token.
                          setMentionDismissed(false);
                        }}
                        onSelect={(e) =>
                          setCaret(
                            (e.target as HTMLInputElement).selectionStart ?? 0,
                          )
                        }
                        onClick={(e) =>
                          setCaret(
                            (e.target as HTMLInputElement).selectionStart ?? 0,
                          )
                        }
                        onKeyDown={onComposerKeyDown}
                        placeholder={`Message ${sel.kind === "group" ? "the group" : activeTitle}…`}
                        aria-label="Write a message"
                        role="combobox"
                        aria-autocomplete="list"
                        aria-expanded={mentionRows.length > 0}
                        aria-controls="messages-mention-palette"
                        aria-activedescendant={
                          mentionRows.length > 0 && activeMention >= 0
                            ? `messages-mention-option-${activeMention}`
                            : undefined
                        }
                        className="flex-1 min-w-0 bg-transparent border-0 text-[13px] px-2 py-2.5 focus:outline-none focus:ring-1 focus:ring-primary/40 placeholder:text-muted-foreground/70"
                      />
                      <button
                        type="button"
                        onClick={send}
                        disabled={!draft.trim() || sending}
                        className="size-9 rounded-xl bg-primary text-primary-foreground flex items-center justify-center shrink-0 disabled:opacity-40 hover:opacity-90 transition-opacity dur-fast"
                        title="Send"
                        aria-label="Send message"
                      >
                        <Send className="size-4" />
                      </button>
                    </div>
                  </div>
                </div>
              </footer>
  );
}
