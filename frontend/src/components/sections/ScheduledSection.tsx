"use client";
import { History, Pause, Play, Plus, RefreshCw, Trash2, Zap } from "lucide-react";
import { useCallback, useId, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { useReadMutationFeedback } from "@/components/hooks/use-read-mutation-feedback";
import { PageHeader, SettingsCard, StateBoundary } from "@/components/patterns";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import {
  Badge,
  Btn,
  EmptyState,
  ErrorBox,
  Field,
  inputCls,
  Notice,
  SkeletonList,
} from "@/components/ui";
import { optStr } from "@/lib/api-envelope";
import { DEFAULT_AGENT_NAME } from "@/lib/default-agent";
import { errMsg } from "@/lib/http";
import {
  createScheduledTask,
  deleteTask,
  describeSchedule,
  listScheduledTasks,
  pauseTask,
  previewCron,
  resumeTask,
  type ScheduledTask,
  taskRuns,
  triggerTask,
} from "@/lib/scheduled";
import { browserTimezone } from "@/lib/time";
import { useNoticeTimer } from "@/lib/use-notice";
import { buildSectionTabItems, selectSectionTab } from "./section-helpers";
import { SectionPageTabs, SectionTabPanel } from "./section-tabs";

interface Draft {
  title: string;
  prompt: string;
  schedule_type: "cron" | "interval";
  cron: string;
  interval_seconds: number;
  timezone: string;
  assistant_id: string;
}

const EMPTY_DRAFT: Draft = {
  title: "",
  prompt: "",
  schedule_type: "cron",
  cron: "0 9 * * *",
  interval_seconds: 3600,
  timezone: "UTC",
  assistant_id: "",
};

/** The page's real domains: what is scheduled, making a new one, and what ran. */
type ScheduledTab = "schedules" | "new" | "history";

const SCHEDULED_TABS: ReadonlyArray<{ id: ScheduledTab; label: string }> = [
  { id: "schedules", label: "Schedules" },
  { id: "new", label: "New schedule" },
  { id: "history", label: "Run history" },
];

/**
 * The schedule line's next-run words.
 *
 * A stored `next_run_at` is not automatically a future run: a paused, completed
 * or failed job keeps the timestamp it had when it stopped, and a past
 * timestamp on a live job is overdue. Only a future timestamp on a live job is
 * "next" - the others are labelled for what they are.
 */
export function nextRunLabel(
  task: Pick<ScheduledTask, "status" | "next_run">,
  now: number = Date.now(),
): string {
  if (!task.next_run) return "";
  const at = new Date(task.next_run);
  if (Number.isNaN(at.getTime())) return ` • next run unreadable: ${task.next_run}`;
  const when = at.toLocaleString();
  if (task.status === "paused" || task.status === "completed" || task.status === "failed") {
    return ` • not scheduled (${task.status}); stored next run: ${when}`;
  }
  if (at.getTime() <= now) return ` • next run overdue since ${when}`;
  return ` • next: ${when}`;
}

export function ScheduledSection(props: { bots: Array<{ name: string; display_name: string }> }) {
  const [tasks, setTasks] = useState<ScheduledTask[]>([]);
  const [
    loading,
    setLoading,
    listError,
    setListError,
    actionError,
    setActionError,
    notice,
    setNotice,
  ] = useReadMutationFeedback(true);
  const [tab, setTab] = useState<ScheduledTab>("schedules");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();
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
  /** The run history read's own failure, shown beside that history. */
  const [runsError, setRunsError] = useState<string | null>(null);
  /** The schedule staged for deletion; the ConfirmDialog owns the decision. */
  const [deleteTarget, setDeleteTarget] = useState<ScheduledTask | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setListError(null);
    try {
      setTasks(await listScheduledTasks());
    } catch (e) {
      setListError(errMsg(e));
    } finally {
      setLoading(false);
    }
  }, [setListError, setLoading]);

  useInitialLoad(load);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const onPreview = async () => {
    setActionError(null);
    try {
      setPreview(await previewCron(draft.cron || "0 9 * * *", draft.timezone || browserTimezone()));
    } catch (e) {
      setActionError(errMsg(e));
    }
  };

  // A scheduled task is a durable record AND an autonomous future action: every
  // row also owns a recurring agent run. The lock is keyed by id so one row's
  // request never freezes the rest of the list.
  const onCreate = async () => {
    if (saving) return;
    if (!draft.title.trim() || !draft.prompt.trim()) {
      setActionError("Give the task a title and tell the agent what to do.");
      return;
    }
    setSaving(true);
    try {
      const created = await createScheduledTask({
        title: draft.title.trim(),
        prompt: draft.prompt.trim(),
        schedule_type: draft.schedule_type,
        cron: draft.cron,
        interval_seconds: draft.interval_seconds,
        timezone: draft.timezone || browserTimezone(),
        ...(draft.assistant_id ? { assistant_id: draft.assistant_id } : {}),
      });
      setDraft(EMPTY_DRAFT);
      setTab("schedules");
      // Name the schedule the server stored, so the notice can never claim a
      // cadence other than the one that was saved.
      flash(`Scheduled (${describeSchedule(created)}) — the agent will run this automatically.`);
      await load();
    } catch (e) {
      setActionError(errMsg(e));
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
      setActionError(errMsg(e));
    } finally {
      setActingOn(null);
    }
  };

  /** Read one schedule's runs; the history panel owns this read's states. */
  const loadRuns = async (id: string) => {
    setRunsError(null);
    setLoadingRunsFor(id);
    try {
      const runs = await taskRuns(id);
      setRunsByTask((current) => ({ ...current, [id]: runs }));
    } catch (e) {
      setRunsError(errMsg(e));
    } finally {
      setLoadingRunsFor(null);
    }
  };

  /** The row's Run history control toggles the history domain for that row. */
  const onRuns = (id: string) => {
    if (runsFor === id && tab === "history") {
      setTab("schedules");
      return;
    }
    setTab("history");
    setRunsFor(id);
    void loadRuns(id);
  };

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => selectSectionTab(SCHEDULED_TABS, id, setTab);

  const runs = runsFor === null ? null : (runsByTask[runsFor] ?? null);
  const selectedTask = runsFor === null ? null : (tasks.find((t) => t.id === runsFor) ?? null);
  /* A count appears only when its read actually answered: an absent list is not
     a count of zero, and a stale count beside a failed read is not one either. */
  const schedulesCount = !loading && listError === null ? tasks.length : null;
  const loadedRuns = runsFor === null ? undefined : runsByTask[runsFor];
  const runsCount =
    loadedRuns !== undefined && loadingRunsFor === null && runsError === null
      ? loadedRuns.length
      : null;
  const tabItems = buildSectionTabItems(SCHEDULED_TABS, {
    schedules: schedulesCount,
    new: null,
    history: runsCount,
  });

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Scheduled"
          description="Put the agent on autopilot: a morning briefing, a weekly report, a check every hour."
          actions={
            <>
              <Btn variant="ghost" onClick={() => void load()}>
                <RefreshCw className="size-3.5" /> Refresh
              </Btn>
              <Btn
                onClick={() => {
                  setTab("new");
                  setDraft((d) => ({ ...d, timezone: d.timezone || browserTimezone() }));
                }}
              >
                <Plus className="size-3.5" /> New schedule
              </Btn>
            </>
          }
          tabs={
            <SectionPageTabs
              baseId={tabsBaseId}
              ariaLabel="Scheduled domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
            />
          }
        />

        {actionError && <ErrorBox message={actionError} onRetry={() => void load()} />}
        {notice && <Notice message={notice} />}

        {/* ── Schedules ─────────────────────────────────────────────────── */}
        <SectionTabPanel id="schedules" active={tab === "schedules"} baseId={tabsBaseId}>
          <SettingsCard
            title="Schedules"
            description="Each run happens on its own — trigger one manually any time."
          >
            <div className="py-3">
              <StateBoundary
                loading={loading}
                error={listError}
                onRetry={() => void load()}
                empty={!loading && tasks.length === 0}
                emptyState={
                  <EmptyState
                    title="Nothing scheduled"
                    hint="Create your first schedule in the New schedule tab — e.g. a daily 9:00 briefing."
                    action={
                      <Btn onClick={() => setTab("new")}>
                        <Plus className="size-3.5" /> New schedule
                      </Btn>
                    }
                  />
                }
                skeleton={<SkeletonList rows={4} />}
              >
                <div className="space-y-3">
                  {tasks.map((t) => (
                    <section
                      key={t.id}
                      className="rounded-xl border border-agent-line-subtle bg-agent-surface-card p-4"
                    >
                      <div className="flex items-center gap-2 flex-wrap">
                        <h3 className="flex-1 min-w-40 text-sm font-semibold text-agent-ink-primary">
                          {t.title}
                        </h3>
                        <Badge
                          tone={
                            t.status === "active" || t.status === "running"
                              ? "green"
                              : t.status === "paused"
                                ? "amber"
                                : "gray"
                          }
                        >
                          {t.status}
                        </Badge>
                      </div>
                      <p className="mt-1 text-xs text-agent-ink-secondary line-clamp-2">
                        {t.prompt}
                      </p>
                      <p className="mt-1 text-xs font-mono text-agent-ink-tertiary">
                        {describeSchedule(t)}
                        {t.timezone ? ` • ${t.timezone}` : ""}
                        {nextRunLabel(t)}
                      </p>
                      {t.last_status && (
                        <p className="mt-1 text-xs text-agent-ink-tertiary">
                          Last run:{" "}
                          <span className="font-medium text-agent-ink-primary">
                            {t.last_status}
                          </span>
                        </p>
                      )}
                      <div className="mt-2.5 flex flex-wrap gap-2">
                        <Btn
                          variant="ghost"
                          disabled={actingOn === t.id}
                          onClick={() =>
                            void act(
                              t.id,
                              () => triggerTask(t.id),
                              "Queued — the agent will run shortly.",
                            )
                          }
                        >
                          <Zap className="size-3.5" /> {actingOn === t.id ? "Working…" : "Run now"}
                        </Btn>
                        <Btn variant="ghost" onClick={() => onRuns(t.id)}>
                          <History className="size-3.5" />{" "}
                          {runsFor === t.id && tab === "history" ? "Hide runs" : "Run history"}
                        </Btn>
                        {(() => {
                          const paused = t.status === "paused";
                          const label = paused ? "Resume" : "Pause";
                          const Icon = paused ? Play : Pause;
                          return (
                            <Btn
                              variant="ghost"
                              disabled={actingOn === t.id}
                              onClick={() =>
                                void act(
                                  t.id,
                                  () => (paused ? resumeTask(t.id) : pauseTask(t.id)),
                                  paused ? "Resumed." : "Paused.",
                                )
                              }
                            >
                              <Icon className="size-3.5" /> {label}
                            </Btn>
                          );
                        })()}
                        <Btn
                          variant="danger"
                          disabled={actingOn === t.id}
                          onClick={() => setDeleteTarget(t)}
                        >
                          <Trash2 className="size-3.5" /> Delete
                        </Btn>
                      </div>
                    </section>
                  ))}
                </div>
              </StateBoundary>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── New schedule ──────────────────────────────────────────────── */}
        <SectionTabPanel id="new" active={tab === "new"} baseId={tabsBaseId}>
          <SettingsCard
            title="New schedule"
            description="Title it, say who should do it and what to do, then choose when it repeats."
          >
            <div className="space-y-3 py-3">
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <Field label="Title" hint="Shown in the list, e.g. Morning briefing.">
                  <input
                    value={draft.title}
                    onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                    placeholder="Morning briefing"
                    className={inputCls}
                  />
                </Field>
                <Field
                  label="Who should do it"
                  hint={`Leave as ${DEFAULT_AGENT_NAME} to auto-route.`}
                >
                  <select
                    value={draft.assistant_id}
                    onChange={(e) => setDraft({ ...draft, assistant_id: e.target.value })}
                    className={inputCls}
                  >
                    <option value="">{DEFAULT_AGENT_NAME} (auto-route)</option>
                    {props.bots.map((b) => (
                      <option key={b.name} value={b.name}>
                        {b.display_name}
                      </option>
                    ))}
                  </select>
                </Field>
              </div>
              <Field
                label="What should the agent do?"
                hint="Write the instruction exactly as if you were asking in chat."
              >
                <textarea
                  value={draft.prompt}
                  onChange={(e) => setDraft({ ...draft, prompt: e.target.value })}
                  rows={3}
                  placeholder="Summarize yesterday's progress and list today's priorities…"
                  className={inputCls}
                />
              </Field>
              <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                <Field label="Repeat">
                  <select
                    value={draft.schedule_type}
                    onChange={(e) =>
                      setDraft({ ...draft, schedule_type: e.target.value as "cron" | "interval" })
                    }
                    className={inputCls}
                  >
                    <option value="cron">On a schedule (cron)</option>
                    <option value="interval">Every X seconds</option>
                  </select>
                </Field>
                {draft.schedule_type === "cron" ? (
                  <Field label="Schedule" hint='Cron format. "0 9 * * *" = 9:00 daily.'>
                    <input
                      value={draft.cron}
                      onChange={(e) => {
                        setDraft({ ...draft, cron: e.target.value });
                        setPreview([]);
                      }}
                      placeholder="0 9 * * *"
                      className={`${inputCls} font-mono`}
                    />
                  </Field>
                ) : (
                  <Field label="Every (seconds)" hint="3600 = hourly.">
                    <input
                      type="number"
                      min={60}
                      value={draft.interval_seconds}
                      onChange={(e) =>
                        setDraft({ ...draft, interval_seconds: Number(e.target.value) })
                      }
                      className={inputCls}
                    />
                  </Field>
                )}
                <Field label="Timezone">
                  <input
                    value={draft.timezone}
                    onChange={(e) => {
                      setDraft({ ...draft, timezone: e.target.value });
                      setPreview([]);
                    }}
                    className={`${inputCls} font-mono`}
                  />
                </Field>
              </div>
              {draft.schedule_type === "cron" && (
                <div className="flex items-center gap-2 flex-wrap">
                  <Btn variant="ghost" onClick={() => void onPreview()}>
                    Preview next runs
                  </Btn>
                  {preview.length > 0 && (
                    <span className="text-xs text-agent-ink-tertiary">{preview.join("  •  ")}</span>
                  )}
                </div>
              )}
              <div className="flex gap-2">
                <Btn onClick={() => void onCreate()} disabled={saving}>
                  {saving ? "Saving…" : "Save schedule"}
                </Btn>
                <Btn variant="ghost" onClick={() => setTab("schedules")} disabled={saving}>
                  Cancel
                </Btn>
              </div>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/* ── Run history ───────────────────────────────────────────────── */}
        <SectionTabPanel id="history" active={tab === "history"} baseId={tabsBaseId}>
          <SettingsCard
            title="Run history"
            description="Every recorded run for the selected schedule, exactly as the Gateway returned it."
          >
            <div className="space-y-3 py-3">
              {runsFor === null ? (
                <EmptyState
                  title="No schedule selected"
                  hint="Open Run history from a schedule's row to read its runs here."
                />
              ) : (
                <>
                  <div className="flex items-center justify-between gap-2 flex-wrap">
                    <p className="text-sm font-semibold text-agent-ink-primary">
                      {selectedTask?.title ?? runsFor}
                    </p>
                    <Btn variant="ghost" onClick={() => setTab("schedules")}>
                      Back to schedules
                    </Btn>
                  </div>
                  <div className="space-y-2">
                    <StateBoundary
                      loading={loadingRunsFor === runsFor}
                      error={runsError}
                      onRetry={() => {
                        if (runsFor !== null) void loadRuns(runsFor);
                      }}
                      empty={loadingRunsFor !== runsFor && runs !== null && runs.length === 0}
                      emptyState={
                        <p className="text-xs text-agent-ink-tertiary">No runs recorded yet.</p>
                      }
                      skeleton={
                        <div className="space-y-2">
                          <p className="text-xs text-agent-ink-tertiary">Loading run history…</p>
                          <SkeletonList rows={2} />
                        </div>
                      }
                    >
                      {runs !== null && runs.length > 0 && (
                        <div className="space-y-2">
                          {runs.map((run) => (
                            <div
                              key={String(run["id"])}
                              className="rounded-lg bg-agent-surface-raised p-3"
                            >
                              <div className="flex items-center justify-between gap-2 text-xs">
                                <span className="font-semibold">
                                  {optStr(run["status"]) ?? "unknown"}
                                </span>
                                <time className="text-agent-ink-tertiary">
                                  {typeof run["started_at"] === "string"
                                    ? new Date(run["started_at"]).toLocaleString()
                                    : ""}
                                </time>
                              </div>
                              {typeof run["detail"] === "string" && (
                                <p className="mt-1 text-xs whitespace-pre-wrap break-words">
                                  {run["detail"]}
                                </p>
                              )}
                              {typeof run["run_id"] === "string" && (
                                <p className="mt-1 text-xs font-mono text-agent-ink-tertiary">
                                  Agent run: {run["run_id"]}
                                </p>
                              )}
                            </div>
                          ))}
                        </div>
                      )}
                    </StateBoundary>
                  </div>
                </>
              )}
            </div>
          </SettingsCard>
        </SectionTabPanel>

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
      </div>
    </div>
  );
}
