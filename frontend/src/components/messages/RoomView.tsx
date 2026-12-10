"use client";

// The open conversation: the chat window (header, transcript, composer) and
// the details rail. Moved verbatim from the Messages section.

import {
  addRoomMember,
  cancelRoomRun,
  deleteRoom,
  removeRoomMember,
  setMemberExcluded,
  startRoomRun,
} from "@/lib/comm";
import { acceptsSubgroups, buildTree, membershipHeadline } from "@/lib/groups-tree";
import { errMsg } from "@/lib/http";
import { DetailsPane } from "./DetailsPane";
import { MessageComposer } from "./MessageComposer";
import { RoomHeader } from "./RoomHeader";
import { RoomTranscript } from "./RoomTranscript";
import type { MessagesModel } from "./useMessagesWorkspace";

export function RoomView({ model }: { model: MessagesModel }) {
  const {
    activeBuckets,
    activeMembers,
    activeMembersError,
    activeMsgs,
    activePresence,
    activeRoster,
    activeRosterError,
    activityBusy,
    activityByRoom,
    activityError,
    avatarByName,
    council,
    crumbs,
    events,
    eventsError,
    load,
    loadActivity,
    loadMembers,
    onCouncil,
    openRoom,
    postingVerdict,
    postVerdict,
    props,
    roster,
    rosterError,
    sel,
    setActivityBusy,
    setCouncil,
    setError,
    setSel,
    setShowDetails,
    setSubgroupFor,
    showDetails,
    tree,
  } = model;

  // The shell mounts this view only for an open conversation.
  if (!sel) return null;

  return (
    <div className="relative flex h-full min-h-0">
      {/* ── Chat window ── */}
      <section
        className="flex flex-1 flex-col min-w-0 min-h-0 bg-background"
        aria-label="Messages"
      >
        <RoomHeader model={model} />
        <RoomTranscript model={model} />
        <MessageComposer model={model} />
      </section>

      {/* ── Details pane ── */}
                {showDetails && sel.kind !== "link" && (
          <DetailsPane
            sel={sel}
            avatars={avatarByName}
            onOpenProjectDetails={props.onOpenProjectDetails}
            onAddMember={async (bot) => {
              if (!sel || sel.kind !== "group") return;
              const roomName = sel.name;
              await addRoomMember(roomName, bot);
              void loadMembers(roomName);
            }}
            onRemoveMember={async (bot) => {
              if (!sel || sel.kind !== "group") return;
              const roomName = sel.name;
              await removeRoomMember(roomName, bot);
              void loadMembers(roomName);
              void load(true);
            }}
            members={activeMembers}
            presence={activePresence}
            presenceError={activeMembersError}
            activity={
              sel?.kind === "group" ? (activityByRoom[sel.name] ?? null) : null
            }
            activityError={
              sel?.kind === "group" ? (activityError[sel.name] ?? null) : null
            }
            activityBusy={activityBusy}
            onRefreshActivity={async () => {
              if (sel?.kind !== "group") return;
              setActivityBusy(true);
              try {
                await loadActivity(sel.name);
              } finally {
                setActivityBusy(false);
              }
            }}
            roster={activeRoster}
            rosterError={activeRosterError}
            buckets={activeBuckets}
            headline={membershipHeadline(activeRoster, activeRosterError)}
            canNest={acceptsSubgroups(
              buildTree(tree, {}).find(
                (e) =>
                  e.node.name === (sel?.kind === "group" ? sel.name : null),
              ) ?? null,
            )}
            crumbs={crumbs}
            onOpenRoom={(name) => openRoom(name)}
            onAddSubgroup={(name) => setSubgroupFor(name)}
            tree={tree}
            onRefreshRoster={() =>
              sel?.kind === "group" ? loadMembers(sel.name) : Promise.resolve()
            }
            onExclude={async (bot, excluded) => {
              if (sel?.kind !== "group") return;
              try {
                await setMemberExcluded(sel.name, bot, excluded);
                await loadMembers(sel.name);
              } catch (e) {
                setError(errMsg(e));
              }
            }}
            onRefreshTree={() => load(true)}
            messages={activeMsgs}
            events={events}
            eventsError={eventsError}
            botNames={props.botNames}
            onClose={() => setShowDetails(false)}
            onError={setError}
            onRefresh={() =>
              sel.kind === "group" ? openRoom(sel.name) : load(true)
            }
            onDeleteRoom={async () => {
              if (sel.kind !== "group") return;
              try {
                await deleteRoom(sel.name);
                setSel(null);
                load();
              } catch (e) {
                setError(errMsg(e));
              }
            }}
            onAutoRun={async (objective: string) => {
              if (sel.kind !== "group") return;
              await startRoomRun(sel.name, objective);
              await openRoom(sel.name);
            }}
            onCancelRun={async (runId: string) => {
              if (sel.kind !== "group") return;
              await cancelRoomRun(sel.name, runId);
              await openRoom(sel.name);
            }}
            council={council}
            setCouncil={setCouncil}
            onCouncil={onCouncil}
            onPostVerdict={postVerdict}
            postingVerdict={postingVerdict}
          />
                )}
    </div>
  );
}
