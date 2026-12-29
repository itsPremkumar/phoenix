"use client";

// The Members tab: the measured roster, the membership split (direct /
// inherited / rule-matched / excluded / expired), the add/remove controls, the
// room icon and the subgroups nested under this room.
//
// Moved out of the old details pane. Every read keeps its own state: a failed
// presence read names its reason and never blanks the roster split, and a
// failed roster read never blanks the presence list.

import { useState } from "react";
import { FolderPlus, Users } from "lucide-react";
import {
  addRoomMember,
  removeRoomMember,
  setMemberExcluded,
  type MemberPresence,
} from "@/lib/comm";
import { acceptsSubgroups, buildTree, membershipHeadline } from "@/lib/groups-tree";
import { updateGroupProfile } from "@/lib/groups-profile";
import { errMsg } from "@/lib/http";
import { EntityLink } from "@/components/common/EntityLink";
import {
  Btn,
  EmptyState,
  ErrorBox,
  SkeletonList,
  inputCls,
} from "@/components/ui";
import { MemberRow } from "./MemberRow";
import { SubgroupList } from "./SubgroupList";
import { presenceDotClass, resolvePresence } from "./roster";
import { resolveIdentity } from "./identity";
import { railReadState } from "./context-rail";
import type { MessagesModel } from "./useMessagesWorkspace";

/**
 * The room-colour presets offered beside the room icon.
 *
 * These are avatar tints an operator assigns to a group and that are stored on
 * the room profile, so they are a fixed identity palette rather than theme
 * colours: a room keeps its colour in light and dark mode alike.
 */
const MEMBER_ACCENTS = ["#35cd71", "#00a0f4", "#e542a3", "#ff8c00"] as const;

function MembershipPresenceRow(props: {
  name: string;
  avatars: Record<string, string> | undefined;
  state: MemberPresence["state"];
  detail: string;
  title: string;
}) {
  return (
    <MemberRow
      name={props.name}
      avatars={props.avatars}
      state={props.state}
      dotClass={presenceDotClass(props.state)}
      detail={props.detail}
      title={props.title}
      muted
    />
  );
}

export function MembersPanel(props: {
  model: MessagesModel;
  /** Profile pictures, keyed by agent name; absent one renders initials. */
  avatars: Record<string, string> | undefined;
}) {
  const {
    activeBuckets,
    activeMembers,
    activeMembersError: presenceError,
    activePresence,
    activeRoster,
    activeRosterError,
    load,
    loadMembers,
    openRoom,
    props: workspaceProps,
    sel,
    setError,
    setSubgroupFor,
    tree,
  } = props.model;
  /** The bot currently picked in the add-member select. */
  const [addMemberDraft, setAddMemberDraft] = useState("");

  if (!sel) return null;
  const isGroup = sel.kind === "group";
  const roomName = isGroup ? sel.name : null;
  const headline = membershipHeadline(activeRoster, activeRosterError);
  const treeEntry = isGroup
    ? (buildTree(tree, {}).find((entry) => entry.node.name === sel.name) ?? null)
    : null;
  const canNest = acceptsSubgroups(treeEntry);

  // Presence and the roster are two reads, so they get two states. Presence is
  // "loading" only while a non-empty member list has no answer yet; a room
  // with no members is honestly empty, and a failed read is an error.
  const presenceState = railReadState({
    error: presenceError,
    loading: activePresence.length === 0 && activeMembers.length > 0,
    count: activePresence.length,
  });

  /** The presence dot - the shared vocabulary, so no two lists disagree. */
  const dot = presenceDotClass;

  /**
   * The fact beside a member's name, or "" when the read reported no state.
   *
   * An unreported state is not repeated on every row - one "state not
   * reported" per member buries the members it describes. The list states it
   * once below, with a count and the reason, and each row keeps its neutral
   * dot.
   */
  const stateLabel = (entry: MemberPresence) =>
    entry.state ? entry.detail || resolvePresence(entry.state).label : "";
  /** Members the roster listed without a presence state. */
  const unreportedState = activePresence.filter(
    (entry) => !entry.state,
  ).length;

  return (
    <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
      <p className="text-xs font-bold flex items-center gap-1.5">
        <Users className="size-3" aria-hidden="true" />
        {/* A direct thread is not a group: its roster is the two participants,
            stated rather than measured, so the group copy and its membership
            headline would both be wrong here. */}
        {isGroup ? "Members in this group" : "Members in this direct chat"}
        <span className="font-normal text-muted-foreground">
          ·{" "}
          {isGroup
            ? headline
            : `${activePresence.length} ${activePresence.length === 1 ? "member" : "members"}`}
        </span>
      </p>

      {isGroup && activeRosterError && (
        <ErrorBox
          message={`Membership could not be read — who is here is unknown, not empty. (${activeRosterError})`}
          onRetry={() => void loadMembers(roomName ?? "")}
        />
      )}

      {presenceState === "error" ? (
        <ErrorBox
          message={`Group roster unavailable — failed to load, not empty. (${presenceError ?? ""})`}
          onRetry={() => void loadMembers(roomName ?? "")}
        />
      ) : presenceState === "loading" ? (
        <SkeletonList rows={2} />
      ) : presenceState === "empty" ? (
        <EmptyState
          title="This room has no members."
          hint="Nobody is enrolled yet. Add a bot below, or check the room's roster read."
        />
      ) : (
        <div className="space-y-1">
          {activePresence.map((entry) => (
            <div key={entry.name} className="flex items-center gap-1">
              <MemberRow
                name={entry.name}
                avatars={props.avatars}
                displayName={entry.displayName}
                role={entry.role}
                state={entry.state}
                dotClass={dot(entry.state)}
                detail={stateLabel(entry)}
                title={
                  entry.source === "unresolved"
                    ? `${entry.name}: no registry or attendance record`
                    : stateLabel(entry)
                      ? `${entry.name} — ${stateLabel(entry)} (reported by ${entry.source.replace(/\+/g, " + ")})`
                      : `${entry.name} — no presence state reported`
                }
                muted={false}
              />
              <EntityLink
                entity={{ kind: "bot", id: entry.name }}
                className="text-xs text-primary hover:underline"
                title={`Open ${entry.name}'s bot profile`}
              >
                profile
              </EntityLink>
              <span className="flex-1" />
              {roomName && (
                <button
                  type="button"
                  onClick={() =>
                    void removeRoomMember(roomName, entry.name)
                      .then(() => {
                        void loadMembers(roomName);
                        void load(true);
                      })
                      .catch((e: unknown) => setError(errMsg(e)))
                  }
                  className="rounded p-0.5 text-xs text-muted-foreground hover:text-destructive cursor-pointer"
                  title={`Remove ${entry.name} from this room`}
                  aria-label={`Remove ${entry.name} from this room`}
                >
                  ✕
                </button>
              )}
            </div>
          ))}
          {unreportedState > 0 && (
            <p className="px-1.5 text-xs text-muted-foreground">
              No presence state was reported for {unreportedState} of{" "}
              {activePresence.length} member
              {activePresence.length === 1 ? "" : "s"}; those rows keep a
              neutral dot.
            </p>
          )}
        </div>
      )}

      {/* Add a bot to the room. The picker lists registry bots that are not
          members yet; adding one is live to every open room via the stream.
          A direct thread takes no added members - the control used to render
          there disabled forever, which reads as a broken button. */}
      {isGroup && workspaceProps.botNames.length > 0 && (
        <div className="flex items-center gap-1.5 pt-1">
          <select
            value={addMemberDraft}
            onChange={(e) => setAddMemberDraft(e.target.value)}
            aria-label="Bot to add to this room"
            className={`${inputCls} !w-auto flex-1 min-w-0 text-xs`}
          >
            <option value="">Add a bot…</option>
            {workspaceProps.botNames
              .filter((name) => !activeMembers.includes(name))
              .map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
          </select>
          <button
            type="button"
            onClick={() => {
              if (!roomName || !addMemberDraft) return;
              void addRoomMember(roomName, addMemberDraft)
                .then(() => {
                  setAddMemberDraft("");
                  void loadMembers(roomName);
                })
                .catch((e: unknown) => setError(errMsg(e)));
            }}
            disabled={!addMemberDraft || !roomName}
            className="rounded-md border border-border/60 px-2 py-1 text-xs hover:bg-muted/40 cursor-pointer disabled:opacity-40"
          >
            Add
          </button>
        </div>
      )}

      {/* Room identity: emoji/color avatar presets that write the room's own
          profile, so the room reads as a place, not a filename. */}
      {roomName && (
        <div className="flex items-center gap-1.5 flex-wrap pt-2 border-t border-border/50">
          <span className="text-xs text-muted-foreground">Room icon:</span>
          {["🚀", "🛠️", "🧠", "📣", "🔥", "🌱"].map((emoji) => (
            <button
              key={emoji}
              type="button"
              onClick={() => {
                void updateGroupProfile(roomName, { avatar_url: emoji })
                  .then(() => openRoom(roomName))
                  .catch((e: unknown) => setError(errMsg(e)));
              }}
              className="rounded-md border border-border/50 px-1.5 py-0.5 text-xs hover:bg-muted/40 cursor-pointer"
              title={`Set the room icon to ${emoji}`}
              aria-label={`Set the room icon to ${emoji}`}
            >
              {emoji}
            </button>
          ))}
          {MEMBER_ACCENTS.map((color) => (
            <button
              key={color}
              type="button"
              onClick={() => {
                void updateGroupProfile(roomName, { avatar_color: color })
                  .then(() => openRoom(roomName))
                  .catch((e: unknown) => setError(errMsg(e)));
              }}
              className="size-4 rounded-full border border-border/50 cursor-pointer"
              style={{ backgroundColor: color }}
              title={`Set the room color to ${color}`}
              aria-label={`Set the room color to ${color}`}
            />
          ))}
        </div>
      )}

      {/* Inherited members: present here, owned by a parent. Never rendered in
          the direct list, because they were not added to this group. */}
      {activeBuckets.inherited.length > 0 && (
        <div className="space-y-1 mt-2">
          <p className="text-xs font-bold text-muted-foreground">
            INHERITED ({activeBuckets.inherited.length})
          </p>
          {activeBuckets.inherited.map((b) => (
            <MembershipPresenceRow
              key={`inh-${b.name}`}
              name={b.name}
              avatars={props.avatars}
              state={
                activePresence.find((p) => p.name === b.name)?.state ?? null
              }
              detail={`via ${b.via}`}
              title={`${b.name} is in this group because ${b.via} includes them — not added here.`}
            />
          ))}
        </div>
      )}

      {/* Rule-matched members: the output of a declared rule, resolved live.
          The rule that granted them is named so a room can be read. */}
      {activeBuckets.ruleMatched.length > 0 && (
        <div className="space-y-1 mt-2">
          <p className="text-xs font-bold text-muted-foreground">
            RULE MATCHED ({activeBuckets.ruleMatched.length})
          </p>
          {activeBuckets.ruleMatched.map((b) => {
            const rule = activeRoster?.rules?.find((r) => r.id === b.rule);
            return (
              <MembershipPresenceRow
                key={`rule-${b.name}`}
                name={b.name}
                avatars={props.avatars}
                state={
                  activePresence.find((p) => p.name === b.name)?.state ?? null
                }
                detail={
                  rule
                    ? rule.label || `${rule.field} ${rule.op} ${rule.value}`
                    : "matched a rule"
                }
                title={
                  rule
                    ? `${b.name} matches ${rule.field} ${rule.op} "${rule.value}" — remove the rule to change this.`
                    : `${b.name} is present by a membership rule.`
                }
              />
            );
          })}
        </div>
      )}

      {/* Excluded members are named rather than silently absent: "in this group
          but pulled out here" is a real state an operator made. */}
      {activeBuckets.excluded.length > 0 && (
        <div className="space-y-1 mt-2">
          <p className="text-xs font-bold text-muted-foreground">
            EXCLUDED ({activeBuckets.excluded.length})
          </p>
          {activeBuckets.excluded.map((name) => {
            const identity = resolveIdentity({ name });
            return (
              <div
                key={`exc-${name}`}
                className="flex items-center gap-2 text-xs px-1.5 py-1 opacity-70"
              >
                <span
                  className="size-2 rounded-full shrink-0 bg-muted-foreground/30"
                  aria-hidden="true"
                />
                <span
                  className="flex-1 truncate font-semibold"
                  style={{ color: identity.accent }}
                >
                  {identity.displayName}
                </span>
                <button
                  type="button"
                  onClick={() => {
                    if (!roomName) return;
                    void setMemberExcluded(roomName, name, false)
                      .then(() => loadMembers(roomName))
                      .catch((e: unknown) => setError(errMsg(e)));
                  }}
                  className="text-xs text-primary hover:underline shrink-0"
                >
                  Include again
                </button>
              </div>
            );
          })}
        </div>
      )}

      {activeBuckets.expired.length > 0 && (
        <div className="space-y-1 mt-2">
          <p className="text-xs font-bold text-muted-foreground">
            EXPIRED ({activeBuckets.expired.length})
          </p>
          {activeBuckets.expired.map((name) => (
            <p
              key={`exp-${name}`}
              className="text-xs text-muted-foreground px-1.5 py-1"
            >
              {name} — borrowed here and past its expiry, so no longer
              participating.
            </p>
          ))}
        </div>
      )}

      {/* A room can list a member the roster cannot resolve. Naming that gap is
          the difference between "this bot is down" and "we have no record of
          this bot". */}
      {activePresence.length > 0 &&
        activeMembers
          .filter((m) => !activePresence.some((p) => p.name === m))
          .map((m) => (
            <p key={m} className="text-xs text-muted-foreground mt-1">
              {m} is listed as a member but was not in the roster read.
            </p>
          ))}

      {isGroup && (
        <div className="space-y-2 pt-2 border-t border-border/50">
          <p className="text-xs font-bold flex items-center gap-1.5">
            <FolderPlus className="size-3.5 text-primary" aria-hidden="true" />
            Groups inside this one
          </p>
          {canNest && (
            <Btn variant="ghost" onClick={() => setSubgroupFor(roomName ?? "")}>
              <FolderPlus className="size-3.5" aria-hidden="true" /> Add a group
              inside
            </Btn>
          )}
          <SubgroupList
            roomName={roomName ?? ""}
            tree={tree}
            onOpen={(name) => void openRoom(name)}
          />
        </div>
      )}
    </section>
  );
}
