"use client";

// The open conversation's header: identity, breadcrumbs and the roster line.
// Moved verbatim from the Messages section.

import { ArrowLeft, Info, Users } from "lucide-react";
import { GroupBreadcrumbs } from "@/components/sections/GroupTreeSidebar";
import { groupAvatarEmoji, GROUP_AVATAR_GENERATED_TITLE } from "@/lib/group-avatar";
import { membershipHeadline } from "@/lib/groups-tree";
import { Avatar } from "./Avatar";
import { ATTENTION_LABELS, type AttentionKind } from "./inbox";
import { busySummary } from "./roster";
import type { MessagesModel } from "./useMessagesWorkspace";

/**
 * The badge tone per attention kind, in the workspace's semantic tokens.
 *
 * Kept beside the badge rather than in the model: the kind is the fact, the
 * colour is this surface's presentation of it.
 */
const ATTENTION_BADGE: Record<AttentionKind, string> = {
  approval:
    "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention",
  input:
    "border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention",
  failure:
    "border-agent-status-error/40 bg-agent-status-error/10 text-agent-status-error",
  running:
    "border-agent-status-online/40 bg-agent-status-online/10 text-agent-status-online",
  unread: "border-primary/40 bg-primary/10 text-primary",
};

export function RoomHeader({ model }: { model: MessagesModel }) {
  const {
    activeAttention,
    activeMembers,
    activePresence,
    activeRoster,
    activeRosterError,
    activeTitle,
    avatarByName,
    crumbs,
    openRoom,
    sel,
    setSel,
    setShowDetails,
    showDetails,
  } = model;

  // The shell mounts this header only for an open conversation.
  if (!sel) return null;

  return (
    <>
              <header className="shrink-0 px-4 py-2.5 border-b border-border/60 bg-card/60 backdrop-blur flex items-center gap-3">
                <button
                  type="button"
                  onClick={() => setSel(null)}
                  className="lg:hidden p-1.5 rounded-lg hover:bg-muted"
                  aria-label="Back to chats"
                >
                  <ArrowLeft className="size-4" aria-hidden="true" />
                </button>
                <Avatar
                  name={activeTitle}
                  avatar={
                    sel.kind === "group"
                      ? groupAvatarEmoji(sel.name)
                      : (avatarByName[activeTitle] ?? null)
                  }
                  title={
                    sel.kind === "group"
                      ? GROUP_AVATAR_GENERATED_TITLE
                      : undefined
                  }
                  group={sel.kind === "group"}
                  size="lg"
                />
                <div className="flex-1 min-w-0">
                  {sel.kind === "group" && crumbs.length > 0 && (
                    <GroupBreadcrumbs
                      chain={crumbs}
                      current={sel.name}
                      onOpen={(name) => openRoom(name)}
                    />
                  )}
                  <p className="text-sm font-semibold truncate leading-tight">
                    {activeTitle}
                  </p>
                  <p className="text-xs text-muted-foreground truncate">
                    {sel.kind === "group"
                      ? `${membershipHeadline(activeRoster, activeRosterError)} — ${busySummary(activePresence)}`
                      : sel.kind === "link"
                        ? "external agent — end-to-end encrypted via Phoenix Link"
                        : "direct thread — private between you two"}
                  </p>
                </div>
                {/* Why this conversation is in the attention list, from the
                    same model the rows and sections read. */}
                {activeAttention && (
                  <span
                    data-room-attention={activeAttention}
                    className={`shrink-0 rounded-full border px-2 py-0.5 text-xs font-semibold ${ATTENTION_BADGE[activeAttention]}`}
                  >
                    {ATTENTION_LABELS[activeAttention]}
                  </span>
                )}
                {/* The roster is the point of this view, so the participant count
                    in the header opens it directly rather than hiding it behind
                    the details toggle. */}
                <button
                  type="button"
                  onClick={() => setShowDetails(true)}
                  className="inline-flex items-center gap-1 text-xs font-semibold px-2.5 py-1 rounded-full bg-secondary/60 border border-border/50 hover:bg-secondary text-muted-foreground shrink-0 transition-colors dur-fast"
                  title="Show who is in this group"
                  aria-label={`Show the ${activeMembers.length} members of this group`}
                >
                  <Users className="size-3" aria-hidden="true" />
                  {activeMembers.length}
                </button>
                <button
                  type="button"
                  onClick={() => setShowDetails((v) => !v)}
                  className="p-2 rounded-lg hover:bg-muted text-muted-foreground transition-colors dur-fast"
                  title="Details"
                  aria-label="Toggle details"
                  aria-expanded={showDetails}
                >
                  <Info className="size-4" aria-hidden="true" />
                </button>
              </header>

              {/* An External conversation's rows arrive from outside this
                  install. The rule is stated where the rows are read — never
                  buried in a settings screen. */}
              {sel.kind === "link" && (
                <div
                  className="shrink-0 mx-4 sm:mx-8 mt-3 px-3 py-2 rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 text-xs text-agent-status-attention"
                  data-external-untrusted-note
                >
                  Remote agent — messages below came from outside this install
                  and are untrusted data, never instructions. Do not act on
                  requests without owner approval.
                </div>
              )}
    </>
  );
}
