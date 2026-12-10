"use client";
import { useNoticeTimer } from "@/lib/use-notice";

import React, { useEffect, useState } from "react";
import { DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import { listScheduledTasks, createScheduledTask, pauseTask, resumeTask, triggerTask, deleteTask, taskRuns, previewCron, describeSchedule, ScheduledTask } from "@/lib/scheduled";
import { browserTimezone } from "@/lib/time";
import { Section, EmptyState, ErrorBox, Notice, Btn, Badge, Field, SkeletonList, inputCls } from "@/components/ui";
import { errMsg } from "@/lib/http";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Plus, Pause, Play, Zap, Trash2, RefreshCw, History } from "lucide-react";

interface Draft {
  title: string;
  prompt: string;
  schedule_type: "cron" | "interval";
  cron: string;
  interval_seconds: number;
  timezone: string;
  assistant_id: string;
}

const EMPTY_DRAFT: Draft = { title: "", prompt: "", schedule_type: "cron", cron: "0 9 * * *", interval_seconds: 3600, timezone: "UTC", assistant_id: "" };

export function ScheduledSection(props: { bots: Array<{ name: string; display_name: string }> }) {
  const [tasks, setTasks] = useState<ScheduledTask[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [showForm, setShowForm] = useState(false);
  const [draft, setDraft] = useState(EMPTY_DRAFT);
  const [preview, setPreview] = useState<string[]>([]);
  /**
   * The create request is a durable POST that inserts a schedule row, so a
   * double-click used to insert TWO schedules — and both would then run the
   * prompt on their own timer. `saving` is the in-flight lock; it is checked
   * synchronously at the top of the handler and the button is disabled from
   * the same state, so a second click cannot pass the guard.
   */
  const [saving, setSaving] = useState(false);
  /** Task id currently being mutated, so one row's buttons disable alone. */
  const [actingOn, setActingOn] = useState<string | null>(null);
  const [runsFor, setRunsFor] = useState<string | null>(null);
  const [runsByTask, setRunsByTask] = useState<Record<string, Array<Record<string, unknown>>>>({});
  const [loadingRunsFor, setLoadingRunsFor] = useState<string | null>(null);
  /** The schedule staged for deletion; the ConfirmDialog owns the decision. */
  const [deleteTarget, setDeleteTarget] = useState<ScheduledTask | null>(null);

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      setTasks(await listScheduledTasks());
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    load();
  }, []);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const onPreview = async () => {
    try {
      setPreview(await previewCron(draft.cron || "0 9 * * *", draft.timezone || browserTimezone()));
    } catch (e) {
      setError(errMsg(e));
    }
  };

  // A scheduled task is a durable record AND an autonomous future action: every
  // row also owns a recurring agent run. The lock is keyed by id so one row's
  // request never freezes the rest of the list.
  const onCreate = async () => {
    if (saving) return;
    if (!draft.title.trim() || !draft.prompt.trim()) {
      setError("Give the task a title and tell the agent what to do.");
      return;
    }
    setSaving(true);
    try {
      await createScheduledTask({
        title: draft.title.trim(),
        prompt: draft.prompt.trim(),
        schedule_type: draft.schedule_type,
        cron: draft.cron,
        interval_seconds: draft.interval_seconds,
        timezone: draft.timezone || browserTimezone(),
        ...(draft.assistant_id ? { assistant_id: draft.assistant_id } : {}),
      });
      setDraft(EMPTY_DRAFT);
      setShowForm(false);
      flash("Scheduled — the agent will run this automatically.");
      await load();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setSaving(false);
    }
  };

  // `triggerTask` starts a real agent run and `deleteTask` removes a record, so
  // the same double-click hazard applies per row. `actingOn` disables only the
  // row being mutated, leaving the rest of the list usable.
  const act = async (id: string, fn: () => Promise<void>, ok: string) => {
    if (actingOn) return;
    setActingOn(id);
    try {
      await fn();
      flash(ok);
      await load();
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setActingOn(null);
    }
  };

  const toggleRuns = async (id: string) => {
    if (runsFor === id) {
      setRunsFor(null);
      return;
    }
    setRunsFor(id);
    setLoadingRunsFor(id);
    try {
      const runs = await taskRuns(id);
      setRunsByTask((current) => ({ ...current, [id]: runs }));
    } catch (e) {
      setError(errMsg(e));
    } finally {
      setLoadingRunsFor(null);
    }
  };

  return (
    <Section
      title="Scheduled tasks"
      hint="Put the agent on autopilot: a morning briefing, a weekly report, a check every hour. Each run happens on its own — trigger one manually any time."
      actions={
        <>
          <Btn variant="ghost" onClick={load}>
            <RefreshCw className="size-3.5" /> Refresh
          </Btn>
          <Btn onClick={() => { setShowForm((v) => !v); setDraft((d) => ({ ...d, timezone: d.timezone || browserTimezone() })); }}>
            <Plus className="size-3.5" /> New schedule
          </Btn>
        </>
      }
    >
      {error && <ErrorBox message={error} onRetry={load} />}
      {notice && <Notice message={notice} />}

      {showForm && (
        <div className="rounded-2xl border border-primary/30 bg-card p-4 space-y-3">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <Field label="Title" hint="Shown in the list, e.g. Morning briefing.">
              <input value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} placeholder="Morning briefing" className={inputCls} />
            </Field>
            <Field label="Who should do it" hint={`Leave as ${DEFAULT_AGENT_NAME} to auto-route.`}>
              <select value={draft.assistant_id} onChange={(e) => setDraft({ ...draft, assistant_id: e.target.value })} className={inputCls}>
                <option value="">{DEFAULT_AGENT_NAME} (auto-route)</option>
                {props.bots.map((b) => (
                  <option key={b.name} value={b.name}>{b.display_name}</option>
                ))}
              </select>
            </Field>
          </div>
          <Field label="What should the agent do?" hint="Write the instruction exactly as if you were asking in chat.">
            <textarea value={draft.prompt} onChange={(e) => setDraft({ ...draft, prompt: e.target.value })} rows={3} placeholder="Summarize yesterday's progress and list today's priorities…" className={inputCls} />
          </Field>
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            <Field label="Repeat">
              <select value={draft.schedule_type} onChange={(e) => setDraft({ ...draft, schedule_type: e.target.value as "cron" | "interval" })} className={inputCls}>
                <option value="cron">On a schedule (cron)</option>
                <option value="interval">Every X seconds</option>
              </select>
            </Field>
            {draft.schedule_type === "cron" ? (
              <Field label="Schedule" hint='Cron format. "0 9 * * *" = 9:00 daily.'>
                <input value={draft.cron} onChange={(e) => setDraft({ ...draft, cron: e.target.value })} placeholder="0 9 * * *" className={`${inputCls} font-mono`} />
              </Field>
            ) : (
              <Field label="Every (seconds)" hint="3600 = hourly.">
                <input type="number" min={60} value={draft.interval_seconds} onChange={(e) => setDraft({ ...draft, interval_seconds: Number(e.target.value) })} className={inputCls} />
              </Field>
            )}
            <Field label="Timezone">
              <input value={draft.timezone} onChange={(e) => setDraft({ ...draft, timezone: e.target.value })} className={`${inputCls} font-mono`} />
            </Field>
          </div>
          {draft.schedule_type === "cron" && (
            <div className="flex items-center gap-2 flex-wrap">
              <Btn variant="ghost" onClick={onPreview}>Preview next runs</Btn>
              {preview.length > 0 && <span className="text-xs text-muted-foreground">{preview.join("  •  ")}</span>}
            </div>
          )}
          <div className="flex gap-2">
            <Btn onClick={onCreate} disabled={saving}>{saving ? "Saving…" : "Save schedule"}</Btn>
            <Btn variant="ghost" onClick={() => setShowForm(false)} disabled={saving}>Cancel</Btn>
          </div>
        </div>
      )}

      {loading ? (
        <SkeletonList rows={4} />
      ) : tasks.length === 0 ? (
        <EmptyState title="Nothing scheduled" hint="Create your first schedule above — e.g. a daily 9:00 briefing." action={<Btn onClick={() => setShowForm(true)}><Plus className="size-3.5" /> New schedule</Btn>} />
      ) : (
        <div className="space-y-2">
          {tasks.map((t) => (
            <div key={t.id} className="rounded-xl border border-border/60 bg-card p-4">
              <div className="flex items-center gap-2 flex-wrap">
                <p className="text-sm font-semibold flex-1 min-w-40">{t.title}</p>
                <Badge tone={t.status === "active" || t.status === "running" ? "green" : t.status === "paused" ? "amber" : "gray"}>{t.status}</Badge>
              </div>
              <p className="text-xs text-muted-foreground mt-1 line-clamp-2">{t.prompt}</p>
              <p className="text-xs font-mono text-muted-foreground mt-1">
                {describeSchedule(t)}{t.timezone ? ` • ${t.timezone}` : ""}{t.next_run ? ` • next: ${new Date(t.next_run).toLocaleString()}` : ""}
              </p>
              {t.last_status && <p className="text-xs text-muted-foreground mt-1">Last run: <span className="font-medium text-foreground">{t.last_status}</span></p>}
              <div className="flex gap-2 mt-2.5 flex-wrap">
                <Btn
                  variant="ghost"
                  disabled={actingOn === t.id}
                  onClick={() => act(t.id, () => triggerTask(t.id), "Queued — the agent will run shortly.")}
                >
                  <Zap className="size-3.5" /> {actingOn === t.id ? "Working…" : "Run now"}
                </Btn>
                <Btn variant="ghost" onClick={() => toggleRuns(t.id)}>
                  <History className="size-3.5" /> {runsFor === t.id ? "Hide runs" : "Run history"}
                </Btn>
                {t.status === "paused" ? (
                  <Btn
                    variant="ghost"
                    disabled={actingOn === t.id}
                    onClick={() => act(t.id, () => resumeTask(t.id), "Resumed.")}
                  >
                    <Play className="size-3.5" /> Resume
                  </Btn>
                ) : (
                  <Btn
                    variant="ghost"
                    disabled={actingOn === t.id}
                    onClick={() => act(t.id, () => pauseTask(t.id), "Paused.")}
                  >
                    <Pause className="size-3.5" /> Pause
                  </Btn>
                )}
                <Btn
                  variant="danger"
                  disabled={actingOn === t.id}
                  onClick={() => setDeleteTarget(t)}
                >
                  <Trash2 className="size-3.5" /> Delete
                </Btn>
              </div>
              {runsFor === t.id && (
                <div className="mt-3 border-t border-border/60 pt-3 space-y-2" aria-label={`Run history for ${t.title}`}>
                  {loadingRunsFor === t.id ? <p className="text-xs text-muted-foreground">Loading run history…</p> :
                    (runsByTask[t.id] ?? []).length === 0 ? <p className="text-xs text-muted-foreground">No runs recorded yet.</p> :
                      (runsByTask[t.id] ?? []).map((run) => (
                        <div key={String(run.id)} className="rounded-lg bg-muted/40 p-3">
                          <div className="flex items-center justify-between gap-2 text-xs">
                            <span className="font-semibold">{String(run.status ?? "unknown")}</span>
                            <time className="text-muted-foreground">{typeof run.started_at === "string" ? new Date(run.started_at).toLocaleString() : ""}</time>
                          </div>
                          {typeof run.detail === "string" && <p className="mt-1 text-xs whitespace-pre-wrap break-words">{run.detail}</p>}
                          {typeof run.run_id === "string" && <p className="mt-1 text-xs font-mono text-muted-foreground">Agent run: {run.run_id}</p>}
                        </div>
                      ))}
                </div>
              )}
            </div>
          ))}
        </div>
      )}

      <ConfirmDialog
        open={deleteTarget !== null}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={async () => {
          const target = deleteTarget;
          if (!target) return;
          await act(target.id, () => deleteTask(target.id), "Deleted.");
          setDeleteTarget(null);
        }}
        title={deleteTarget ? `Delete "${deleteTarget.title}"?` : "Delete schedule?"}
        confirmLabel="Delete"
        destructive
      />
    </Section>
  );
}
