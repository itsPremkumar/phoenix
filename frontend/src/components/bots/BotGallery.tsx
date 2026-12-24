"use client";

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { type BotProfile, collidingBotLabels, botRosterLabel } from "@/types/bots";
import {
  uniqueDepartments,
  computeFleetHealth,
  summarizeUnread,
  unreadSummaryLine,
} from "@/lib/bots";
import { isRecent, PRESENCE_WINDOW_SECONDS } from "@/lib/time";
import {
  fetchBotHealthOverview,
  fetchBotWork,
  fetchPauseState,
  healthRowFor,
  healthRowIndex,
  needsAttention,
  WORKING_FACETS,
  workRunsFor,
  workingStatusFor,
  type BotWorkReport,
  type FleetHealthOverview,
  type PauseState,
  type WorkingStatus,
} from "@/lib/bot-working-status";
import { fetchBotRoster, type BotRosterRow } from "@/lib/bots";
import { errMsg } from "@/lib/http";
import { readServerPreference, writeServerPreference } from "@/lib/preferences";
import {
  activeFilterCount,
  activeFilterLabels,
  DEFAULT_BOT_FILTERS,
  filterBots,
  hasUnreportedModel,
  hasUnreportedStatus,
  isDefaultFilters,
  MODEL_NOT_REPORTED,
  sortBots,
  STATUS_NOT_REPORTED,
  uniqueModels,
  uniqueStatuses,
  type ActivityFacet,
  type BotFilterCriteria,
  type RunsFacet,
  type SortKey,
  type WorkingFacet,
} from "@/lib/bot-roster-filters";
import { BotProfileCard } from "./BotProfileCard";
import { BotCreateDialog } from "./BotCreateDialog";
import { FleetHealthBar } from "./FleetHealthBar";
import { BotLivenessStrip } from "./BotLivenessStrip";
import { Notice } from "@/components/ui";
import { Search, RotateCcw, UserPlus, X, Eye } from "lucide-react";
import { hiddenOnlyMessage } from "./gallery-hidden";
import { filedSections, namedSection, NEW_SECTION_OPTION } from "./gallery-sections";

interface BotGalleryProps {
  bots: BotProfile[];
  activeBotName: string | null;
  isLoading: boolean;
  /**
   * The server's own reason the roster read failed, or null when it succeeded.
   *
   * Optional so the gallery keeps its old behaviour for callers that do not
   * track it, and load-bearing for the ones that do: `bots: []` after a failed
   * read would otherwise render as "The Gateway reported no bots", which is the
   * opposite claim. Only the parent knows which of the two happened.
   */
  loadError?: string | null;
  onSelect: (bot: BotProfile) => void;
  onChat: (bot: BotProfile) => void;
  onRefresh: () => void;
}

/** One server read, kept apart from "the answer is empty" and "the answer is old". */
type Read<T> =
  | { state: "loading" }
  | { state: "ok"; value: T }
  | { state: "error"; reason: string };

/** The `ReadResult` the status client returns, so `settle` stays generic. */
type ReadResult<T> = { ok: true; value: T } | { ok: false; error: string };

/** Names to name, not to dump: a fleet of 57 with 30 in a state is a sentence, not a wall of text. */
const NAMED_ATTENTION_BOTS = 5;

const ACTIVITY_FACETS: Array<{ value: ActivityFacet; label: string }> = [
  { value: "all", label: "Any inbox state" },
  { value: "unread", label: "Unread messages" },
  { value: "read", label: "No unread messages" },
  { value: "not-reported", label: "Inbox not reported" },
];

const RUNS_FACETS: Array<{ value: RunsFacet; label: string }> = [
  { value: "all", label: "Any run history" },
  { value: "measured", label: "Runs measured" },
  { value: "unmeasured", label: "No run count reported" },
  { value: "failures", label: "Has failed runs" },
];

const SORT_KEYS: Array<{ value: SortKey; label: string }> = [
  { value: "server", label: "Server order" },
  { value: "name", label: "Name" },
  { value: "department", label: "Department" },
  { value: "recent", label: "Most recent activity" },
  { value: "reputation", label: "Highest reputation" },
  { value: "tasks", label: "Most tasks done" },
];

export function BotGallery({
  bots,
  activeBotName,
  isLoading,
  loadError,
  onSelect,
  onChat,
  onRefresh,
}: BotGalleryProps) {
  const [filters, setFilters] =
    useState<BotFilterCriteria>(DEFAULT_BOT_FILTERS);
  const patch = useCallback(
    (p: Partial<BotFilterCriteria>) => setFilters((f) => ({ ...f, ...p })),
    [],
  );
  // The create dialog is the roster's only write path on this surface, and it
  // writes through the transactional forge (`POST /api/bots`) rather than an
  // optimistic local add: the list afterwards is the server's roster, re-read.
  const [createOpen, setCreateOpen] = useState(false);
  /* ── Roster 2.0: filing, hiding, and live previews ── */
  /** Latest inbox message per bot, from the fleet roster read. */
  const [previews, setPreviews] = useState<
    Record<string, { from: string; snippet: string; at: string } | undefined>
  >({});
  // The roster-preview read's failure, kept and shown: a card without a
  // preview because the read failed is not a card with no messages.
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [hiddenBots, setHiddenBots] = useState<string[]>([]);
  const [sections, setSections] = useState<Record<string, string>>({});
  const [galleryPrefsLoaded, setGalleryPrefsLoaded] = useState(false);
  const [prefsError, setPrefsError] = useState<string | null>(null);
  const [sectionFilter, setSectionFilter] = useState<string>("all");
  const [showHidden, setShowHidden] = useState(false);
  // The bot whose "+ New section…" naming input is open, and the draft name.
  const [newSectionFor, setNewSectionFor] = useState<string | null>(null);
  const [newSectionName, setNewSectionName] = useState("");

  /* ---------------------------------------------------------------- health */

  /**
   * The three reads that answer "is this bot working".
   *
   * They are settled independently on purpose: the liveness report coming back
   * while the kill-switch read fails must not blank a working status view, and
   * vice versa — "nobody is paused" and "we could not check" lead to opposite
   * actions, exactly as `lib/network.ts` documents for connectivity.
   *
   * The run-store read is the one that can name the work. It is a third read
   * rather than a field on the health payload because it needs a SQL backend:
   * the Gateway answers 503 on `database.backend: memory`, and folding that
   * into `/health/overview` would cost a memory deployment its liveness strip.
   */
  const [liveness, setLiveness] = useState<Read<FleetHealthOverview>>({
    state: "loading",
  });
  const [pauses, setPauses] = useState<Read<PauseState>>({ state: "loading" });
  const [work, setWork] = useState<Read<BotWorkReport>>({ state: "loading" });
  /** Guards against a slow first read landing after a refresh has started. */
  const readGeneration = useRef(0);

  const readWorkingSources = useCallback(() => {
    const generation = readGeneration.current + 1;
    readGeneration.current = generation;
    const settle = <T,>(
      result: ReadResult<T>,
      apply: (value: Read<T>) => void,
    ) => {
      if (readGeneration.current !== generation) return;
      apply(
        result.ok
          ? { state: "ok", value: result.value }
          : { state: "error", reason: result.error },
      );
    };
    void fetchBotHealthOverview().then((r) => settle(r, setLiveness));
    void fetchPauseState().then((r) => settle(r, setPauses));
    void fetchBotWork().then((r) => settle(r, setWork));
  }, []);

  // Event-driven re-read: the loading resets belong to the control that asks
  // for them, not to the mount effect (whose initial state is already loading).
  const reloadWorkingSources = useCallback(() => {
    setLiveness({ state: "loading" });
    setPauses({ state: "loading" });
    setWork({ state: "loading" });
    readWorkingSources();
  }, [readWorkingSources]);

  // A roster refresh carries new `last_active` values, so the liveness read
  // rides with it instead of going stale over the same cards.
  useEffect(() => {
    readWorkingSources();
  }, [readWorkingSources]);

  /**
   * One working status per bot, derived once and shared by the cards, the
   * filter and the summary. The card never derives it again, so a filter and a
   * badge cannot answer the same question differently.
   */
  const workingByBot = useMemo(() => {
    const index =
      liveness.state === "ok" ? healthRowIndex(liveness.value.bots) : null;
    const paused = pauses.state === "ok" ? pauses.value.paused : null;
    const workReport = work.state === "ok" ? work.value : null;
    // An engaged switch with no reported reason still stops every bot: the
    // absence of a sentence is a fact about the payload, not about the fleet.
    const killSwitchReason =
      pauses.state === "ok" && pauses.value.active === true
        ? (pauses.value.reason ?? "engaged, no reason reported")
        : null;
    const statuses = new Map<string, WorkingStatus>();
    for (const bot of bots) {
      const key = bot.name.trim().toLowerCase();
      const pausedReason = killSwitchReason
        ? `Global kill switch: ${killSwitchReason}`
        : paused
          ? (paused[key] ?? null)
          : null;
      const row = index ? healthRowFor(index, bot.name) : null;
      const liveRuns = workRunsFor(workReport, bot.name);
      statuses.set(bot.name, workingStatusFor(bot, row, { pausedReason, work: liveRuns }));
    }
    return statuses;
  }, [bots, liveness, pauses, work]);

  const statusOf = useCallback(
    (bot: BotProfile): WorkingStatus | undefined => workingByBot.get(bot.name),
    [workingByBot],
  );

  /* -------------------------------------------------------------- derived  */

  const departments = useMemo(() => uniqueDepartments(bots), [bots]);
  const health = useMemo(() => computeFleetHealth(bots), [bots]);
  const statuses = useMemo(() => uniqueStatuses(bots), [bots]);
  const models = useMemo(() => uniqueModels(bots), [bots]);
  const filterSummary = useMemo(
    () => activeFilterLabels(filters).join(" · "),
    [filters],
  );

  /**
   * "Working right now" is a display reading off `last_active`, not a liveness
   * verdict — `alpha.bots.health` owns healthy/stale/stalled/dead. The strip is
   * hidden when the window is empty so an idle fleet is not given a header that
   * says nothing.
   */
  const activeNow = useMemo(
    () => bots.filter((b) => isRecent(b.last_active, PRESENCE_WINDOW_SECONDS)),
    [bots],
  );
  // Unread is a requested projection: bots that did not report a count are
  // disclosed rather than silently summed as zero.
  const unreadLine = useMemo(() => unreadSummaryLine(summarizeUnread(bots)), [bots]);

  /** Bots a human has to act on: stalled on a task, or stopped by an operator. */
  const attentionBots = useMemo(
    () =>
      bots
        .filter((b) => {
          const status = workingByBot.get(b.name);
          return status ? needsAttention(status) : false;
        })
        .map((b) => b.display_name || b.name),
    [bots, workingByBot],
  );

  const filtered = useMemo(
    () => sortBots(filterBots(bots, filters, statusOf), filters.sort),
    [bots, filters, statusOf],
  );
  /**
   * The section filter is part of the same pipeline as every other facet.
   *
   * It used to be applied only while grouping the cards, so the "Showing N of
   * M" line, the empty state and the hidden-only message all still described
   * the unfiltered view - and a section with no matching bots rendered an
   * empty page under a line that claimed N shown.
   */
  const sectionScoped = useMemo(
    () =>
      sectionFilter === "all"
        ? filtered
        : filtered.filter((bot) => sections[bot.name] === sectionFilter),
    [filtered, sections, sectionFilter],
  );

  // Roster previews ride their own cheap fleet read; a failed read is reported
  // beside the cards instead of leaving them preview-less with no explanation.
  useEffect(() => {
    void fetchBotRoster()
      .then((rows: BotRosterRow[]) => {
        const next: Record<string, { from: string; snippet: string; at: string } | undefined> = {};
        for (const row of rows) next[row.name] = row.last_message ?? undefined;
        setPreviews(next);
        setPreviewError(null);
      })
      .catch((err: unknown) => {
        setPreviewError(errMsg(err));
      });
  }, []);

  useEffect(() => {
    void readServerPreference<{ hidden?: string[]; sections?: Record<string, string> }>("bots.gallery").then((result) => {
      if (!result.ok) {
        // Keep the current view; a failed read is not an empty preference.
        setPrefsError(`Gallery preferences could not be read: ${result.reason}`);
        return;
      }
      if (Array.isArray(result.value?.hidden)) setHiddenBots(result.value.hidden);
      if (result.value?.sections && typeof result.value.sections === "object") setSections(result.value.sections);
      setPrefsError(null);
      setGalleryPrefsLoaded(true);
    });
  }, []);

  useEffect(() => {
    // Do not persist over a preference we failed to read: the current state is
    // a guess, not an authoritative replacement.
    if (!galleryPrefsLoaded) return;
    const payload = { hidden: hiddenBots, sections };
    void writeServerPreference("bots.gallery", payload).catch((error) => {
      setPrefsError(`Gallery preferences could not be saved: ${error instanceof Error ? error.message : String(error)}`);
    });
  }, [galleryPrefsLoaded, hiddenBots, sections]);

  const sectionNames = useMemo(
    () => [...new Set(Object.values(sections))].sort((a, b) => a.localeCompare(b)),
    [sections],
  );

  /** The roster the operator sees: hidden bots stay hidden until shown. */
  const visible = useMemo(() => {
    const hidden = new Set(showHidden ? [] : hiddenBots);
    return sectionScoped.filter((bot) => !hidden.has(bot.name));
  }, [sectionScoped, hiddenBots, showHidden]);
  /** Matching bots the hidden toggle is holding back from this view. */
  const hiddenInView = sectionScoped.length - visible.length;
  /** Everything narrowing the view, for the lines that must explain it. */
  const viewSummary = useMemo(
    () =>
      [
        filterSummary,
        sectionFilter !== "all" ? `section: ${sectionFilter}` : "",
      ]
        .filter(Boolean)
        .join(" · "),
    [filterSummary, sectionFilter],
  );

  /** Grouped filing: cards render under their section header when filed. */
  const visibleSections = useMemo(() => {
    const unfiled = visible.filter((bot) => !sections[bot.name]);
    const filed = new Map<string, typeof visible>();
    for (const bot of visible) {
      const section = sections[bot.name];
      if (!section) continue;
      const bucket = filed.get(section) ?? [];
      bucket.push(bot);
      filed.set(section, bucket);
    }
    return { unfiled, filed };
  }, [visible, sections]);

  /**
   * Which display labels collide in the FULL roster, not the filtered one.
   *
   * Deliberately `bots` and not `filtered`: a filter that hides five of the
   * eight "Data Engineer" cards would otherwise make the remaining three look
   * unique, and the qualifier would disappear as the user typed. The collision
   * is a property of the fleet, not of the current view.
   */
  const collidingLabels = useMemo(() => collidingBotLabels(bots), [bots]);

  const reload = useCallback(() => {
    onRefresh();
    reloadWorkingSources();
  }, [onRefresh, reloadWorkingSources]);

  const anyFilter = !isDefaultFilters(filters) || sectionFilter !== "all";
  /** Facets narrowing the view, including the section picker. */
  const filterCount = activeFilterCount(filters) + (sectionFilter !== "all" ? 1 : 0);
  const clearView = useCallback(() => {
    setFilters(DEFAULT_BOT_FILTERS);
    setSectionFilter("all");
  }, []);

  return (
    <div className="flex-1 overflow-y-auto px-4 sm:px-6 py-5 space-y-4 max-w-6xl w-full mx-auto">
      {prefsError && (
        <p role="alert" className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
          {prefsError} — showing the current local view.
        </p>
      )}
      {previewError && (
        <p role="alert" className="rounded-lg border border-agent-status-attention/40 bg-agent-status-attention/10 px-3 py-2 text-xs text-agent-status-attention">
          Roster previews could not be read: {previewError}. Cards show no message preview rather than an empty one.
        </p>
      )}
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h2 className="text-base font-semibold tracking-tight">Bot Team</h2>
          <p className="text-xs text-muted-foreground mt-0.5">
            Browse every specialist profile, compare capabilities, and pick who
            answers in chat.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setCreateOpen(true)}
            className="inline-flex items-center gap-1.5 text-xs font-medium px-2.5 py-1.5 rounded-lg border border-primary/40 bg-primary/10 text-primary hover:bg-primary/20"
          >
            <UserPlus className="size-3.5" /> New bot
          </button>
          <button
            type="button"
            onClick={reload}
            className="inline-flex items-center gap-1.5 text-xs font-medium px-2.5 py-1.5 rounded-lg border border-border hover:bg-muted"
          >
            <RotateCcw className="size-3.5" /> Refresh
          </button>
          {hiddenBots.length > 0 && (
            <button
              type="button"
              onClick={() => setShowHidden((prev) => !prev)}
              aria-pressed={showHidden}
              className="inline-flex items-center gap-1.5 text-xs font-medium px-2.5 py-1.5 rounded-lg border border-border/60 text-muted-foreground hover:bg-muted"
              title={showHidden ? "Hide the hidden bots again" : "Show bots you have hidden"}
            >
              <Eye className="size-3.5" aria-hidden="true" />
              {showHidden ? `Showing hidden (${hiddenBots.length})` : `Show hidden (${hiddenBots.length})`}
            </button>
          )}
        </div>
      </div>
      {sectionNames.length > 0 && (
        <div className="flex items-center gap-1.5 flex-wrap text-xs">
          <span className="text-muted-foreground">Sections:</span>
          <button
            type="button"
            onClick={() => setSectionFilter("all")}
            className={`rounded-full px-2 py-0.5 border cursor-pointer ${sectionFilter === "all" ? "border-primary/60 text-primary" : "border-border/60 text-muted-foreground hover:text-foreground"}`}
          >
            All
          </button>
          {sectionNames.map((section) => (
            <button
              key={section}
              type="button"
              onClick={() => setSectionFilter(section)}
              className={`rounded-full px-2 py-0.5 border cursor-pointer ${sectionFilter === section ? "border-primary/60 text-primary" : "border-border/60 text-muted-foreground hover:text-foreground"}`}
            >
              {section}
            </button>
          ))}
        </div>
      )}

      {/* The fleet strip must not render while the roster is still in flight.
          `computeFleetHealth([])` returns total/active/paused of 0, so gating
          only the card grid below left this strip asserting a *measured empty
          fleet* for the whole load. Measured here: the roster takes ~20s to
          arrive (it is fetched with `activity=true`, which costs a per-bot
          inbox read plus a secret scan), and for those 20s the header read
          "0 Total bots / 0 Active / 0 Paused" against a server that reports 57.

          That is the specific thing the client honesty rules forbid — a count
          the server did not report is `null`, never `0`. The grid below
          already had a skeleton for exactly the reason; this strip did not,
          because it sat outside that branch. */}
      {isLoading ? (
        // The loaded bar's breakpoints, so the strip does not reflow on arrival.
        <div className="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-5 gap-2" aria-busy="true">
          {Array.from({ length: 5 }, (_, slot) => slot).map((slot) => (
            <div
              key={slot}
              className="rounded-xl border border-border/60 bg-card px-3 py-2.5 animate-pulse"
            >
              <div className="h-4 rounded bg-muted w-10" />
              <div className="h-2.5 rounded bg-muted w-16 mt-2" />
            </div>
          ))}
        </div>
      ) : (
        <FleetHealthBar health={health} />
      )}

      {/* A roster read that failed is disclosed, not absorbed: an empty grid
          otherwise reads as "the Gateway reported no bots", which is the
          opposite claim and the one nobody can recover from on screen. */}
      {loadError && (
        <Notice
          tone="warn"
          message={`The bot roster could not be read — ${loadError}. The list below may be stale or incomplete.`}
        />
      )}

      {/* The operator stop is a fact about the fleet, not a setting: a bot the
          kill switch holds must never read as working. Engaged but with no
          reason is still named rather than shown as a generic stop. */}
      {pauses.state === "ok" && pauses.value.active === true && (
        <Notice
          tone="warn"
          message={`Global kill switch engaged${pauses.value.reason ? ` — ${pauses.value.reason}` : " — the Gateway reported no reason"}. No bot is taking work until it is released.`}
        />
      )}

      {/* An actionable set, not every non-working bot: a resting fleet reads
          `dead` on the monitor, so escalating that here would raise this
          notice permanently and train operators to ignore it. Stalled work and
          an operator's stop are the two that need a decision now. */}
      {attentionBots.length > 0 && (
        <Notice
          tone="warn"
          message={`${attentionBots.length} bot${attentionBots.length === 1 ? "" : "s"} need attention: stalled on a task, or stopped by an operator. ${attentionBots
            .slice(0, NAMED_ATTENTION_BOTS)
            .join(
              ", ",
            )}${attentionBots.length > NAMED_ATTENTION_BOTS ? ` and ${attentionBots.length - NAMED_ATTENTION_BOTS} more` : ""}`}
        />
      )}

      <BotLivenessStrip
        state={liveness.state}
        overview={liveness.state === "ok" ? liveness.value : null}
        reason={liveness.state === "error" ? liveness.reason : undefined}
        onRetry={reloadWorkingSources}
        workingCount={
          work.state === "loading"
            ? "loading"
            : work.state === "error"
              ? "unavailable"
              : work.value.reported
                ? work.value.counts.bots_working
                : "unavailable"
        }
        workingReason={
          work.state === "error"
            ? work.reason
            : work.state === "ok" && !work.value.reported
              ? (work.value.reason ?? "the Gateway reported no run-store reading")
              : null
        }
      />

      {/* The run-store read is the one that names the work, so its failure is
          stated rather than absorbed: without it every card falls back to a
          reading that cannot see a run at all. */}
      {work.state === "error" && (
        <Notice
          tone="neutral"
          message={`Live run state unavailable — ${work.reason}. Cards fall back to the health report and the presence reading.`}
        />
      )}
      {work.state === "ok" && !work.value.reported && (
        <Notice
          tone="neutral"
          message={`Live run state unavailable — ${work.value.reason ?? "the Gateway reported no run-store reading"}. Cards fall back to the health report and the presence reading.`}
        />
      )}

      {/* The pause read failing is disclosed rather than absorbed: an operator
          who has stopped a bot cannot be told apart from one that is running,
          and the difference decides whether they intervene. */}
      {pauses.state === "error" && (
        <Notice
          tone="neutral"
          message={`Operator pause state unavailable — ${pauses.reason}. A stopped bot would otherwise read as working.`}
        />
      )}

      {activeNow.length > 0 && (
        <div className="flex items-center gap-2 flex-wrap rounded-xl border border-border/60 bg-card px-3 py-2">
          <span className="text-xs font-medium text-muted-foreground inline-flex items-center gap-1.5">
            <span className="size-1.5 rounded-full bg-agent-status-online" />
            Working now
          </span>
          {activeNow.map((b) => (
            <button
              key={b.name}
              type="button"
              onClick={() => onSelect(b)}
              title={`Open ${b.display_name || b.name}`}
              className="text-xs px-2 py-0.5 rounded-full border border-border/60 hover:border-primary/50 hover:bg-muted"
            >
              {b.display_name || b.name}
            </button>
          ))}
          {unreadLine !== null && (
            <span className="ml-auto text-xs text-muted-foreground">{unreadLine}</span>
          )}
        </div>
      )}

      <div className="flex flex-col gap-2">
        <div className="relative">
          <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
          <input
            value={filters.search}
            onChange={(e) => patch({ search: e.target.value })}
            /* A placeholder is not a label: it vanishes as soon as the field has
               content, and a screen reader may not announce it at all. Measured
               as `unlabelled_inputs: INPUT[text]` on this view. */
            aria-label="Search bots"
            placeholder="Search bots by name, role, skill, capability, model..."
            className="w-full bg-card border border-border/70 rounded-xl pl-8 pr-3 py-2 text-xs focus:outline-none focus:ring-1 focus:ring-primary/40"
          />
        </div>
        <div className="flex flex-wrap gap-2 items-center">
          <select
            value={filters.department}
            onChange={(e) => patch({ department: e.target.value })}
            aria-label="Filter by department"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            <option value="all">All departments</option>
            {departments.map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </select>
          <select
            value={filters.status}
            onChange={(e) => patch({ status: e.target.value })}
            aria-label="Filter by status"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            <option value="all">Any status</option>
            {statuses.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
            {/* The Gateway validates `status` against its own list, and a bot
                with none is a real population: offered, not dropped. */}
            {hasUnreportedStatus(bots) && (
              <option value={STATUS_NOT_REPORTED}>status not reported</option>
            )}
          </select>
          <select
            value={filters.working}
            onChange={(e) => patch({ working: e.target.value as WorkingFacet })}
            aria-label="Filter by working state"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            {WORKING_FACETS.map((f) => (
              <option key={f.value} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>
          <select
            value={filters.model}
            onChange={(e) => patch({ model: e.target.value })}
            aria-label="Filter by model"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            <option value="all">Any model</option>
            {models.map((m) => (
              <option key={m} value={m}>
                {m}
              </option>
            ))}
            {hasUnreportedModel(bots) && (
              <option value={MODEL_NOT_REPORTED}>model not reported</option>
            )}
          </select>
          <select
            value={filters.activity}
            onChange={(e) =>
              patch({ activity: e.target.value as ActivityFacet })
            }
            aria-label="Filter by inbox activity"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            {ACTIVITY_FACETS.map((f) => (
              <option key={f.value} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>
          <select
            value={filters.runs}
            onChange={(e) => patch({ runs: e.target.value as RunsFacet })}
            aria-label="Filter by run history"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            {RUNS_FACETS.map((f) => (
              <option key={f.value} value={f.value}>
                {f.label}
              </option>
            ))}
          </select>
          <select
            value={filters.sort}
            onChange={(e) => patch({ sort: e.target.value as SortKey })}
            aria-label="Sort bots"
            className="text-xs bg-card border border-border/70 rounded-xl px-2.5 py-2 font-medium cursor-pointer focus:outline-none focus:ring-1 focus:ring-primary/40"
          >
            {SORT_KEYS.map((s) => (
              <option key={s.value} value={s.value}>
                {s.label}
              </option>
            ))}
          </select>
          {anyFilter && (
            <button
              type="button"
              onClick={clearView}
              className="inline-flex items-center gap-1 text-xs font-medium px-2.5 py-2 rounded-xl border border-border hover:bg-muted"
            >
              <X className="size-3.5" /> Clear {filterCount}{" "}
              filter{filterCount === 1 ? "" : "s"}
            </button>
          )}
        </div>
      </div>

      {isLoading ? (
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
          {Array.from({ length: 6 }, (_, slot) => slot).map((slot) => (
            <div
              key={slot}
              className="rounded-2xl border border-border/60 bg-card p-4 space-y-3 animate-pulse"
            >
              <div className="flex gap-3">
                <div className="size-11 rounded-xl bg-muted" />
                <div className="flex-1 space-y-2">
                  <div className="h-3 rounded bg-muted w-2/3" />
                  <div className="h-2.5 rounded bg-muted w-1/2" />
                </div>
              </div>
              <div className="h-2.5 rounded bg-muted w-full" />
              <div className="h-2.5 rounded bg-muted w-3/4" />
            </div>
          ))}
        </div>
      ) : sectionScoped.length === 0 ? (
        <div className="text-center py-14 text-xs text-muted-foreground space-y-2">
          <p>
            {loadError
              ? `No bots can be shown — the roster read failed: ${loadError}`
              : bots.length === 0
                ? "The Gateway reported no bots."
                : anyFilter
                  ? `No bots match these filters: ${viewSummary}.`
                  : "No bots match these filters."}
          </p>
          {anyFilter && (
            <button
              type="button"
              onClick={clearView}
              className="inline-flex items-center gap-1 text-xs font-medium px-2.5 py-1.5 rounded-xl border border-border hover:bg-muted"
            >
              <X className="size-3.5" /> Clear the filters
            </button>
          )}
        </div>
      ) : visible.length === 0 ? (
        /* Hiding is a view preference, not an empty roster: say what is
           hidden and offer the one click that brings it back, instead of a
           bare "Showing 0 of N bots" over nothing. */
        <div className="text-center py-14 text-xs text-muted-foreground space-y-2">
          <p>{hiddenOnlyMessage(sectionScoped.length, viewSummary)}</p>
          <button
            type="button"
            onClick={() => setShowHidden(true)}
            className="inline-flex items-center gap-1 text-xs font-medium px-2.5 py-1.5 rounded-xl border border-border hover:bg-muted"
          >
            <Eye className="size-3.5" aria-hidden="true" /> Show hidden bots
          </button>
        </div>
      ) : (
        <>
          <p className="text-xs text-muted-foreground" data-hidden-in-view={hiddenInView}>
            Showing {visible.length} of {bots.length} bots
            {filters.department !== "all" ? ` in ${filters.department}` : ""}
            {viewSummary ? ` · ${viewSummary}` : ""}
            {hiddenInView > 0 ? ` · ${hiddenInView} hidden` : ""}
          </p>
          {[
            { section: null as string | null, bots: visibleSections.unfiled },
            ...[...visibleSections.filed.entries()].map(([section, botsInSection]) => ({
              section,
              bots: botsInSection,
            })),
          ]
            .filter((group) => group.bots.length > 0)
            .map((group) => (
              <div key={group.section ?? "unfiled"} className="space-y-2 pb-4">
                {group.section && (
                  <p className="text-xs font-semibold uppercase tracking-wide text-muted-foreground">
                    📁 {group.section} · {group.bots.length}
                  </p>
                )}
                <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
                  {group.bots.map((bot) => {
                    const hidden = hiddenBots.includes(bot.name);
                    const preview = previews[bot.name];
                    return (
                      <div key={bot.name} className={hidden ? "opacity-50" : undefined}>
                        <BotProfileCard
                          bot={bot}
                          isActive={bot.name === activeBotName}
                          onSelect={onSelect}
                          onChat={onChat}
                          rosterLabel={botRosterLabel(bot, collidingLabels)}
                          working={workingByBot.get(bot.name)}
                        />
                        <div className="flex items-center gap-1.5 flex-wrap mt-1 px-1">
                          <button
                            type="button"
                            onClick={() =>
                              setHiddenBots((prev) =>
                                prev.includes(bot.name)
                                  ? prev.filter((name) => name !== bot.name)
                                  : [...prev, bot.name],
                              )
                            }
                            className="min-h-6 text-xs text-muted-foreground hover:text-foreground cursor-pointer"
                            title={hidden ? "Show this bot in the roster" : "Hide this bot from the roster"}
                          >
                            👁 {hidden ? "hidden" : "hide"}
                          </button>
                          <select
                            value={newSectionFor === bot.name ? NEW_SECTION_OPTION : (sections[bot.name] ?? "")}
                            onChange={(e) => {
                              // The sentinel opens the naming input; it is
                              // never stored as a section name itself.
                              if (e.target.value === NEW_SECTION_OPTION) {
                                setNewSectionFor(bot.name);
                                setNewSectionName("");
                                return;
                              }
                              setNewSectionFor(null);
                              setSections((prev) => filedSections(prev, bot.name, e.target.value));
                            }}
                            aria-label={`Section for ${bot.name}`}
                            className="min-h-6 text-xs rounded border border-border/50 bg-transparent px-1 py-0.5 text-muted-foreground cursor-pointer"
                          >
                            <option value="">No section</option>
                            {sectionNames.map((section) => (
                              <option key={section} value={section}>
                                {section}
                              </option>
                            ))}
                            <option value={NEW_SECTION_OPTION}>+ New section…</option>
                          </select>
                          {newSectionFor === bot.name && (
                            <span className="inline-flex items-center gap-1">
                              <input
                                value={newSectionName}
                                onChange={(e) => setNewSectionName(e.target.value)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") {
                                    e.preventDefault();
                                    if (namedSection(newSectionName) !== null) {
                                      setSections((prev) => filedSections(prev, bot.name, newSectionName));
                                    }
                                    setNewSectionFor(null);
                                    setNewSectionName("");
                                  }
                                  if (e.key === "Escape") {
                                    setNewSectionFor(null);
                                    setNewSectionName("");
                                  }
                                }}
                                placeholder="Section name"
                                aria-label={`Name the new section for ${bot.name}`}
                                className="min-h-6 w-28 rounded border border-border/50 bg-transparent px-1 py-0.5 text-xs"
                              />
                              <button
                                type="button"
                                disabled={namedSection(newSectionName) === null}
                                onClick={() => {
                                  setSections((prev) => filedSections(prev, bot.name, newSectionName));
                                  setNewSectionFor(null);
                                  setNewSectionName("");
                                }}
                                className="min-h-6 text-xs text-muted-foreground hover:text-foreground disabled:opacity-40"
                              >
                                Add
                              </button>
                            </span>
                          )}
                          {preview && (
                            <span
                              className="ml-auto text-xs text-muted-foreground truncate max-w-40"
                              title={preview.snippet}
                            >
                              💬 {preview.from}: {preview.snippet}
                            </span>
                          )}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            ))}
        </>
      )}

      {createOpen && (
        <BotCreateDialog
          onClose={() => setCreateOpen(false)}
          onCreated={reload}
        />
      )}
    </div>
  );
}
