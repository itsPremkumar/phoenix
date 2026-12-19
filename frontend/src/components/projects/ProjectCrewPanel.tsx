"use client";
import { useNoticeTimer } from "@/lib/use-notice";

import React, { useCallback, useEffect, useState } from "react";
import {
  getCrew,
  getProjectMemory,
  updateCollaboration,
  type CollaborationSettings,
  type CollaborationPatch,
  type CrewView,
  type ProjectMemory,
  ORCHESTRATION_MODES,
  MENTION_POLICIES,
  CONFLICT_POLICIES,
  LOCK_POLICIES,
} from "@/lib/projects";
import { errMsg } from "@/lib/http";
import { text } from "@/lib/api-envelope";
import { Badge, Btn, ErrorBox, Notice, inputCls } from "@/components/ui";
import { PageTabs, SettingsCard, SettingsRow, StateBoundary } from "@/components/patterns";
import { Radio, Users, MessagesSquare, Settings2, ShieldAlert, RefreshCw, Lock, UserPlus } from "lucide-react";
import Link from "@/components/Link";

/**
 * The crew inspector for one project: who is on it, whether they share a room,
 * what they have agreed, and how they are allowed to coordinate.
 *
 * Everything rendered here comes from `GET /projects/{id}/crew` or
 * `GET /projects/{id}/memory`. A value the server did not send is shown as
 * unknown, never as a healthy default — a solo project says "no room yet", a
 * failed read says so, and neither is dressed up as a working crew.
 */

/** The two domains of the crew read; each is a labelled `tabpanel` below. */
type CrewTab = "roster" | "memory";

const CREW_TABS: Array<{ id: CrewTab; label: string }> = [
  { id: "roster", label: "Crew" },
  { id: "memory", label: "Shared memory" },
];

function crewTabLabel(id: CrewTab): string {
  return CREW_TABS.find((tab) => tab.id === id)?.label ?? id;
}

/**
 * A readable label for a loose memory row: the first field with text, else a
 * bounded JSON preview. The full JSON stays the key, so two long rows that share
 * their first 160 characters cannot collide.
 */
function memoryRowLabel(
  row: Record<string, unknown>,
  keys: readonly string[],
): { key: string; label: string } {
  for (const key of keys) {
    const value = text(row[key]);
    if (value) return { key: value, label: value };
  }
  const json = JSON.stringify(row);
  return { key: json, label: json.slice(0, 160) };
}

export function ProjectCrewPanel(props: {
  projectId: string;
  projectName: string;
  /**
   * Opens the host's real agent picker, when it has one.
   *
   * The panel is rendered from the project hub (whose Crew tab owns "Add
   * agent") and from the in-chat project panel (which has no picker), so the
   * action is optional: the empty crew never points at a control that is not
   * on screen.
   */
  onAddAgent?: () => void;
}) {
  const [crew, setCrew] = useState<CrewView | null>(null);
  const [memory, setMemory] = useState<ProjectMemory | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [showSettings, setShowSettings] = useState(false);
  const [draft, setDraft] = useState<CollaborationSettings | null>(null);
  const [tab, setTab] = useState<CrewTab>("roster");
  const [memoryLoading, setMemoryLoading] = useState(false);
  const [memoryError, setMemoryError] = useState<string | null>(null);
  const titleId = React.useId();

  const { flash } = useNoticeTimer(setNotice, 4000);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const view = await getCrew(props.projectId);
      setCrew(view);
      // Only open the form from stored state; never seed it with a guess.
      setDraft(view.collaboration);
    } catch (err) {
      setError(`The project crew could not be read. ${errMsg(err)}`);
      setCrew(null);
    } finally {
      setLoading(false);
    }
  }, [props.projectId]);

  // Opening a different project resets the panel; adjust during render
  // (React's derived-state pattern) instead of in the read effect.
  const [loadedProjectId, setLoadedProjectId] = useState(props.projectId);
  if (props.projectId !== loadedProjectId) {
    setLoadedProjectId(props.projectId);
    setTab("roster");
    setShowSettings(false);
    setDraft(null);
    setMemory(null);
    setMemoryError(null);
    setMemoryLoading(false);
    setNotice(null);
  }

  useEffect(() => {
    // External read: the loader updates state only after the API answers.
    void (async () => {
      await load();
    })();
  }, [load]);

  const openMemory = async () => {
    setMemoryError(null);
    setMemoryLoading(true);
    try {
      setMemory(await getProjectMemory(props.projectId));
    } catch (err) {
      setMemory(null);
      setMemoryError(`Shared memory could not be read. ${errMsg(err)}`);
    } finally {
      // Cleared unconditionally. Deriving "loading" from `!memory` instead would
      // spin forever on a failed read, showing "Reading…" over an error the user
      // can never see - silence that looks like a pending request.
      setMemoryLoading(false);
    }
  };

  const save = async () => {
    if (!draft || saving) return;
    // Send only what actually changed: an empty patch is a 422, and sending the
    // whole block would make every save look like a full overwrite.
    const patch: CollaborationPatch = {};
    if (!crew) return;
    for (const key of Object.keys(draft) as Array<keyof CollaborationSettings>) {
      if (draft[key] !== crew.collaboration[key]) {
        (patch as Record<string, unknown>)[key] = draft[key];
      }
    }
    if (Object.keys(patch).length === 0) {
      flash("No settings changed.");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      // Render the server's reconciled response, not the draft the user typed.
      const view = await updateCollaboration(props.projectId, patch);
      setCrew(view);
      setDraft(view.collaboration);
      setShowSettings(false);
      flash("Coordination settings saved.");
    } catch (err) {
      setError(`Coordination settings were not saved. ${errMsg(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const selectTab = (id: string) => {
    if (id === "roster") setTab("roster");
    if (id === "memory") {
      setTab("memory");
      void openMemory();
    }
  };

  const members = crew?.members ?? [];
  const room = crew?.room ?? null;
  // A room only exists at 2+ members. Below that the crew is real but has
  // nothing to talk in, and saying so is more useful than a blank panel.
  const needsSecondMember = members.length < 2;

  return (
    <section aria-labelledby={titleId} className="space-y-3">
      <div className="flex items-center gap-2 flex-wrap">
        <h2 id={titleId} className="text-sm font-semibold inline-flex items-center gap-1.5">
          <Users className="size-3.5 text-primary" /> Project crew
        </h2>
        <div className="ml-auto flex items-center gap-2 flex-wrap">
          <Btn variant="ghost" onClick={() => void load()} disabled={loading} title="Re-read the crew from the Gateway">
            <RefreshCw className="size-3.5" /> {loading ? "Reading…" : "Refresh"}
          </Btn>
          <Btn variant="ghost" onClick={() => setShowSettings((v) => !v)}>
            <Settings2 className="size-3.5" /> Coordination
          </Btn>
        </div>
      </div>

      {error && crew && <ErrorBox message={error} onRetry={() => void load()} />}
      {notice && <Notice message={notice} />}

      <StateBoundary
        loading={loading && !crew}
        error={!crew ? error || "The project crew is unavailable." : null}
        onRetry={() => void load()}
        skeleton={<p className="text-xs text-muted-foreground">Reading the project crew…</p>}
      >
        {!crew ? null : (
          <div className="space-y-3">
            <PageTabs
              aria-label="Crew domains"
              variant="segmented"
              items={CREW_TABS.map((entry) => ({
                id: entry.id,
                label: entry.label,
                ...(entry.id === "roster" ? { count: members.length } : {}),
              }))}
              value={tab}
              onChange={selectTab}
            />

            {tab === "roster" && (
              <div role="tabpanel" aria-label={crewTabLabel("roster")} className="space-y-3">
                {/* Room state: absent, parked, and live are three different claims. */}
                <section
                  aria-label="Group room"
                  className="rounded-xl border border-border/60 bg-muted/20 p-3 space-y-1.5"
                >
                  <h3 className="text-xs font-semibold inline-flex items-center gap-1.5">
                    <MessagesSquare className="size-3.5 text-primary" /> Group room
                  </h3>
                  {room ? (
                    <div className="flex items-center gap-2 flex-wrap text-xs">
                      <span className="font-medium">{room.name || "Unnamed room"}</span>
                      <Badge tone={room.parked ? "amber" : "green"}>{room.parked ? "parked" : "active"}</Badge>
                      <Badge tone="blue">{room.mode}</Badge>
                      <span className="text-muted-foreground">
                        {room.members.length} member{room.members.length === 1 ? "" : "s"} · {room.message_count} message
                        {room.message_count === 1 ? "" : "s"}
                      </span>
                      <span className="text-muted-foreground">
                        Moderated by {room.moderator ? room.moderator : "the first member"}
                      </span>
                    </div>
                  ) : (
                    <p className="text-xs text-muted-foreground">
                      {needsSecondMember
                        ? `No room yet — a shared room opens once this project has 2 agents. It has ${members.length}.`
                        : "No room reported by the server."}
                    </p>
                  )}
                  {room?.parked && (
                    <p className="text-xs text-agent-status-attention">
                      The room is parked with its history kept. Add an agent to resume it.
                    </p>
                  )}
                </section>

                <section aria-label="Crew members" className="space-y-1.5">
                  <h3 className="text-xs font-semibold inline-flex items-center gap-1.5">
                    <Users className="size-3.5 text-primary" /> Crew members ({members.length})
                  </h3>
                  {members.length === 0 ? (
                    <div className="space-y-1.5">
                      <p className="text-xs text-muted-foreground">
                        No agents are attached to this project yet.
                      </p>
                      {props.onAddAgent && (
                        <Btn variant="ghost" onClick={props.onAddAgent}>
                          <UserPlus className="size-3.5" /> Add agent
                        </Btn>
                      )}
                    </div>
                  ) : (
                    <div className="space-y-1.5">
                      {members.map((member) => (
                        <div
                          key={member.bot_name}
                          className="flex items-center gap-2 rounded-lg border border-border/60 bg-card px-2.5 py-2"
                        >
                          <span className="min-w-0 flex-1">
                            {/*
                              A member row is a project UI, so the name leads to that
                              agent's full record — the inspector's crew rows already
                              do, and this panel is rendered from two places (the
                              project card and the in-chat project panel) where the
                              same expectation holds.
                            */}
                            <Link
                              href={`/bots/${encodeURIComponent(member.bot_name)}`}
                              className="block text-xs font-medium truncate hover:text-primary hover:underline"
                              title={`Open ${member.bot_name}'s full profile: soul, capabilities, skills, model and performance`}
                            >
                              {member.bot_name}
                            </Link>
                            <span className="block text-xs text-muted-foreground">
                              {member.role_in_project}
                              {member.current_task_id ? ` · on ${member.current_task_id}` : ""}
                            </span>
                          </span>
                          <Badge tone={member.status === "active" ? "green" : member.status === "blocked" ? "red" : "gray"}>
                            {member.status}
                          </Badge>
                          {member.blocked_reason && (
                            <span className="text-xs text-destructive inline-flex items-center gap-1" title={member.blocked_reason}>
                              <ShieldAlert className="size-3" /> blocked
                            </span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </section>

                {crew.active_locks.length > 0 && (
                  <section
                    aria-label="Active locks"
                    className="rounded-xl border border-border/60 bg-muted/20 p-3 space-y-1.5"
                  >
                    <h3 className="text-xs font-semibold inline-flex items-center gap-1.5">
                      <Lock className="size-3.5 text-primary" /> Active locks ({crew.active_locks.length})
                    </h3>
                    {crew.active_locks.map((held) => (
                      <p key={`${held.resource ?? ""}-${held.holder ?? ""}`} className="text-xs text-muted-foreground">
                        <span className="font-mono break-all">{held.resource || "resource not reported"}</span>
                        {" — by "}
                        {held.holder ?? "holder not reported"}
                      </p>
                    ))}
                  </section>
                )}

                {crew.recent_events.length > 0 && (
                  <details className="rounded-xl border border-border/60 bg-card p-3">
                    <summary className="text-xs font-semibold cursor-pointer">
                      Recent crew events ({crew.recent_events.length})
                    </summary>
                    <div className="mt-2 space-y-1">
                      {crew.recent_events.slice(0, 12).map((event) => {
                        const type = text(event["type"], "event");
                        const actor = text(event["actor"], "system");
                        const detail = event["detail"] ? JSON.stringify(event["detail"]) : "";
                        return (
                          <p key={`${type}-${actor}-${detail}`} className="text-xs text-muted-foreground font-mono">
                            {type} · {actor}
                            {detail ? ` · ${detail.slice(0, 120)}` : ""}
                          </p>
                        );
                      })}
                    </div>
                  </details>
                )}
              </div>
            )}

            {tab === "memory" && (
              <div role="tabpanel" aria-label={crewTabLabel("memory")} className="space-y-3">
                <MemoryPanel
                  projectId={props.projectId}
                  memory={memory}
                  loading={memoryLoading}
                  error={memoryError}
                  onRetry={() => void openMemory()}
                />
              </div>
            )}

            {showSettings && draft && (
              <CollaborationForm
                draft={draft}
                crew={crew}
                saving={saving}
                onChange={setDraft}
                onSave={() => void save()}
                onCancel={() => { setDraft(crew.collaboration); setShowSettings(false); }}
              />
            )}
          </div>
        )}
      </StateBoundary>
    </section>
  );
}

/**
 * The three-level shared memory an agent would see, rendered for a human.
 *
 * A missing digest or brief is a real state — the crew has not talked yet — and
 * is labelled as such rather than filled with an empty-string success.
 */
function MemoryPanel(props: {
  projectId: string;
  memory: ProjectMemory | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
}) {
  const memory = props.memory;
  const briefs = memory ? Object.entries(memory.member_briefs) : [];
  const pending = memory ? Object.entries(memory.pending_mentions).filter(([, items]) => items.length > 0) : [];

  return (
    <StateBoundary
      loading={props.loading}
      error={props.error ?? (!memory ? "Shared memory could not be read for this project." : null)}
      onRetry={props.onRetry}
      skeleton={<p className="text-xs text-muted-foreground">Reading shared memory…</p>}
    >
      {!memory ? null : (
        <div className="space-y-3">
          <div className="grid sm:grid-cols-3 gap-2">
            <div className="rounded-xl border border-border/60 bg-card px-3 py-2">
              <p className="text-xs text-muted-foreground">Goal</p>
              <p className="text-xs mt-0.5">{memory.goal || "Not set"}</p>
            </div>
            <div className="rounded-xl border border-border/60 bg-card px-3 py-2">
              <p className="text-xs text-muted-foreground">Phase</p>
              <p className="text-xs mt-0.5">{memory.phase || "Not set"}</p>
            </div>
            <div className="rounded-xl border border-border/60 bg-card px-3 py-2">
              <p className="text-xs text-muted-foreground">Constitution</p>
              <p className="text-xs mt-0.5 font-mono">
                {memory.constitution_hash && memory.constitution_hash !== "none" ? memory.constitution_hash : "none"}
              </p>
            </div>
          </div>

          <section
            aria-label="Conversation digest"
            className="rounded-xl border border-border/60 bg-muted/20 p-3 space-y-1.5"
          >
            <div className="flex items-center justify-between gap-2">
              <h3 className="text-xs font-semibold">Conversation digest</h3>
              {memory.transcript_digest && (
                <span className="text-xs text-muted-foreground">
                  {memory.transcript_digest.total} message
                  {memory.transcript_digest.total === 1 ? "" : "s"} total
                </span>
              )}
            </div>
            {!memory.transcript_digest ? (
              <p className="text-xs text-muted-foreground">
                The server did not report a transcript digest for this project.
              </p>
            ) : memory.transcript_digest.messages.length === 0 && !memory.transcript_digest.summary ? (
              <p className="text-xs text-muted-foreground">
                No group transcript yet — the crew has not held a room conversation.
              </p>
            ) : (
              <div className="space-y-1">
                {memory.transcript_digest.summary && (
                  <p className="text-xs text-muted-foreground border-l-2 border-border pl-2">
                    Earlier: {memory.transcript_digest.summary}
                  </p>
                )}
                {memory.transcript_digest.messages.map((message) => (
                  <p key={`${message.from}-${message.intent}-${message.text}`} className="text-xs">
                    <strong>{message.from}</strong>
                    <span className="text-muted-foreground"> ({message.intent})</span>
                    <span className="text-muted-foreground"> — {message.text}</span>
                  </p>
                ))}
              </div>
            )}
          </section>

          {pending.length > 0 && (
            <section
              aria-label="Unanswered mentions"
              className="rounded-xl border border-agent-status-attention/30 bg-agent-status-attention/5 p-3 space-y-1.5"
            >
              <h3 className="text-xs font-semibold inline-flex items-center gap-1.5">
                <Radio className="size-3.5" /> Unanswered mentions ({pending.length})
              </h3>
              {pending.map(([bot, items]) => (
                <p key={bot} className="text-xs text-muted-foreground">
                  <strong>{bot}</strong>: {items.length} awaiting a reply
                </p>
              ))}
            </section>
          )}

          {briefs.length > 0 && (
            <section
              aria-label="Member briefs"
              className="rounded-xl border border-border/60 bg-card p-3 space-y-1.5"
            >
              <h3 className="text-xs font-semibold">Member briefs</h3>
              {briefs.map(([bot, brief]) => (
                <p key={bot} className="text-xs text-muted-foreground">
                  <strong>{bot}</strong>: {brief}
                </p>
              ))}
            </section>
          )}

          {memory.open_questions.length > 0 && (
            <section
              aria-label="Open questions"
              className="rounded-xl border border-border/60 bg-card p-3 space-y-1.5"
            >
              <h3 className="text-xs font-semibold">Open questions ({memory.open_questions.length})</h3>
              {memory.open_questions.map((question) => {
                const { key, label } = memoryRowLabel(question, ["text", "question"]);
                return (
                  <p key={key} className="text-xs text-muted-foreground">
                    {label}
                  </p>
                );
              })}
            </section>
          )}

          {memory.recent_decisions.length > 0 && (
            <section
              aria-label="Recent decisions in memory"
              className="rounded-xl border border-border/60 bg-card p-3 space-y-1.5"
            >
              <h3 className="text-xs font-semibold">Recent decisions ({memory.recent_decisions.length})</h3>
              {memory.recent_decisions.map((decision) => {
                const { key, label } = memoryRowLabel(decision, ["title", "summary"]);
                return (
                  <p key={key} className="text-xs text-muted-foreground">
                    {label}
                  </p>
                );
              })}
            </section>
          )}
        </div>
      )}
    </StateBoundary>
  );
}

/**
 * Advanced coordination settings.
 *
 * Enum selects are built from the known values *plus whatever the server
 * currently has*, so a mode introduced by a newer Gateway is displayed rather
 * than silently snapped back to "moderated" the moment the form is saved.
 */
function CollaborationForm(props: {
  draft: CollaborationSettings;
  crew: CrewView;
  saving: boolean;
  onChange: (next: CollaborationSettings) => void;
  onSave: () => void;
  onCancel: () => void;
}) {
  const set = <K extends keyof CollaborationSettings>(key: K, value: CollaborationSettings[K]) =>
    props.onChange({ ...props.draft, [key]: value });

  const enumOptions = (known: readonly string[], current: string) =>
    known.includes(current) ? known : [current, ...known];

  return (
    <SettingsCard title="Coordination settings">
      <SettingsRow label="Orchestration mode" description="How the crew takes turns once it has a room.">
        <select
          value={props.draft.orchestration_mode}
          onChange={(e) => set("orchestration_mode", e.target.value)}
          className={`${inputCls} w-44`}
          aria-label="Orchestration mode"
        >
          {enumOptions(ORCHESTRATION_MODES, props.draft.orchestration_mode).map((mode) => (
            <option key={mode} value={mode}>{mode}</option>
          ))}
        </select>
      </SettingsRow>

      <SettingsRow label="Moderator" description="Leave empty to let the server pick the architect, else the first member.">
        <select
          value={props.draft.moderator || ""}
          onChange={(e) => set("moderator", e.target.value || null)}
          className={`${inputCls} w-44`}
          aria-label="Moderator"
        >
          <option value="">Automatic</option>
          {props.crew.members.map((member) => (
            <option key={member.bot_name} value={member.bot_name}>{member.bot_name}</option>
          ))}
          {/* A moderator the roster no longer lists must stay visible. */}
          {props.draft.moderator && !props.crew.members.some((m) => m.bot_name === props.draft.moderator) && (
            <option value={props.draft.moderator}>{props.draft.moderator} (not on the crew)</option>
          )}
        </select>
      </SettingsRow>

      <SettingsRow label="Mention policy" description="Strict replies only to mentioned agents; advisory allows more.">
        <select
          value={props.draft.mention_policy}
          onChange={(e) => set("mention_policy", e.target.value)}
          className={`${inputCls} w-44`}
          aria-label="Mention policy"
        >
          {enumOptions(MENTION_POLICIES, props.draft.mention_policy).map((policy) => (
            <option key={policy} value={policy}>{policy}</option>
          ))}
        </select>
      </SettingsRow>

      <SettingsRow label="Conflict policy" description="What happens when two agents touch the same thing.">
        <select
          value={props.draft.conflict_policy}
          onChange={(e) => set("conflict_policy", e.target.value)}
          className={`${inputCls} w-44`}
          aria-label="Conflict policy"
        >
          {enumOptions(CONFLICT_POLICIES, props.draft.conflict_policy).map((policy) => (
            <option key={policy} value={policy}>{policy}</option>
          ))}
        </select>
      </SettingsRow>

      <SettingsRow label="Lock policy" description="Strict blocks a second writer; advisory only warns.">
        <select
          value={props.draft.lock_policy}
          onChange={(e) => set("lock_policy", e.target.value)}
          className={`${inputCls} w-44`}
          aria-label="Lock policy"
        >
          {enumOptions(LOCK_POLICIES, props.draft.lock_policy).map((policy) => (
            <option key={policy} value={policy}>{policy}</option>
          ))}
        </select>
      </SettingsRow>

      <SettingsRow label="Max concurrent speakers" description="How many agents may hold the floor at once.">
        <input
          type="number"
          min={1}
          value={props.draft.max_concurrent_speakers}
          onChange={(e) => set("max_concurrent_speakers", Number(e.target.value) || 1)}
          className={`${inputCls} w-44`}
          aria-label="Max concurrent speakers"
        />
      </SettingsRow>

      <SettingsRow label="Memory budget (chars)" description="Shared-memory budget before the oldest content is summarised.">
        <input
          type="number"
          min={1}
          value={props.draft.memory_budget_chars}
          onChange={(e) => set("memory_budget_chars", Number(e.target.value) || 1)}
          className={`${inputCls} w-44`}
          aria-label="Memory budget"
        />
      </SettingsRow>

      <SettingsRow label="Standup interval (turns)" description="How often the crew posts a shared status digest.">
        <input
          type="number"
          min={1}
          value={props.draft.standup_interval_turns}
          onChange={(e) => set("standup_interval_turns", Number(e.target.value) || 1)}
          className={`${inputCls} w-44`}
          aria-label="Standup interval"
        />
      </SettingsRow>

      <div className="flex items-center gap-3 flex-wrap py-3">
        <label className="inline-flex items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            checked={props.draft.auto_handoff}
            onChange={(e) => set("auto_handoff", e.target.checked)}
            className="accent-primary"
          />
          Hand work to the next agent automatically
        </label>
        <label className="inline-flex items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            checked={props.draft.require_evidence}
            onChange={(e) => set("require_evidence", e.target.checked)}
            className="accent-primary"
          />
          Require evidence before work is marked done
        </label>
      </div>

      <div className="flex gap-2 py-3">
        <Btn onClick={props.onSave} disabled={props.saving}>
          {props.saving ? "Saving…" : "Save settings"}
        </Btn>
        <Btn variant="ghost" onClick={props.onCancel} disabled={props.saving}>
          Cancel
        </Btn>
      </div>
      <p className="text-xs text-muted-foreground py-3">
        Saved to this project&apos;s own coordination policy
        {props.crew.room ? " and re-applied to its group room." : ". A group room is created once the crew has 2 agents."}
      </p>
    </SettingsCard>
  );
}
