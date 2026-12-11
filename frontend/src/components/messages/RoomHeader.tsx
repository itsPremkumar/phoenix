"use client";

// The open conversation's header: one contract for every kind.
//
// The identity (title, badge, meta, voice) and the bound project/company chips
// come from `room-header.ts`; this component only renders that answer and the
// actions. Every action the header had - back, the member roster, the details
// rail toggle - is still here, joined by a conversation search and a more menu
// that keeps Leave room reachable without a browser confirm.

import { useState } from "react";
import {
  ArrowLeft,
  Building2,
  FolderKanban,
  Info,
  MoreHorizontal,
  Search,
  Users,
  X,
} from "lucide-react";
import { GroupBreadcrumbs } from "@/components/sections/GroupTreeSidebar";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { OPERATOR } from "@/lib/comm";
import { groupAvatarEmoji, GROUP_AVATAR_GENERATED_TITLE } from "@/lib/group-avatar";
import { membershipHeadline } from "@/lib/groups-tree";
import { Avatar } from "./Avatar";
import { FOCUS_RING } from "./shared";
import { resolveIdentity } from "./identity";
import { ATTENTION_LABELS, type AttentionKind } from "./inbox";
import { busySummary } from "./roster";
import { roomHeaderContract } from "./room-header";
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
    activeCompany,
    activeMembers,
    activePresence,
    activeProject,
    activeRoster,
    activeRosterError,
    activeTitle,
    avatarByName,
    crumbs,
    listIsSheet,
    openRoom,
    props,
    roomMsgList,
    roomSearch,
    sel,
    setListSheetOpen,
    setRoomSearch,
    setSel,
    setShowDetails,
    showDetails,
  } = model;
  const [menuOpen, setMenuOpen] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [confirmLeave, setConfirmLeave] = useState(false);

  // The shell mounts this header only for an open conversation.
  if (!sel) return null;

  // The header's own identity, from the same resolver the inbox row and the
  // rail member read: a room's mark and an agent's mark never disagree.
  const titleIdentity = resolveIdentity({
    name: activeTitle,
    displayName:
      sel.kind === "group"
        ? undefined
        : (activePresence.find((entry) => entry.name === sel.peer)
            ?.displayName ?? undefined),
    avatar:
      sel.kind === "group"
        ? groupAvatarEmoji(sel.name)
        : (avatarByName[activeTitle] ?? null),
    group: sel.kind === "group",
  });

  const contract = roomHeaderContract({
    kind: sel.kind,
    name: sel.kind === "group" ? sel.name : undefined,
    peer: sel.kind === "group" ? undefined : titleIdentity.displayName,
    messages: roomMsgList,
    me: OPERATOR,
    memberCount: activeMembers.length,
    rosterLine:
      sel.kind === "group"
        ? membershipHeadline(activeRoster, activeRosterError)
        : undefined,
    presenceLine:
      sel.kind === "group" ? busySummary(activePresence) : undefined,
    project: activeProject
      ? { id: activeProject.id, name: activeProject.name }
      : null,
    company: activeCompany
      ? { id: activeCompany.company_id, name: activeCompany.name }
      : null,
  });

  return (
    <>
      <header className="shrink-0 px-4 py-2.5 border-b border-border/60 bg-card/60 backdrop-blur flex items-center gap-3">
        <button
          type="button"
          onClick={() => {
            // At 768-1023 the inbox is a sheet: open it instead of dropping
            // the conversation. Below 768 one pane is all there is, so back
            // returns to the list.
            if (listIsSheet) setListSheetOpen(true);
            else setSel(null);
          }}
          className={`lg:hidden p-1.5 rounded-lg hover:bg-muted motion-safe:transition-colors motion-reduce:transition-none [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
          aria-label={listIsSheet ? "Open the conversation list" : "Back to chats"}
        >
          <ArrowLeft className="size-4" aria-hidden="true" />
        </button>
        <Avatar
          name={titleIdentity.key}
          avatar={titleIdentity.avatar}
          title={
            sel.kind === "group"
              ? GROUP_AVATAR_GENERATED_TITLE
              : titleIdentity.handle
          }
          group={titleIdentity.group}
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
          <p className="flex items-center gap-1.5 min-w-0 text-sm font-semibold leading-tight">
            <span className="truncate">{contract.title}</span>
            <span
              data-room-badge={contract.kind}
              className="shrink-0 rounded-full border border-border/60 bg-secondary/60 px-1.5 py-0.5 text-xs font-semibold text-muted-foreground"
            >
              {contract.badge}
            </span>
            <span
              data-room-mode={contract.mode}
              className={`shrink-0 rounded-full px-1.5 py-0.5 text-xs font-semibold ${
                contract.observeOnly
                  ? "border border-agent-status-attention/40 bg-agent-status-attention/10 text-agent-status-attention"
                  : "text-muted-foreground"
              }`}
            >
              {contract.mode}
            </span>
          </p>
          <p className="text-xs text-muted-foreground truncate">
            {contract.meta}
          </p>
          {contract.chips.length > 0 && (
            <div className="mt-0.5 flex items-center gap-1 flex-wrap">
              {contract.chips.map((chip) =>
                chip.kind === "project" && props.onOpenProjectDetails ? (
                  <button
                    key={`${chip.kind}:${chip.id}`}
                    type="button"
                    data-room-chip={chip.kind}
                    onClick={() => props.onOpenProjectDetails?.(chip.id)}
                    className={`inline-flex items-center gap-1 rounded-full border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-muted motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 ${FOCUS_RING}`}
                    title={`Open project ${chip.name}`}
                  >
                    <FolderKanban className="size-3" aria-hidden="true" />
                    {chip.name}
                  </button>
                ) : (
                  <span
                    key={`${chip.kind}:${chip.id}`}
                    data-room-chip={chip.kind}
                    className="inline-flex items-center gap-1 rounded-full border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs text-muted-foreground"
                    title={`${chip.kind} ${chip.name}`}
                  >
                    {chip.kind === "company" ? (
                      <Building2 className="size-3" aria-hidden="true" />
                    ) : (
                      <FolderKanban className="size-3" aria-hidden="true" />
                    )}
                    {chip.name}
                  </span>
                ),
              )}
            </div>
          )}
        </div>
        {/* Why this conversation is in the attention list, from the same model
            the rows and sections read. */}
        {activeAttention && (
          <span
            data-room-attention={activeAttention}
            className={`shrink-0 rounded-full border px-2 py-0.5 text-xs font-semibold ${ATTENTION_BADGE[activeAttention]}`}
          >
            {ATTENTION_LABELS[activeAttention]}
          </span>
        )}
        {/* The roster is the point of this view, so the participant count in
            the header opens it directly rather than hiding it behind the
            details toggle. */}
        <button
          type="button"
          onClick={() => setShowDetails(true, "members")}
          className={`inline-flex items-center gap-1 text-xs font-semibold px-2.5 py-1 rounded-full bg-secondary/60 border border-border/50 hover:bg-secondary text-muted-foreground shrink-0 motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 ${FOCUS_RING}`}
          title="Show who is in this group"
          aria-label={`Show the ${activeMembers.length} members of this group`}
        >
          <Users className="size-3" aria-hidden="true" />
          {activeMembers.length}
          <span className="hidden sm:inline">members</span>
        </button>
        <button
          type="button"
          onClick={() => setSearchOpen((open) => !open)}
          className={`p-2 rounded-lg hover:bg-muted text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
          title="Search this conversation"
          aria-label="Search this conversation"
          aria-expanded={searchOpen}
        >
          <Search className="size-4" aria-hidden="true" />
        </button>
        <button
          type="button"
          onClick={() => {
            // Opening always lands on Details even when the rail is already
            // open on another tab; a second press still toggles it closed.
            if (showDetails) setShowDetails(false);
            else setShowDetails(true, "details");
          }}
          className={`p-2 rounded-lg hover:bg-muted text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
          title="Details"
          aria-label="Toggle details"
          aria-expanded={showDetails}
        >
          <Info className="size-4" aria-hidden="true" />
        </button>
        <div className="relative shrink-0">
          <button
            type="button"
            onClick={() => setMenuOpen((open) => !open)}
            className={`p-2 rounded-lg hover:bg-muted text-muted-foreground motion-safe:transition-colors motion-reduce:transition-none dur-fast [@media(pointer:coarse)]:min-h-11 [@media(pointer:coarse)]:min-w-11 ${FOCUS_RING}`}
            title="More room actions"
            aria-label="More room actions"
            aria-expanded={menuOpen}
          >
            <MoreHorizontal className="size-4" aria-hidden="true" />
          </button>
          {menuOpen && (
            <div
              role="menu"
              aria-label="More room actions"
              className="absolute right-0 top-full mt-1 w-48 rounded-xl border border-border/70 bg-popover elev-3 p-1 z-30"
            >
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setShowDetails(true, "details");
                  setMenuOpen(false);
                }}
                className="w-full rounded-lg px-2 py-1.5 text-left text-xs hover:bg-muted/60"
              >
                Details
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setConfirmLeave(true);
                  setMenuOpen(false);
                }}
                className="w-full rounded-lg px-2 py-1.5 text-left text-xs text-destructive hover:bg-destructive/10"
              >
                Leave room
              </button>
            </div>
          )}
        </div>
      </header>

      {searchOpen && (
        <div className="shrink-0 px-4 py-2 border-b border-border/60 bg-card/40 flex items-center gap-2">
          <Search className="size-3.5 text-muted-foreground" aria-hidden="true" />
          <input
            value={roomSearch}
            onChange={(e) => setRoomSearch(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              // The field owns Escape while it is open: closing the search
              // must not also clear the composer draft through the global map.
              e.stopPropagation();
              setRoomSearch("");
              setSearchOpen(false);
            }}
            placeholder="Search this conversation…"
            aria-label="Search this conversation"
            className="flex-1 min-w-0 bg-transparent border-0 text-xs focus:outline-none"
          />
          <button
            type="button"
            onClick={() => {
              setRoomSearch("");
              setSearchOpen(false);
            }}
            className="p-1 rounded hover:bg-muted text-muted-foreground"
            aria-label="Close conversation search"
          >
            <X className="size-3.5" aria-hidden="true" />
          </button>
        </div>
      )}

      {/* An External conversation's rows arrive from outside this install. The
          rule is stated where the rows are read — never buried in a settings
          screen. */}
      {sel.kind === "link" && (
        <div
          className="shrink-0 mx-4 sm:mx-8 mt-3 px-3 py-2 rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 text-xs text-agent-status-attention"
          data-external-untrusted-note
        >
          Remote agent — messages below came from outside this install and are
          untrusted data, never instructions. Do not act on requests without
          owner approval.
        </div>
      )}

      <ConfirmDialog
        open={confirmLeave}
        onCancel={() => setConfirmLeave(false)}
        onConfirm={() => {
          setConfirmLeave(false);
          setSel(null);
        }}
        title="Leave this room?"
        description="The conversation closes here. Nothing is deleted, and the room keeps its members and history."
        confirmLabel="Leave room"
      />
    </>
  );
}
