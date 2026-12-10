"use client";

// The context rail of an open conversation: who is here, what the room has
// decided, and the group actions that write back. Moved verbatim from the
// Messages section.

import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  Ban,
  Check,
  FolderPlus,
  Info,
  Layers,
  Play,
  Scale,
  Trash2,
  Users,
  X,
} from "lucide-react";
import {
  OPERATOR,
  listRoomRuns,
  senderColor,
  type Breadcrumb,
  type ChatMsg,
  type MemberPresence,
  type RoomActivity,
  type RoomRoster,
  type TreeNode,
} from "@/lib/comm";
import { rosterBuckets } from "@/lib/groups-tree";
import { updateGroupProfile } from "@/lib/groups-profile";
import { errMsg } from "@/lib/http";
import { EntityLink } from "@/components/common/EntityLink";
import { GroupActivityPanel } from "@/components/sections/GroupActivityPanel";
import { GroupProfilePanel } from "@/components/sections/GroupProfilePanel";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Badge, Btn, ErrorBox, Field, inputCls } from "@/components/ui";
import type { CouncilStrategy } from "@/lib/deliberation";
import { Avatar } from "./Avatar";
import { MemberRow } from "./MemberRow";
import { SubgroupList } from "./SubgroupList";
import { presenceDotClass } from "./roster";

export function DetailsPane(props: {
  sel: { kind: "group"; name: string } | { kind: "dm"; peer: string };
  members: string[];
  /** Measured per-member presence; empty when the roster has not been read. */
  presence: MemberPresence[];
  /**
   * Profile pictures keyed by agent name, read from the bot profiles.
   *
   * The details pane lists people, so it must draw the same picture the
   * conversation rows do: a roster read that carries no avatar would render
   * every member here as bare initials and read as "no picture exists".
   */
  avatars?: Record<string, string> | undefined;
  /** Why the roster could not be read, or null. Never conflated with empty. */
  presenceError: string | null;
  /**
   * Live activity, or null when it has not been read yet. `null` renders as
   * *reading…*, never as an empty room — an unread read and a room with nobody
   * working are opposite claims.
   */
  activity: RoomActivity | null;
  /** Why the activity read failed, or null. Never conflated with empty. */
  activityError: string | null;
  /** Whether an activity refresh is in flight, so the control can disable itself. */
  activityBusy: boolean;
  onRefreshActivity: () => Promise<void>;
  /** The split roster (direct / inherited / rule-matched), or null. */
  roster: RoomRoster | null;
  rosterError: string | null;
  buckets: ReturnType<typeof rosterBuckets>;
  /** Both membership counts as one honest headline. */
  headline: string;
  /** Whether this group can take subgroups at all. */
  canNest: boolean;
  crumbs: Breadcrumb[];
  onOpenRoom: (name: string) => void;
  /**
   * Open the project this room is bound to, from the group's own profile.
   *
   * A project's room is where the hub's *Room* shortcut lands, so this is the
   * way back; without it the room names its project and can even unlink it, but
   * never open it.
   */
  onOpenProjectDetails?: ((projectId: string) => void) | undefined;
  onAddSubgroup: (name: string) => void;
  onRefreshRoster: () => Promise<void>;
  onExclude: (bot: string, excluded: boolean) => Promise<void>;
  /** Add one bot to this room (live to every open room via the stream). */
  onAddMember: (bot: string) => Promise<void>;
  /** Remove one bot from this room outright. */
  onRemoveMember: (bot: string) => Promise<void>;
  onRefreshTree: () => void;
  /** The whole forest, so this pane can list the groups nested under itself. */
  tree: TreeNode[];
  messages: ChatMsg[];
  events: Array<Record<string, unknown>>;
  eventsError: string | null;
  botNames: string[];
  onClose: () => void;
  onError: (m: string) => void;
  onRefresh: () => void;
  onDeleteRoom: () => void;
  onAutoRun: (objective: string) => Promise<void>;
  onCancelRun: (runId: string) => Promise<void>;
  council: {
    topic: string;
    strategy: CouncilStrategy;
    busy: boolean;
    result: string | null;
  };
  setCouncil: React.Dispatch<
    React.SetStateAction<{
      topic: string;
      strategy: CouncilStrategy;
      busy: boolean;
      result: string | null;
    }>
  >;
  onCouncil: () => void;
  onPostVerdict: () => void;
  /** True while the verdict is being written to the room, so it cannot double-post. */
  postingVerdict: boolean;
}) {
  /** The bot currently picked in the add-member select. */
  const [addMemberDraft, setAddMemberDraft] = useState("");
  /** Whether the destructive "Delete group" confirmation is open. */
  const [confirmDeleteRoom, setConfirmDeleteRoom] = useState(false);
  /** The room every identity/membership action addresses, or null for a DM. */
  const roomName = props.sel.kind === "group" ? props.sel.name : null;
  const [objective, setObjective] = useState("");
  const [runs, setRuns] = useState<Array<Record<string, unknown>>>([]);
  const [runsError, setRunsError] = useState<string | null>(null);
  /**
   * The pane's action forms are view-only on arrival: starting a supervised
   * run and opening the council each take one explicit control — the same rule
   * the group profile follows. A details pane is read far more often than it is
   * written, so nothing in it is live-editable until asked.
   */
  const [supervising, setSupervising] = useState(false);
  const [openCouncil, setOpenCouncil] = useState(false);
  // A new selection arrives with its forms closed — never the previous room's.
  const paneSelKey = props.sel.kind === "group" ? props.sel.name : props.sel.peer;
  useEffect(() => {
    setSupervising(false);
    setOpenCouncil(false);
  }, [paneSelKey]);
  /**
   * Run lifecycle locks.
   *
   * `POST /api/groups/{name}/runs` mints a NEW run id per request and fans the
   * objective out to one subagent per member plus a moderator pass
   * (backend/app/gateway/routers/groups.py:197). The Play control was
   * `disabled={!objective.trim()}` only, and the objective was cleared in the
   * success path — so a double-click inside the request window started a SECOND
   * autonomous run: duplicate token spend, and two competing runs writing into
   * the same room log. `TeamOpsSection.autoRun` already guards this exact route
   * with `runningGroup`; this control is its twin and had no such lock.
   */
  const [startingRun, setStartingRun] = useState(false);
  const [cancellingRun, setCancellingRun] = useState(false);
  const isGroup = props.sel.kind === "group";

  const startRun = async () => {
    const text = objective.trim();
    if (!text || startingRun) return;
    setStartingRun(true);
    try {
      await props.onAutoRun(text);
      // Only clear the draft once the server has accepted the run.
      setObjective("");
    } catch (e) {
      props.onError(errMsg(e));
    } finally {
      setStartingRun(false);
    }
  };

  const cancelRun = async (runId: string) => {
    if (cancellingRun) return;
    setCancellingRun(true);
    try {
      await props.onCancelRun(runId);
    } catch (e) {
      props.onError(errMsg(e));
    } finally {
      setCancellingRun(false);
    }
  };

  const loadRuns = () => {
    if (props.sel.kind !== "group") {
      setRuns([]);
      setRunsError(null);
      return;
    }
    setRunsError(null);
    listRoomRuns(props.sel.name)
      .then(setRuns)
      .catch((e) => setRunsError(errMsg(e)));
  };

  useEffect(() => {
    // Switching rooms quickly must not let an older listRoomRuns response
    // land after the newer one and show room A's runs in room B's pane.
    let live = true;
    setRuns([]);
    setRunsError(null);
    if (props.sel.kind === "group") {
      const room = props.sel.name;
      listRoomRuns(room)
        .then((result) => { if (live) setRuns(result); })
        .catch((e) => { if (live) setRunsError(errMsg(e)); });
    }
    return () => { live = false; };
  }, [props.sel]);

  const decisions = props.messages.filter(
    (m) => m.kind === "decision" && !m.deleted,
  );
  const blockers = props.messages.filter(
    (m) => ["blocker", "warning", "escalation"].includes(m.kind) && !m.deleted,
  );

  /**
   * The presence dot — the shared vocabulary, so the list rows and this
   * panel never disagree about a colour. Rationale on `presenceDotClass`.
   */
  const dot = presenceDotClass;

  /** Human label for a member row; always says something the server supports. */
  const stateLabel = (entry: MemberPresence) => {
    if (!entry.state) return "state not reported";
    return entry.detail || entry.state;
  };

  return (
    /* The pane was `hidden lg:flex`, so on a viewport narrower than 1024px the
       header's ⓘ button toggled `showDetails` and NOTHING changed on screen —
       the control was inert at exactly the widths a phone or a split window
       uses, while the header still said "tap ⓘ for presence & decisions".
       It is now an overlay below `lg` (so the toggle always does something)
       and a normal column at `lg` and up (so the layout is unchanged where it
       worked).

       Below `lg` it covers the whole detail slot with an OPAQUE surface: the
       earlier translucent `w-72` strip floated at `bg-card/40` on top of the
       transcript, so the chat behind it bled through the panel's gaps and the
       two rendered as one garbled overlapping page. It no longer sits beside
       the conversation list at any narrow width: `MasterDetail` hides that
       list below `lg` whenever a detail exists, so `max-lg:inset-0` is the
       whole containing block and there is no list left to leave uncovered.
       Width below `lg` must be `auto`: an over-constrained absolute drops
       `right`, so a fixed `w-72`/`w-full` would ignore the left edge (a
       `w-full` pane would overflow and push the close button off-screen). */
    <aside
      className="w-72 shrink-0 border-l border-border bg-card/40 flex flex-col min-h-0 max-lg:absolute max-lg:inset-0 max-lg:w-auto max-lg:border-l-0 max-lg:bg-card max-lg:z-30 max-lg:elev-3"
      aria-label="Conversation details"
    >
      <div className="px-3 py-2.5 border-b border-border/60 flex items-center gap-2 bg-card/60">
        <Info className="size-3.5 text-muted-foreground" aria-hidden="true" />
        <p className="text-xs font-bold flex-1">Details</p>
        <button
          type="button"
          onClick={props.onClose}
          className="p-1.5 rounded-lg hover:bg-muted text-muted-foreground"
          aria-label="Close details"
        >
          <X className="size-4" aria-hidden="true" />
        </button>
      </div>
      <div className="flex-1 overflow-y-auto p-3 space-y-4">
        {/* The group's own charter — identity, links, goals, project binding and
            cloning. It reads on its own four routes so a failure here cannot
            blank the roster below, and vice versa: two independent reads of two
            independent subsystems, each with its own honest failure. */}
        {isGroup && (
          <GroupProfilePanel
            roomName={props.sel.kind === "group" ? props.sel.name : ""}
            onError={props.onError}
            onChanged={() => props.onRefresh()}
            onCloned={(name) => props.onOpenRoom(name)}
            onOpenProjectDetails={props.onOpenProjectDetails}
          />
        )}

        {/* This roster is the reason the view exists: every bot in the group,
            with the state the server actually measured. Direct / inherited /
            rule-matched are kept visually distinct because each has a
            different owner and lifetime — flattening them is how a nested
            roster stops making sense. */}
        <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
          <p className="text-xs font-bold flex items-center gap-1.5">
            <Users className="size-3" aria-hidden="true" />
            Members in this group
            <span className="font-normal text-muted-foreground">
              · {props.headline}
            </span>
          </p>
          <GroupActivityPanel
            snapshot={props.activity}
            error={props.activityError}
            busy={props.activityBusy}
            onRefresh={() => void props.onRefreshActivity()}
          />
          {props.rosterError && (
            <ErrorBox
              message={`Membership could not be read — who is here is unknown, not empty. (${props.rosterError})`}
              onRetry={() => void props.onRefreshRoster()}
            />
          )}
          {props.presenceError ? (
            <ErrorBox
              message={`Group roster unavailable — failed to load, not empty. (${props.presenceError})`}
              onRetry={props.onRefresh}
            />
          ) : props.presence.length === 0 ? (
            <p className="text-xs text-muted-foreground">
              {props.members.length === 0
                ? "This room has no members."
                : "Reading who is in this group…"}
            </p>
          ) : (
            <div className="space-y-1">
              {props.presence.map((entry) => (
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
                        : `${entry.name} — ${stateLabel(entry)} (reported by ${entry.source.replace(/\+/g, " + ")})`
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
                    onClick={() => void props.onRemoveMember(entry.name)}
                    className="rounded p-0.5 text-xs text-muted-foreground hover:text-destructive cursor-pointer"
                    title={`Remove ${entry.name} from this room`}
                    aria-label={`Remove ${entry.name} from this room`}
                  >
                    ✕
                  </button>
                  )}
                </div>
              ))}
            </div>
          )}

          {/* Add a bot to the room. The picker lists registry bots that are
              not members yet; adding one is live to every open room via the
              stream. */}
          {props.botNames.length > 0 && (
            <div className="flex items-center gap-1.5 pt-1">
              <select
                value={addMemberDraft}
                onChange={(e) => setAddMemberDraft(e.target.value)}
                aria-label="Bot to add to this room"
                className={`${inputCls} !w-auto flex-1 min-w-0 text-xs`}
              >
                <option value="">Add a bot…</option>
                {props.botNames
                  .filter((name) => !props.members.includes(name))
                  .map((name) => (
                    <option key={name} value={name}>
                      {name}
                    </option>
                  ))}
              </select>
              <button
                type="button"
                onClick={() => {
                  if (!roomName) return;
                  void props.onAddMember(addMemberDraft)
                    .then(() => setAddMemberDraft(""))
                    .catch((e: unknown) => props.onError(e instanceof Error ? e.message : String(e)));
                }}
                disabled={!addMemberDraft || !roomName}
                className="rounded-md border border-border/60 px-2 py-1 text-xs hover:bg-muted/40 cursor-pointer disabled:opacity-40"
              >
                Add
              </button>
            </div>
          )}

          {/* Room identity: emoji/color avatar presets that write the room's
              own profile, so the room reads as a place, not a filename. */}
          <div className="flex items-center gap-1.5 flex-wrap pt-2 border-t border-border/50">
            <span className="text-xs text-muted-foreground">Room icon:</span>
            {["🚀", "🛠️", "🧠", "📣", "🔥", "🌱"].map((emoji) => (
              <button
                key={emoji}
                type="button"
                onClick={() => {
                  if (!roomName) return;
                  void updateGroupProfile(roomName, { avatar_url: emoji })
                    .then(() => props.onRefresh())
                    .catch((e: unknown) => props.onError(e instanceof Error ? e.message : String(e)));
                }}
                className="rounded-md border border-border/50 px-1.5 py-0.5 text-xs hover:bg-muted/40 cursor-pointer"
                title={`Set the room icon to ${emoji}`}
                aria-label={`Set the room icon to ${emoji}`}
              >
                {emoji}
              </button>
            ))}
            {["#35cd71", "#00a0f4", "#e542a3", "#ff8c00"].map((color) => (
              <button
                key={color}
                type="button"
                onClick={() => {
                  if (!roomName) return;
                  void updateGroupProfile(roomName, { avatar_color: color })
                    .then(() => props.onRefresh())
                    .catch((e: unknown) => props.onError(e instanceof Error ? e.message : String(e)));
                }}
                className="size-4 rounded-full border border-border/50 cursor-pointer"
                style={{ backgroundColor: color }}
                title={`Set the room color to ${color}`}
                aria-label={`Set the room color to ${color}`}
              />
            ))}
          </div>

          {/* Inherited members: present here, owned by a parent. Never rendered
              in the direct list, because they were not added to this group. */}
          {props.buckets.inherited.length > 0 && (
            <div className="space-y-1 mt-2">
              <p className="text-xs font-bold text-muted-foreground">
                INHERITED ({props.buckets.inherited.length})
              </p>
              {props.buckets.inherited.map((b) => (
                <MemberRow
                  key={`inh-${b.name}`}
                  name={b.name}
                  avatars={props.avatars}
                  state={
                    props.presence.find((p) => p.name === b.name)?.state ?? null
                  }
                  dotClass={dot(
                    props.presence.find((p) => p.name === b.name)?.state ??
                      null,
                  )}
                  detail={`via ${b.via}`}
                  title={`${b.name} is in this group because ${b.via} includes them — not added here.`}
                  muted
                />
              ))}
            </div>
          )}

          {/* Rule-matched members: the output of a declared rule, resolved live.
              The rule that granted them is named so a room can be read. */}
          {props.buckets.ruleMatched.length > 0 && (
            <div className="space-y-1 mt-2">
              <p className="text-xs font-bold text-muted-foreground">
                RULE MATCHED ({props.buckets.ruleMatched.length})
              </p>
              {props.buckets.ruleMatched.map((b) => {
                const rule = props.roster?.rules?.find((r) => r.id === b.rule);
                return (
                  <MemberRow
                    key={`rule-${b.name}`}
                    name={b.name}
                    avatars={props.avatars}
                    state={
                      props.presence.find((p) => p.name === b.name)?.state ??
                      null
                    }
                    dotClass={dot(
                      props.presence.find((p) => p.name === b.name)?.state ??
                        null,
                    )}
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
                    muted
                  />
                );
              })}
            </div>
          )}

          {/* Excluded members are named rather than silently absent: "in this
              group but pulled out here" is a real state an operator made. */}
          {props.buckets.excluded.length > 0 && (
            <div className="space-y-1 mt-2">
              <p className="text-xs font-bold text-muted-foreground">
                EXCLUDED ({props.buckets.excluded.length})
              </p>
              {props.buckets.excluded.map((name) => (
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
                    style={{ color: senderColor(name) }}
                  >
                    {name}
                  </span>
                  <button
                    type="button"
                    onClick={() => void props.onExclude(name, false)}
                    className="text-xs text-primary hover:underline shrink-0"
                  >
                    Include again
                  </button>
                </div>
              ))}
            </div>
          )}

          {props.buckets.expired.length > 0 && (
            <div className="space-y-1 mt-2">
              <p className="text-xs font-bold text-muted-foreground">
                EXPIRED ({props.buckets.expired.length})
              </p>
              {props.buckets.expired.map((name) => (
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
          {/* A room can list a member the roster cannot resolve. Naming that
              gap is the difference between "this bot is down" and "we have no
              record of this bot". */}
          {props.presence.length > 0 &&
            props.members
              .filter((m) => !props.presence.some((p) => p.name === m))
              .map((m) => (
                <p key={m} className="text-xs text-muted-foreground mt-1">
                  {m} is listed as a member but was not in the roster read.
                </p>
              ))}
        </section>

        {decisions.length > 0 && (
          <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
            <p className="text-xs font-bold flex items-center gap-1.5">
              <Check className="size-3.5 text-agent-status-online" aria-hidden="true" />
              Decisions made ({decisions.length})
            </p>
            <div className="space-y-1.5">
              {decisions.slice(-5).map((d) => (
                <div
                  key={d.id || `${d.sender}-${d.at ?? d.content}`}
                  className="rounded-lg border-l-2 border-agent-status-online bg-muted/40 px-2.5 py-1.5"
                >
                  <p
                    className="text-xs font-semibold"
                    style={{ color: senderColor(d.sender) }}
                  >
                    {d.sender}
                  </p>
                  <p className="text-xs line-clamp-3">{d.content}</p>
                </div>
              ))}
            </div>
          </section>
        )}

        {blockers.length > 0 && (
          <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
            <p className="text-xs font-bold flex items-center gap-1.5">
              <AlertTriangle
                className="size-3.5 text-agent-status-attention"
                aria-hidden="true"
              />
              Needs attention ({blockers.length})
            </p>
            <div className="space-y-1.5">
              {blockers.slice(-4).map((b) => (
                <div
                  key={b.id || `${b.sender}-${b.at ?? b.content}`}
                  className="rounded-lg border-l-2 border-agent-status-attention bg-muted/40 px-2.5 py-1.5"
                >
                  <p className="text-xs font-bold text-agent-status-attention">
                    {b.kind.toUpperCase()} • {b.sender}
                  </p>
                  <p className="text-xs line-clamp-3">{b.content}</p>
                </div>
              ))}
            </div>
          </section>
        )}

        {isGroup && (
          <>
            {/* Groups nested inside this one — the WhatsApp-community shape. */}
            <section className="rounded-xl border border-border/60 bg-card/50 p-2.5 space-y-2">
              <p className="text-xs font-bold flex items-center gap-1.5">
                <Layers className="size-3.5 text-primary" aria-hidden="true" />{" "}
                Groups inside this one
              </p>
              {props.canNest && (
                <Btn
                  variant="ghost"
                  onClick={() =>
                    props.onAddSubgroup(
                      props.sel.kind === "group" ? props.sel.name : "",
                    )
                  }
                >
                  <FolderPlus className="size-3.5" aria-hidden="true" /> Add a
                  group inside
                </Btn>
              )}
              <SubgroupList
                roomName={props.sel.kind === "group" ? props.sel.name : ""}
                tree={props.tree}
                onOpen={props.onOpenRoom}
              />
            </section>

            <section className="rounded-xl border border-border/60 bg-card/50 p-2.5 space-y-2">
              <p className="text-xs font-bold">Supervise the team</p>
              {!supervising ? (
                <Btn
                  variant="ghost"
                  onClick={() => setSupervising(true)}
                  title="Stage an autonomous run goal for this room"
                >
                  <Play className="size-3.5" aria-hidden="true" /> Start a run…
                </Btn>
              ) : (
                <div className="flex gap-2">
                  <input
                    value={objective}
                    onChange={(e) => setObjective(e.target.value)}
                    placeholder="Goal for an autonomous run…"
                    aria-label="Autonomous run goal"
                    className={inputCls}
                  />
                  <Btn
                    variant="ghost"
                    onClick={() => startRun()}
                    disabled={!objective.trim() || !!startingRun}
                    title={
                      startingRun
                        ? "A run is still starting"
                        : "Start one autonomous run for this room"
                    }
                    aria-label="Start an autonomous run for this room"
                  >
                    <Play className="size-3.5" aria-hidden="true" />
                  </Btn>
                  <Btn variant="ghost" onClick={() => setSupervising(false)} disabled={!!startingRun}>
                    Cancel
                  </Btn>
                </div>
              )}
              {runsError ? (
                <ErrorBox
                  message={`Room runs unavailable — failed to load, not empty. (${runsError})`}
                  onRetry={loadRuns}
                />
              ) : (
                runs.length > 0 && (
                  <div className="space-y-1">
                    <p className="text-xs text-muted-foreground">
                      {runs.length} run{runs.length === 1 ? "" : "s"} recorded
                      {runs.length > 5 ? ` — showing the 5 most recent` : ""}
                    </p>
                    {runs.slice(0, 5).map((r, i) => {
                      const rid = String(r.run_id ?? r.id ?? `run-${i}`);
                      const st = String(r.status ?? r.state ?? "");
                      const live = st === "running" || st === "pending";
                      return (
                        <div
                          key={rid}
                          className="flex items-center gap-2 text-xs rounded-lg bg-muted/40 px-2 py-1.5"
                        >
                          <Badge tone={live ? "blue" : "gray"}>
                            {st || "status not reported"}
                          </Badge>
                          <span
                            className="font-mono flex-1 truncate"
                            title={rid}
                          >
                            {rid.slice(0, 16)}
                          </span>
                          {live && (
                            <button
                              type="button"
                              onClick={() => cancelRun(rid)}
                              disabled={!!cancellingRun}
                              className="p-1 rounded hover:bg-muted disabled:opacity-30"
                              title={
                                cancellingRun
                                  ? "A cancel is still in flight"
                                  : `Stop run ${rid}`
                              }
                              aria-label={`Stop run ${rid}`}
                            >
                              <Ban className="size-3.5" aria-hidden="true" />
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                )
              )}
              <Btn variant="danger" onClick={() => setConfirmDeleteRoom(true)}>
                <Trash2 className="size-3.5" aria-hidden="true" /> Delete group
              </Btn>
              <ConfirmDialog
                open={confirmDeleteRoom}
                onCancel={() => setConfirmDeleteRoom(false)}
                onConfirm={async () => {
                  await props.onDeleteRoom();
                  setConfirmDeleteRoom(false);
                }}
                title="Delete this group?"
                description={`"${roomName ?? ""}" and its history are removed. This cannot be undone.`}
                confirmLabel="Delete group"
                destructive
              />
            </section>

            <section className="rounded-xl border border-border/60 bg-card/50 p-2.5 space-y-2">
              <p className="text-xs font-bold inline-flex items-center gap-1.5">
                <Scale className="size-3.5 text-primary" /> Settle a
                disagreement
              </p>
              {!openCouncil ? (
                <Btn
                  variant="ghost"
                  onClick={() => setOpenCouncil(true)}
                  title="Stage a disputed question for the team council"
                >
                  <Scale className="size-3.5" aria-hidden="true" /> Ask the council…
                </Btn>
              ) : (
                <>
                  <Field label="What's disputed?">
                    <input
                      value={props.council.topic}
                      onChange={(e) =>
                        props.setCouncil((c) => ({ ...c, topic: e.target.value }))
                      }
                      placeholder="REST vs GraphQL for the API…"
                      className={inputCls}
                    />
                  </Field>
                  <div className="flex gap-2">
                    <select
                      value={props.council.strategy}
                      onChange={(e) =>
                        props.setCouncil((c) => ({
                          ...c,
                          strategy: e.target.value as CouncilStrategy,
                        }))
                      }
                      className={`${inputCls} !w-auto`}
                      aria-label="Council strategy"
                    >
                      <option value="debate">Debate</option>
                      <option value="council">Council vote</option>
                      <option value="ensemble">Ensemble</option>
                      <option value="single">Single judge</option>
                    </select>
                    <Btn
                      onClick={props.onCouncil}
                      disabled={
                        props.council.busy || props.council.topic.trim().length < 2
                      }
                    >
                      {props.council.busy ? "Deliberating…" : "Ask council"}
                    </Btn>
                    <Btn
                      variant="ghost"
                      onClick={() => setOpenCouncil(false)}
                      disabled={props.council.busy}
                    >
                      Cancel
                    </Btn>
                  </div>
                </>
              )}
              {props.council.result && (
                <div className="space-y-1.5">
                  <pre className="text-xs whitespace-pre-wrap rounded-lg bg-muted/40 p-2 max-h-48 overflow-y-auto">
                    {props.council.result.slice(0, 2000)}
                  </pre>
                  <Btn
                    onClick={props.onPostVerdict}
                    disabled={props.postingVerdict}
                  >
                    {props.postingVerdict
                      ? "Posting…"
                      : "Post as group decision"}
                  </Btn>
                </div>
              )}
            </section>
          </>
        )}

        {props.eventsError ? (
          <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
            <p className="text-xs font-bold">Recent team events</p>
            <p className="text-xs text-destructive">
              Team events unavailable — failed to load, not empty. (
              {props.eventsError})
            </p>
          </section>
        ) : (
          props.events.length > 0 && (
            <section className="rounded-xl border border-border/60 bg-card/50 p-3 space-y-2">
              <p className="text-xs font-bold">Recent team events</p>
              <div className="space-y-1">
                {props.events.slice(0, 6).map((e) => (
                  <p
                    key={String(e.event_id ?? e.id ?? `${e.event_type ?? e.type}-${e.at ?? e.summary}`)}
                    className="text-xs text-muted-foreground rounded-lg bg-muted/40 px-2 py-1.5"
                  >
                    {String(e.event_type ?? e.type ?? "event")} —{" "}
                    {String(e.summary ?? e.description ?? "").slice(0, 100)}
                  </p>
                ))}
              </div>
            </section>
          )
        )}
      </div>
    </aside>
  );
}
