"use client";

// The composer footer: the core row (message, @ mention, attach, send), the
// Attach context and overflow menus, and the strips that belong above them -
// forwarding, reply, tag resolution and the @ palette.
//
// The diet moves controls, it deletes none: the message type, the room modes,
// the stream status, the escalation and the transcript export live in the
// overflow; the project/company bindings and the details rail live in Attach
// context. The observe-only notice is the one thing the composer must never
// hide: in an A2A room you are not a participant of, watching must not look
// like speaking.

import { useEffect, useRef, useState } from "react";
import {
  AtSign,
  Building2,
  Eye,
  FolderKanban,
  Info,
  Loader2,
  MoreHorizontal,
  Paperclip,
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
  escalateRoom,
  senderColor,
  setRoomMode,
} from "@/lib/comm";
import { errMsg } from "@/lib/http";
import { countMentionTokens } from "@/lib/agent-mentions";
import { Btn, inputCls } from "@/components/ui";
import { composerState, insertAtCaret } from "./composer";
import { FOCUS_RING, initials } from "./shared";
import type { MessagesModel } from "./useMessagesWorkspace";

/** One icon control in the composer's core row: 44px on touch, visible focus. */
const COMPOSER_ACTION = `p-2.5 rounded-xl text-muted-foreground hover:bg-muted/60 hover:text-foreground shrink-0 motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`;

export function MessageComposer({ model }: { model: MessagesModel }) {
  const {
    activeCompany,
    activeMention,
    activeProject,
    activeTitle,
    chooseMention,
    caret,
    composerRef,
    draft,
    forwarding,
    forwardingBusy,
    forwardRoom,
    kind,
    mentionFilter,
    mentionRows,
    onComposerKeyDown,
    onForward,
    props,
    refreshRoom,
    replyTo,
    roomMsgList,
    roomMsgs,
    rooms,
    roomStreamStatus,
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
    setReplyTo,
    setShowDetails,
    tagStrip,
    tagStripFromMirror,
    tagStripFromRoom,
    typingWho,
  } = model;
  const [menu, setMenu] = useState<"attach" | "overflow" | null>(null);
  /**
   * Where the input's caret must land after the next render.
   *
   * The @ button is a click, so inserting at the caret is not enough: the
   * input has lost focus and its selection is stale. This is set with the
   * insertion and applied once the draft is on screen - not with a timer. A
   * ref, not state: applying it never needs a render of its own, and the draft
   * update that accompanies it already schedules one.
   */
  const caretAfterRender = useRef<number | null>(null);
  /** The composer card: the menus' trigger and bodies all live inside it. */
  const composerCardRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const pending = caretAfterRender.current;
    if (pending === null) return;
    caretAfterRender.current = null;
    const input = composerRef.current;
    input?.focus();
    input?.setSelectionRange(pending, pending);
  });

  // An open composer menu owns Escape and a click outside closes it. Escape is
  // stopped here so the workspace dispatcher cannot also clear the draft.
  useEffect(() => {
    if (!menu) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (
        composerCardRef.current &&
        target instanceof Node &&
        !composerCardRef.current.contains(target)
      ) {
        setMenu(null);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      setMenu(null);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [menu]);

  // The shell mounts this composer only for an open conversation.
  if (!sel) return null;

  const composer = composerState({
    kind: sel.kind,
    messages: roomMsgList,
    me: OPERATOR,
    title: activeTitle,
  });

  /** Open the @ palette at the caret without making the operator type it. */
  const insertMention = () => {
    const applied = insertAtCaret(draft, caret, "@");
    setDraft(applied.text);
    setCaret(applied.caret);
    setMentionDismissed(false);
    caretAfterRender.current = applied.caret;
  };

  /** Rooms a forward can target: every group but the open one. */
  const forwardDestinations = rooms
    .filter((r) => r.name !== (sel.kind === "group" ? sel.name : null))
    .slice(0, 8);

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
                onClick={() => {
                  void onForward();
                }}
                disabled={!forwardRoom.trim() || forwardingBusy}
              >
                {forwardingBusy ? "Forwarding…" : "Forward"}
              </Btn>
              <Btn variant="ghost" onClick={() => setForwarding(null)}>
                Cancel
              </Btn>
            </div>
            {rooms.length > 0 && (
              <div
                className="flex flex-wrap items-center gap-1"
                data-forward-destinations
              >
                <span className="text-xs text-muted-foreground">
                  Existing groups:
                </span>
                {forwardDestinations.length === 0 ? (
                  <span className="text-xs text-muted-foreground">
                    none yet
                  </span>
                ) : (
                  forwardDestinations.map((r) => (
                    <button
                      key={r.name}
                      type="button"
                      onClick={() => setForwardRoom(r.name)}
                      aria-pressed={forwardRoom === r.name}
                      className={`rounded-full border px-1.5 py-0.5 text-xs motion-safe:transition-colors motion-reduce:transition-none dur-fast ${
                        forwardRoom === r.name
                          ? "border-primary/60 bg-primary/15 text-primary"
                          : "border-border/60 bg-muted/40 text-muted-foreground hover:bg-muted"
                      }`}
                    >
                      {r.name}
                    </button>
                  ))
                )}
              </div>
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

        {/* The composer reads as ONE raised field: the core row and its menus
            inside a single focus-ring card, so the keyboard focus state is the
            whole control rather than adjacent boxes. The @ palette opens above
            it, anchored to the card. */}
        <div
          ref={composerCardRef}
          className="relative rounded-2xl border border-border/70 bg-card elev-1 motion-safe:transition-colors motion-reduce:transition-none dur-fast focus-within:border-primary/40 focus-within:ring-2 focus-within:ring-primary/20"
        >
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
                        className={`w-full flex items-center gap-2.5 px-3 py-1.5 text-left motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 ${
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

          {/* The slim toolbar: the observe-only notice on the left, the
              overflow on the right. Neither is part of the core row. */}
          <div className="flex items-center gap-2 px-2 pt-1.5">
            {composer.observeOnly && (
              <output
                data-composer-observe
                className="inline-flex items-center gap-1 rounded-full border border-agent-status-attention/40 bg-agent-status-attention/10 px-2 py-0.5 text-xs font-semibold text-agent-status-attention"
              >
                <Eye className="size-3" aria-hidden="true" />
                {composer.notice}
              </output>
            )}
            <span className="flex-1" />
            <button
              type="button"
              data-composer-action="overflow"
              onClick={() =>
                setMenu(menu === "overflow" ? null : "overflow")
              }
              className={`p-1 rounded-lg hover:bg-muted text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
              title="More composer tools"
              aria-label="More composer tools"
              aria-expanded={menu === "overflow"}
            >
              <MoreHorizontal className="size-3.5" aria-hidden="true" />
            </button>
          </div>

          {/* Attach context: the project/company bindings that used to sit in
              the composer's surroundings, and the details rail. */}
          {menu === "attach" && (
            <div
              data-composer-menu="attach"
              role="menu"
              aria-label="Attach context"
              className="absolute bottom-full right-0 mb-2 w-72 rounded-2xl border border-border/70 bg-popover elev-3 p-2 z-20"
            >
              <p className="px-2 py-1 text-xs font-bold uppercase tracking-wide text-muted-foreground">
                Attach context
              </p>
              {activeProject ? (
                <button
                  type="button"
                  role="menuitem"
                  data-attach-action="project"
                  onClick={() => {
                    props.onOpenProjectDetails?.(activeProject.id);
                    setMenu(null);
                  }}
                  className="w-full flex items-center gap-2 rounded-xl px-2 py-1.5 text-left text-xs hover:bg-muted/60"
                >
                  <FolderKanban className="size-3.5" aria-hidden="true" />
                  Project · {activeProject.name}
                </button>
              ) : (
                <p
                  data-attach-action="project"
                  className="px-2 py-1.5 text-xs text-muted-foreground"
                >
                  No project is bound to this conversation.
                </p>
              )}
              {activeCompany ? (
                <p
                  data-attach-action="company"
                  className="flex items-center gap-2 px-2 py-1.5 text-xs text-muted-foreground"
                >
                  <Building2 className="size-3.5" aria-hidden="true" />
                  Company · {activeCompany.name}
                </p>
              ) : (
                <p
                  data-attach-action="company"
                  className="px-2 py-1.5 text-xs text-muted-foreground"
                >
                  No company is bound to this conversation.
                </p>
              )}
              <button
                type="button"
                role="menuitem"
                data-attach-action="details"
                onClick={() => {
                  setShowDetails(true, "details");
                  setMenu(null);
                }}
                className="w-full flex items-center gap-2 rounded-xl px-2 py-1.5 text-left text-xs hover:bg-muted/60"
              >
                <Info className="size-3.5" aria-hidden="true" />
                Room details
              </button>
            </div>
          )}

          {/* Overflow: the message type and every room tool the old mode row
              carried, one level down but still wired to the same handlers. */}
          {menu === "overflow" && (
            <div
              data-composer-menu="overflow"
              role="menu"
              aria-label="More composer tools"
              className="absolute bottom-full right-0 mb-2 w-72 rounded-2xl border border-border/70 bg-popover elev-3 p-2 z-20 space-y-1"
            >
              <p className="px-2 py-1 text-xs font-bold uppercase tracking-wide text-muted-foreground">
                Message tools
              </p>
              <label
                data-overflow-action="kind"
                className="flex items-center justify-between gap-2 px-2 py-1.5 text-xs"
              >
                <span className="font-semibold">Message type</span>
                <select
                  value={kind}
                  onChange={(e) => setKind(e.target.value)}
                  className="bg-transparent border border-border/60 rounded-lg px-1.5 py-1 font-semibold text-muted-foreground hover:text-foreground cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
                  aria-label="Message type"
                >
                  {(sel?.kind === "dm" ? DM_MESSAGE_KINDS : MESSAGE_KINDS).map((k) => (
                    <option key={k} value={k}>
                      {k.replace(/_/g, " ")}
                    </option>
                  ))}
                </select>
              </label>
              {sel.kind === "group" && (
                <>
                  <div
                    data-overflow-action="stream"
                    className={`flex items-center gap-1 px-2 py-1.5 text-xs ${
                      roomStreamStatus === "online"
                        ? "text-agent-status-online"
                        : roomStreamStatus === "connecting"
                          ? "text-agent-status-attention"
                          : "text-muted-foreground"
                    }`}
                    title={
                      roomStreamStatus === "online"
                        ? "Live stream connected — the room updates instantly"
                        : roomStreamStatus === "connecting"
                          ? "Connecting to the live stream"
                          : "Live stream offline — refresh the room to see new messages"
                    }
                  >
                    <RadioTower className="size-3" aria-hidden="true" />
                    {roomStreamStatus === "online"
                      ? "Live"
                      : roomStreamStatus === "connecting"
                        ? "Connecting"
                        : "Offline"}
                    {roomStreamStatus === "offline" && (
                      // There is no poll of the open transcript, so the honest
                      // fallback is a refresh the operator can actually run.
                      <button
                        type="button"
                        onClick={() => {
                          if (sel.kind === "group") void refreshRoom(sel.name);
                        }}
                        className="ml-1 rounded px-1 font-semibold text-primary hover:bg-primary/10"
                        title="Re-read this room now"
                      >
                        Refresh
                      </button>
                    )}
                  </div>
                  {typingWho && (
                    <p className="px-2 text-xs text-muted-foreground italic">
                      {typingWho} is typing…
                    </p>
                  )}
                  <button
                    type="button"
                    data-overflow-action="broadcast"
                    onClick={() => {
                      if (!sel) return;
                      void setRoomMode(sel.name, "broadcast")
                        .then(() => setError(null))
                        .catch((e) => setError(errMsg(e)));
                    }}
                    className="w-full rounded-lg px-2 py-1.5 text-left text-xs hover:bg-muted/60 cursor-pointer"
                    title="Only the operator and lead members may post in a broadcast room"
                  >
                    Broadcast
                  </button>
                  <button
                    type="button"
                    data-overflow-action="open"
                    onClick={() => {
                      if (!sel) return;
                      void setRoomMode(sel.name, "open")
                        .then(() => setError(null))
                        .catch((e) => setError(errMsg(e)));
                    }}
                    className="w-full rounded-lg px-2 py-1.5 text-left text-xs hover:bg-muted/60 cursor-pointer"
                    title="Everyone in the room may post"
                  >
                    Open
                  </button>
                  <button
                    type="button"
                    data-overflow-action="escalate"
                    onClick={() => {
                      if (!sel) return;
                      const subject = window.prompt(
                        "Escalation subject — what needs the operator?",
                      );
                      if (!subject?.trim()) return;
                      void escalateRoom(sel.name, subject.trim(), OPERATOR)
                        .then(() => setError(null))
                        .catch((e) => setError(errMsg(e)));
                    }}
                    className="w-full rounded-lg px-2 py-1.5 text-left text-xs text-agent-status-attention hover:bg-agent-status-attention/10 cursor-pointer"
                    title="Post a structured escalation — the operator's needs-you surface"
                  >
                    ⛔ Escalate
                  </button>
                  <button
                    type="button"
                    data-overflow-action="export"
                    onClick={() => {
                      if (!sel) return;
                      const rows = roomMsgs[sel.name] ?? [];
                      const blob = new Blob(
                        [JSON.stringify(rows, null, 2)],
                        { type: "application/json" },
                      );
                      const url = URL.createObjectURL(blob);
                      const anchor = document.createElement("a");
                      anchor.href = url;
                      anchor.download = `${sel.name}-transcript.json`;
                      anchor.click();
                      window.setTimeout(
                        () => URL.revokeObjectURL(url),
                        5000,
                      );
                    }}
                    className="w-full rounded-lg px-2 py-1.5 text-left text-xs hover:bg-muted/60 cursor-pointer"
                    title="Download the room's transcript as JSON"
                  >
                    Export
                  </button>
                </>
              )}
            </div>
          )}

          {/* The core row, exactly: message, @ mention, attach, send. */}
          <div data-composer-row="core" className="flex items-end gap-1 p-1.5">
            <input
              ref={composerRef}
              data-composer-action="message"
              value={draft}
              onChange={(e) => {
                setDraft(e.target.value);
                setCaret(e.target.selectionStart ?? 0);
                // Fresh input re-opens the palette; only Escape
                // keeps it closed for the current token.
                setMentionDismissed(false);
              }}
              onSelect={(e) =>
                setCaret((e.target as HTMLInputElement).selectionStart ?? 0)
              }
              onClick={(e) =>
                setCaret((e.target as HTMLInputElement).selectionStart ?? 0)
              }
              onKeyDown={onComposerKeyDown}
              placeholder={composer.placeholder}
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
              className="flex-1 min-w-0 bg-transparent border-0 text-[13px] px-2 py-2.5 focus:outline-none focus:ring-1 focus:ring-primary/40 placeholder:text-muted-foreground/70 [@media(pointer:coarse)]:min-h-11"
            />
            <button
              type="button"
              data-composer-action="mention"
              onClick={insertMention}
              className={COMPOSER_ACTION}
              title="Mention an agent"
              aria-label="Mention an agent"
            >
              <AtSign className="size-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              data-composer-action="attach"
              onClick={() => setMenu(menu === "attach" ? null : "attach")}
              className={COMPOSER_ACTION}
              title="Attach context"
              aria-label="Attach context"
              aria-expanded={menu === "attach"}
            >
              <Paperclip className="size-4" aria-hidden="true" />
            </button>
            <button
              type="button"
              data-composer-action="send"
              onClick={() => {
                void send();
              }}
              disabled={!draft.trim() || sending}
              className={`size-9 rounded-xl bg-primary text-primary-foreground flex items-center justify-center shrink-0 disabled:opacity-40 hover:opacity-90 motion-safe:transition-opacity motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
              title={
                composer.observeOnly ? "Send - joins the room" : "Send"
              }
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
