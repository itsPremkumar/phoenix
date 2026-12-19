"use client";

// The Activity tab: the room's live activity snapshot, the decisions and
// blockers its transcript carries, the supervised runs, and the council.
//
// Moved out of the old details pane. Each read keeps its own state: a failed
// activity read never blanks the runs list, and a failed runs read never reads
// as "no runs".

import { useEffect, useState } from "react";
import { AlertTriangle, Ban, Check, Play, Scale } from "lucide-react";
import {
  cancelRoomRun,
  listRoomRuns,
  senderColor,
  startRoomRun,
} from "@/lib/comm";
import { text } from "@/lib/api-envelope";
import type { CouncilStrategy } from "@/lib/deliberation";
import { errMsg } from "@/lib/http";
import { GroupActivityPanel } from "@/components/groups/GroupActivityPanel";
import { Badge, Btn, ErrorBox, Field, SkeletonList, inputCls } from "@/components/ui";
import { railReadState } from "./context-rail";
import type { MessagesModel } from "./useMessagesWorkspace";

const COUNCIL_STRATEGIES: CouncilStrategy[] = [
  "debate",
  "council",
  "ensemble",
  "single",
];

export function ActivityPanel({ model }: { model: MessagesModel }) {
  const {
    activeMsgs,
    activityBusy,
    activityByRoom,
    activityError,
    council,
    loadActivity,
    onCouncil,
    openRoom,
    postVerdict,
    postingVerdict,
    sel,
    setActivityBusy,
    setCouncil,
    setError,
  } = model;

  const [objective, setObjective] = useState("");
  const [runs, setRuns] = useState<Array<Record<string, unknown>>>([]);
  const [runsError, setRunsError] = useState<string | null>(null);
  const [runsLoading, setRunsLoading] = useState(false);
  const [startingRun, setStartingRun] = useState(false);
  const [cancellingRun, setCancellingRun] = useState(false);
  /** Action forms are view-only on arrival; each takes one explicit control. */
  const [supervising, setSupervising] = useState(false);
  const [openCouncil, setOpenCouncil] = useState(false);

  const room = sel && sel.kind === "group" ? sel.name : null;
  const paneSelKey = sel ? (sel.kind === "group" ? sel.name : sel.peer) : "";

  // A new selection arrives with its action forms closed. Adjusted during
  // render (React's "state from props" pattern) instead of in an effect.
  const [prevPaneSelKey, setPrevPaneSelKey] = useState(paneSelKey);
  if (prevPaneSelKey !== paneSelKey) {
    setPrevPaneSelKey(paneSelKey);
    setSupervising(false);
    setOpenCouncil(false);
  }

  // A different room supersedes the run history: reset during render (React's
  // prop-change pattern) instead of in an effect.
  const [readRoom, setReadRoom] = useState(room);
  if (readRoom !== room) {
    setReadRoom(room);
    setRuns([]);
    setRunsError(null);
    setRunsLoading(room !== null);
  }

  // The run history is its own read, settled apart from the forms above.
  useEffect(() => {
    if (!room) return undefined;
    let live = true;
    listRoomRuns(room)
      .then((result) => {
        if (live) setRuns(result);
      })
      .catch((e: unknown) => {
        if (live) setRunsError(errMsg(e));
      })
      .finally(() => {
        if (live) setRunsLoading(false);
      });
    return () => {
      live = false;
    };
  }, [room]);

  if (!sel) return null;
  const isGroup = sel.kind === "group";

  const loadRuns = () => {
    if (!room) return;
    setRunsError(null);
    setRunsLoading(true);
    listRoomRuns(room)
      .then(setRuns)
      .catch((e) => setRunsError(errMsg(e)))
      .finally(() => setRunsLoading(false));
  };

  const runsState = railReadState({
    error: runsError,
    loading: runsLoading,
    count: runs.length,
  });

  const refreshActivity = () => {
    if (!room) return;
    setActivityBusy(true);
    void loadActivity(room).finally(() => setActivityBusy(false));
  };

  const startRun = async () => {
    const text = objective.trim();
    if (!text || startingRun) return;
    if (!room) return;
    setStartingRun(true);
    try {
      await startRoomRun(room, text);
      // Only clear the draft once the server has accepted the run.
      setObjective("");
      await openRoom(room);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setStartingRun(false);
    }
  };

  const cancelRun = async (runId: string) => {
    if (cancellingRun || !room) return;
    setCancellingRun(true);
    try {
      await cancelRoomRun(room, runId);
      await openRoom(room);
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setCancellingRun(false);
    }
  };

  const decisions = activeMsgs.filter((m) => m.kind === "decision" && !m.deleted);
  const blockers = activeMsgs.filter(
    (m) => ["blocker", "warning", "escalation"].includes(m.kind) && !m.deleted,
  );

  return (
    <div className="space-y-3">
      {isGroup ? (
        <GroupActivityPanel
          snapshot={room ? activityByRoom[room] ?? null : null}
          error={room ? activityError[room] ?? null : null}
          busy={activityBusy}
          onRefresh={refreshActivity}
        />
      ) : (
        <p className="text-xs text-muted-foreground rounded-xl border border-border/60 bg-card/50 p-3">
          Live activity is a group-room read. This direct thread shows its
          decisions and attention items instead.
        </p>
      )}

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
                  onClick={() => void startRun()}
                  disabled={!objective.trim() || startingRun}
                  title={
                    startingRun
                      ? "A run is still starting"
                      : "Start one autonomous run for this room"
                  }
                  aria-label="Start an autonomous run for this room"
                >
                  <Play className="size-3.5" aria-hidden="true" />
                </Btn>
                <Btn
                  variant="ghost"
                  onClick={() => setSupervising(false)}
                  disabled={startingRun}
                >
                  Cancel
                </Btn>
              </div>
            )}
            {runsState === "error" ? (
              <ErrorBox
                message={`Room runs unavailable — failed to load, not empty. (${runsError ?? ""})`}
                onRetry={loadRuns}
              />
            ) : runsState === "loading" ? (
              <SkeletonList rows={2} />
            ) : runsState === "empty" ? (
              <p className="text-xs text-muted-foreground">
                No runs recorded for this room yet.
              </p>
            ) : (
              <div className="space-y-1">
                <p className="text-xs text-muted-foreground">
                  {runs.length} run{runs.length === 1 ? "" : "s"} recorded
                  {runs.length > 5 ? " — showing the 5 most recent" : ""}
                </p>
                {runs.slice(0, 5).map((r, i) => {
                  const rid = text(r["run_id"] ?? r["id"], `run-${i}`);
                  const st = text(r["status"] ?? r["state"]);
                  const live = st === "running" || st === "pending";
                  return (
                    <div
                      key={rid}
                      className="flex items-center gap-2 text-xs rounded-lg bg-muted/40 px-2 py-1.5"
                    >
                      <Badge tone={live ? "blue" : "gray"}>
                        {st || "status not reported"}
                      </Badge>
                      <span className="font-mono flex-1 truncate" title={rid}>
                        {rid.slice(0, 16)}
                      </span>
                      {live && (
                        <button
                          type="button"
                          onClick={() => void cancelRun(rid)}
                          disabled={cancellingRun}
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
            )}
          </section>

          <CouncilPanel
            open={openCouncil}
            setOpen={setOpenCouncil}
            council={council}
            setCouncil={setCouncil}
            onCouncil={() => {
              void onCouncil();
            }}
            onPostVerdict={() => {
              void postVerdict();
            }}
            postingVerdict={postingVerdict}
          />
        </>
      )}
    </div>
  );
}

/** Stage a disputed question for the team council, then post its verdict. */
function CouncilPanel(props: {
  open: boolean;
  setOpen: (open: boolean) => void;
  council: MessagesModel["council"];
  setCouncil: MessagesModel["setCouncil"];
  onCouncil: () => void;
  onPostVerdict: () => void;
  postingVerdict: boolean;
}) {
  return (
    <section className="rounded-xl border border-border/60 bg-card/50 p-2.5 space-y-2">
      <p className="text-xs font-bold inline-flex items-center gap-1.5">
        <Scale className="size-3.5 text-primary" aria-hidden="true" />
        Settle a disagreement
      </p>
      {!props.open ? (
        <Btn
          variant="ghost"
          onClick={() => props.setOpen(true)}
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
              onChange={(e) => {
                const strategy = COUNCIL_STRATEGIES.find(
                  (s) => s === e.target.value,
                );
                if (strategy) props.setCouncil((c) => ({ ...c, strategy }));
              }}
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
              disabled={props.council.busy || props.council.topic.trim().length < 2}
            >
              {props.council.busy ? "Deliberating…" : "Ask council"}
            </Btn>
            <Btn
              variant="ghost"
              onClick={() => props.setOpen(false)}
              disabled={props.council.busy}
            >
              Cancel
            </Btn>
          </div>
        </>
      )}
      {props.council.result && (
        <div className="space-y-1.5">
          <p className="text-xs font-semibold text-muted-foreground">
            Council verdict
          </p>
          <div
            className="text-xs whitespace-pre-wrap rounded-lg bg-muted/40 p-2 max-h-48 overflow-y-auto"
          >
            {props.council.result.slice(0, 2000)}
          </div>
          <Btn onClick={props.onPostVerdict} disabled={props.postingVerdict}>
            {props.postingVerdict ? "Posting…" : "Post as group decision"}
          </Btn>
        </div>
      )}
    </section>
  );
}
