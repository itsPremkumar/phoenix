"use client";

import { MessagesSquare, Play, Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { MentionComposer } from "@/components/groups/MentionComposer";
import { OpsCard, type ReadErrorMap, rowStamp, textOf } from "@/components/teamops/shared";
import { Badge, Btn, EmptyState, ErrorBox, Field, inputCls, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { createGroup, type GroupRoom, groupMessages, startGroupRun } from "@/lib/teamops";
import type { TimeInput } from "@/lib/time";

/** The Group chats subtab: room creation, room messages and autonomous runs. */
export function GroupsPanel(props: {
  groups: GroupRoom[];
  loading: boolean;
  readErrors: ReadErrorMap;
  load: () => Promise<void>;
  act: (fn: () => Promise<void>, ok?: string) => Promise<void>;
  flash: (message: string) => void;
  setError: (value: string | null) => void;
}) {
  const { groups, loading, readErrors, load, act, flash, setError } = props;
  const [groupName, setGroupName] = useState("");
  const [groupMembers, setGroupMembers] = useState("");
  const [openGroup, setOpenGroup] = useState<string | null>(null);
  const [groupObjective, setGroupObjective] = useState("");
  /**
   * Per-room message-load state. `null` means "not loaded yet", which is a
   * different claim from `[]` ("the room is quiet"). The client used to swallow
   * a failed read into `[]`, so a 404/500 rendered "No messages yet — say hello
   * below" and this catch could never fire.
   */
  const [groupMsgs, setGroupMsgs] = useState<Record<string, Array<Record<string, unknown>> | null>>(
    {},
  );
  const [groupMsgError, setGroupMsgError] = useState<Record<string, string | null>>({});
  /** Room whose autonomous run is in flight; blocks a duplicate start. */
  const [runningGroup, setRunningGroup] = useState<string | null>(null);

  const autoRun = async (name: string) => {
    if (runningGroup) return;
    const objective = groupObjective.trim();
    if (!objective) return;
    setRunningGroup(name);
    try {
      await startGroupRun(name, objective);
      // Only clear the draft once the server has accepted the run.
      setGroupObjective("");
      flash(`Autonomous run started for ${name}.`);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setRunningGroup(null);
    }
  };

  /**
   * Read one room's messages. The first open and every Retry take this same
   * path, so a retry cannot drift from what the initial read did.
   */
  const loadGroupMessages = async (name: string) => {
    // Clear the old failure first: a success below must not leave it on screen,
    // and a second failure replaces it with its own reason.
    setGroupMsgError((prev) => ({ ...prev, [name]: null }));
    try {
      const ms = await groupMessages(name);
      setGroupMsgs((prev) => ({ ...prev, [name]: ms }));
    } catch (e) {
      // A failed read is NOT an empty room: say so, with the server's reason.
      setGroupMsgError((prev) => ({ ...prev, [name]: errMsg(e) }));
      setGroupMsgs((prev) => ({ ...prev, [name]: null }));
    }
  };

  const openMessages = async (name: string) => {
    const isOpen = openGroup === name;
    setOpenGroup(isOpen ? null : name);
    // `null` is a failed read, not a loaded one: reopening asks again instead
    // of leaving the room stuck on the old error with no way back.
    if (!isOpen && groupMsgs[name] == null) await loadGroupMessages(name);
  };

  return (
    <div role="tabpanel" aria-label="Group chats" className="space-y-3 focus-visible:outline-none">
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <Field
          label="New group room"
          hint="Comma-separated member bot names, e.g. researcher, reviewer."
        >
          <div className="flex flex-col sm:flex-row gap-2">
            <input
              value={groupName}
              onChange={(e) => setGroupName(e.target.value)}
              placeholder="Room name…"
              className={inputCls}
              aria-label="Group room name"
            />
            <input
              value={groupMembers}
              onChange={(e) => setGroupMembers(e.target.value)}
              placeholder="researcher, reviewer"
              className={inputCls}
              aria-label="Group members"
            />
            <Btn
              onClick={() => {
                if (groupName.trim())
                  void act(
                    () =>
                      createGroup(
                        groupName.trim(),
                        groupMembers
                          .split(",")
                          .map((m) => m.trim())
                          .filter(Boolean),
                      ).then(() => {
                        setGroupName("");
                        setGroupMembers("");
                      }),
                    "Room created.",
                  );
              }}
              disabled={!groupName.trim()}
            >
              <Plus className="size-3.5" /> Create
            </Btn>
          </div>
        </Field>
      </div>
      <OpsCard
        id="teamops-group-rooms"
        title="Group rooms"
        description="Open a room to read its messages, mention bots, or start an autonomous run."
        icon={<MessagesSquare className="size-4" />}
      >
        {loading ? (
          <SkeletonList rows={4} />
        ) : readErrors.groups ? (
          <ErrorBox
            message={`Group rooms could not be read — this is a fetch failure, not an empty room list. (${readErrors.groups})`}
            onRetry={() => void load()}
          />
        ) : groups.length === 0 ? (
          <EmptyState
            title="No group rooms"
            hint="Create one above to let several bots discuss with turn-taking."
          />
        ) : (
          groups.map((g) => {
            // Read once per render so the message list's three states
            // (undefined / null / []) are distinguishable below.
            const loaded = groupMsgs[g.name];
            return (
              <div key={g.name} className="rounded-xl border border-border/60 bg-card">
                <button
                  type="button"
                  className="flex items-center gap-2 px-4 py-3 cursor-pointer text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
                  onClick={() => void openMessages(g.name)}
                >
                  <span className="block text-sm font-semibold flex-1">
                    {g.name || "unnamed room — the server sent no name"}
                  </span>
                  {/* "0 members" claims a measured empty roster. A room whose
                      member list the server did not send has an unknown one. */}
                  <span className="text-xs text-muted-foreground">
                    {g.members.length === 0
                      ? "member list not reported"
                      : `${g.members.length} members`}
                  </span>
                  {g.status ? (
                    <Badge tone="gray">{g.status}</Badge>
                  ) : (
                    <span className="text-xs text-muted-foreground">status not reported</span>
                  )}
                </button>
                {openGroup === g.name && (
                  <div className="px-4 pb-4 border-t border-border/50 pt-3 space-y-2">
                    <div className="space-y-1.5 max-h-56 overflow-y-auto">
                      {/* Three states, only one of which is an empty room.
                          `loaded` is read into a local so the narrowing is
                          explicit: undefined = not read yet, null = the read
                          produced no list, [] = the room is genuinely quiet. */}
                      {groupMsgError[g.name] ? (
                        <div className="space-y-1">
                          <p className="text-xs text-destructive">
                            Could not read this room&apos;s messages — {groupMsgError[g.name]}
                          </p>
                          <Btn variant="ghost" onClick={() => void loadGroupMessages(g.name)}>
                            <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                          </Btn>
                        </div>
                      ) : loaded == null ? (
                        <div className="space-y-1">
                          <p className="text-xs text-muted-foreground">
                            {loaded === undefined
                              ? "Loading messages…"
                              : "Messages unavailable — the Gateway did not return this room's history."}
                          </p>
                          {loaded === null && (
                            <Btn variant="ghost" onClick={() => void loadGroupMessages(g.name)}>
                              <RefreshCw className="size-3.5" aria-hidden="true" /> Retry
                            </Btn>
                          )}
                        </div>
                      ) : loaded.length === 0 ? (
                        <p className="text-xs text-muted-foreground">
                          No messages yet — say hello below.
                        </p>
                      ) : (
                        loaded.slice(-20).map((m) => (
                          <div
                            key={`${textOf(m["author"]) ?? textOf(m["bot"]) ?? textOf(m["role"]) ?? "bot"}-${textOf(m["created_at"]) ?? textOf(m["timestamp"]) ?? textOf(m["at"]) ?? ""}-${(textOf(m["content"]) ?? textOf(m["text"]) ?? "").slice(0, 40)}`}
                            className="text-xs rounded-lg bg-muted/40 px-2.5 py-1.5"
                          >
                            <span className="font-semibold">
                              {textOf(m["author"]) ??
                                textOf(m["bot"]) ??
                                textOf(m["role"]) ??
                                "bot"}
                              :{" "}
                            </span>
                            {(
                              textOf(m["content"]) ??
                              textOf(m["text"]) ??
                              JSON.stringify(m) ??
                              ""
                            ).slice(0, 500)}
                            {rowStamp(
                              (m["created_at"] ?? m["timestamp"] ?? m["at"] ?? null) as TimeInput,
                            )}
                          </div>
                        ))
                      )}
                    </div>
                    <MentionComposer
                      room={g.name}
                      mode={g.mode ?? null}
                      moderator={g.moderator ?? null}
                      onSent={async () => {
                        const ms = await groupMessages(g.name);
                        setGroupMsgs((p) => ({ ...p, [g.name]: ms }));
                        // A successful send+re-read also clears an earlier failure.
                        setGroupMsgError((p) => ({ ...p, [g.name]: null }));
                      }}
                    />
                    <div className="flex gap-2">
                      <input
                        value={groupObjective}
                        onChange={(e) => setGroupObjective(e.target.value)}
                        placeholder="Autonomous goal, e.g. Draft the launch plan…"
                        className={inputCls}
                        aria-label="Autonomous run objective"
                      />
                      {/* Shape 5: POST /groups/{name}/runs mints a NEW run id per
                          request (backend/app/gateway/routers/groups.py:227) and
                          each run fans out to a subagent per member plus a
                          moderator pass. The objective used to be cleared only in
                          the `.then`, so a second click inside the request window
                          started a SECOND autonomous run — duplicate token spend
                          and a second record — while the button only disabled on
                          an EMPTY input. */}
                      <Btn
                        variant="ghost"
                        onClick={() => {
                          if (groupObjective.trim()) void autoRun(g.name);
                        }}
                        disabled={!groupObjective.trim() || runningGroup === g.name}
                      >
                        <Play className="size-3.5" />{" "}
                        {runningGroup === g.name ? "Starting…" : "Auto-run"}
                      </Btn>
                    </div>
                  </div>
                )}
              </div>
            );
          })
        )}
      </OpsCard>
    </div>
  );
}
