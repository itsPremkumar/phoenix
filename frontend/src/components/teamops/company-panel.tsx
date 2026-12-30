"use client";

import { ChevronLeft, ChevronRight, CircleSlash, RefreshCw, User } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { describeServerValue, type ReadErrorMap, textOf } from "@/components/teamops/shared";
import { Btn, EmptyState, ErrorBox, SkeletonList } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  KANBAN_COLUMNS,
  type KanbanTask,
  kanbanStatusLabel,
  listKanbanTasks,
  moveKanbanTask,
  nextKanbanStatus,
  UNMAPPED_COLUMN_ID,
  unmappedKanbanTasks,
} from "@/lib/kanban";
import {
  isNoCompanyConfigured,
  NO_COMPANY_CONFIGURED_VIEW,
  serverReason,
} from "@/lib/server-reasons";
import { companyStatus } from "@/lib/teamops";
import { clockTime } from "@/lib/time";

/** The Company subtab: work board, executive briefing, key figures and status. */
export function CompanyPanel(props: {
  digest: string;
  kpis: Array<Record<string, unknown>>;
  readErrors: ReadErrorMap;
  setError: (message: string) => void;
}) {
  const { digest, kpis, readErrors, setError } = props;
  return (
    <div role="tabpanel" aria-label="Company" className="space-y-3 focus-visible:outline-none">
      <KanbanBoard onError={setError} />
      <CompanyDigest digest={digest} />
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold mb-2">
          Key figures ({readErrors.kpis ? "count unavailable" : kpis.length})
        </p>
        {readErrors.kpis ? (
          <p className="text-xs text-muted-foreground">
            The key figures could not be read, so nothing here is a measurement. See the banner
            above for the server&apos;s reason.
          </p>
        ) : kpis.length === 0 ? (
          <p className="text-xs text-muted-foreground">
            The server reported no KPIs. That is an empty answer, not a measured zero.
          </p>
        ) : (
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            {kpis.slice(0, 12).map((k, i) => {
              // `String(k.value ?? k.current ?? "")` rendered an EMPTY slot
              // in the bold value position for a KPI the server sent
              // without a value, and invented the name "KPI 3" for one
              // without a label. Both are fabrications: an unnamed,
              // unvalued tile is a claim the server never made.
              const raw = k["value"] ?? k["current"];
              const value =
                raw === null || raw === undefined || raw === ""
                  ? "not reported"
                  : typeof raw === "number" || typeof raw === "boolean"
                    ? String(raw)
                    : (textOf(raw) ?? "not reported");
              const name = k["name"] ?? k["label"] ?? k["metric"];
              const nameText =
                typeof name === "number" || typeof name === "boolean" ? String(name) : textOf(name);
              return (
                <div key={nameText ?? JSON.stringify(k)} className="rounded-xl bg-muted/40 p-2.5">
                  <p
                    className={`text-sm font-bold ${value === "not reported" ? "text-xs font-normal text-muted-foreground" : ""}`}
                  >
                    {value}
                  </p>
                  <p className="text-xs text-muted-foreground">
                    {nameText ?? `unnamed figure ${i + 1} — the server sent no label`}
                  </p>
                </div>
              );
            })}
          </div>
        )}
      </div>
      <CompanyStatusBox />
    </div>
  );
}

/**
 * The briefing, or an honest statement of its absence.
 *
 * `executiveDigest` used to resolve a fixed sentence on failure, and this card
 * rendered whatever string it got in the same muted prose as a real briefing —
 * so a down Gateway read exactly like a quiet company. The three states are now
 * separate: a real briefing, a read that failed (the section's `readErrors
 * .digest` banner carries the reason), and a read that succeeded with no text.
 */
function CompanyDigest(props: { digest: string }) {
  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <p className="text-xs font-semibold mb-1.5">Executive briefing</p>
      {props.digest ? (
        <p className="text-xs text-muted-foreground leading-relaxed whitespace-pre-wrap">
          {props.digest}
        </p>
      ) : (
        <p className="text-xs text-muted-foreground">
          The server returned no briefing text. That is an empty answer, not a measured
          &quot;nothing to report&quot; — see the banner above if the read itself failed.
        </p>
      )}
    </div>
  );
}

/**
 * The company's own status document, or the reason the server gave for not
 * having one.
 *
 * This used to be `companyStatus().then(setStatus).catch(() => setStatus(null))`
 * with `if (!status) return null`. That is the catch-and-empty the honesty rules
 * forbid: `GET /api/company/status` answers **404 "No active organizations
 * found. Bootstrap a company first."** whenever no company has been
 * bootstrapped, so the single most common real answer made this box vanish
 * without a trace — a user had no way to learn the feature existed, let alone
 * that it needed setting up.
 *
 * A failure now renders as a visible notice carrying the server's own `detail`.
 */
function CompanyStatusBox() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notConfigured, setNotConfigured] = useState(false);
  useEffect(() => {
    companyStatus().then(
      (s) => {
        setStatus(s);
        setError(null);
        setNotConfigured(false);
      },
      (e) => {
        setStatus(null);
        // The 404 "No active organizations found. Bootstrap a company first."
        // is the server's own setup instruction. `errMsg` rewrites any 404 to
        // "Not found — it may have been deleted.", which would tell the operator
        // their company was lost when the truth is it was never created.
        setNotConfigured(isNoCompanyConfigured(e));
        setError(serverReason(e));
      },
    );
  }, []);
  if (error) {
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold mb-1">Company status</p>
        {notConfigured ? (
          <>
            <p className="text-xs text-muted-foreground">{NO_COMPANY_CONFIGURED_VIEW.title}</p>
            <p className="text-xs text-muted-foreground mt-1">{NO_COMPANY_CONFIGURED_VIEW.hint}</p>
          </>
        ) : (
          <>
            <p className="text-xs text-muted-foreground">
              The Gateway did not report a company. It said: {error}
            </p>
            <p className="text-xs text-muted-foreground mt-1">
              This is a server answer, not a failure to read: nothing here is a measurement of a
              running company.
            </p>
          </>
        )}
      </div>
    );
  }
  if (!status) return null;
  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <p className="text-xs font-semibold mb-2">Company status</p>
      <dl className="max-h-56 space-y-1.5 overflow-y-auto">
        {Object.entries(status).map(([key, value]) => (
          <div key={key} className="grid grid-cols-[minmax(0,10rem)_minmax(0,1fr)] gap-2 text-xs">
            <dt className="truncate font-medium text-muted-foreground">{key}</dt>
            <dd className="break-words">{describeServerValue(value)}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

/**
 * The company's own work board, straight from `GET /api/company/kanban/tasks`.
 *
 * Three measured defects lived here and all three are the same shape — the
 * board drew a conclusion the server never sent:
 *
 *  1. **Cards vanished.** Bucketing was `tasks.filter((t) => t.status ===
 *     col.id)` over four columns, but the server's `TaskStatus` enum has SIX
 *     values (`backlog | todo | in_progress | review | done | blocked`,
 *     alpha/company/kanban.py:18). Measured with rows of `backlog`, `todo` and
 *     `in_progress`: the header read **"Work board (3)"** and **one** card was
 *     rendered. A `blocked` card was equally invisible. The count and the
 *     board disagreed and nothing said why.
 *  2. **Both move buttons rewrote the card to "To do."** `order.indexOf(s)`
 *     is `-1` for an unmodelled status, so `order[min(3, max(0, -1 ± 1))]` is
 *     `order[0]` — in BOTH directions — and `disabled` keyed on the raw
 *     status, so the buttons looked live. A `blocked` card therefore
 *     un-blocked itself, discarding the reason, on either click.
 *  3. **The move buttons were `?`.** A bare ASCII question mark was the entire
 *     visible content of both controls (verified byte-wise), and the assignee
 *     line began with a literal `??`.
 *
 * Now: a card whose status no column holds is rendered in one explicitly
 * labelled "other statuses" column rather than dropped, a move the board cannot
 * express is refused and says so, and both controls carry a glyph and a name.
 */
function KanbanBoard(props: { onError: (m: string) => void }) {
  const [tasks, setTasks] = useState<KanbanTask[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  /** The board is absent because no company was bootstrapped, not broken. */
  const [notConfigured, setNotConfigured] = useState(false);
  /** Card id whose move is in flight — a double-click must not double-post. */
  const [busyCard, setBusyCard] = useState<string | null>(null);
  /** Columns the operator asked to see in full; each otherwise renders 12 cards. */
  const [expandedColumns, setExpandedColumns] = useState<Record<string, boolean>>({});
  const onError = props.onError;

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setTasks(await listKanbanTasks());
      setLoadError(null);
      setNotConfigured(false);
    } catch (e) {
      // Own error state, not only the section's: `listKanbanTasks` rejects, and
      // a section-wide banner does not say which of the four reads failed.
      const reason = serverReason(e);
      const missing = isNoCompanyConfigured(e);
      setNotConfigured(missing);
      setLoadError(reason);
      onError(missing ? NO_COMPANY_CONFIGURED_VIEW.title : `Work board unavailable — ${reason}`);
    } finally {
      setLoading(false);
    }
  }, [onError]);

  useInitialLoad(load);

  const move = async (t: KanbanTask, dir: 1 | -1) => {
    if (busyCard) return;
    const next = nextKanbanStatus(t.status, dir);
    if (!next) return; // no column to move into; the buttons are disabled instead
    setBusyCard(t.id);
    try {
      await moveKanbanTask(t.id, next, `Moved by UI from ${t.status}`, {
        // The row knows its own owner: the board it was read from, the
        // durable id behind a namespaced id, and the version it read.
        boardId: t.boardId ?? null,
        cardId: t.cardId ?? null,
        expectedVersion: t.version ?? null,
      });
      await load();
    } catch (e) {
      props.onError(errMsg(e));
    } finally {
      setBusyCard(null);
    }
  };

  if (loading) return <SkeletonList rows={2} />;
  if (loadError) {
    // "No company configured" is a setup fact, not a fetch failure — calling it
    // one would send the operator looking for a broken network instead of the
    // bootstrap step the Gateway named.
    return (
      <div className="rounded-2xl border border-border/60 bg-card p-4">
        <p className="text-xs font-semibold mb-1.5">Work board</p>
        {notConfigured ? (
          <EmptyState
            title={NO_COMPANY_CONFIGURED_VIEW.title}
            hint={NO_COMPANY_CONFIGURED_VIEW.hint}
          />
        ) : (
          <ErrorBox
            message={`Work board could not be read — this is a fetch failure, not an empty board. (${loadError})`}
            onRetry={() => void load()}
          />
        )}
      </div>
    );
  }
  if (tasks.length === 0) {
    return (
      <div className="rounded-xl border border-border/60 bg-card/50 p-3">
        <EmptyState
          title="No work-board cards reported"
          hint="The server reported an empty board — refresh if you expected cards."
        />
      </div>
    );
  }

  // Cards the four columns cannot hold: `backlog`, `blocked`, and any status a
  // newer Gateway introduces. Rendered, named, and counted — never dropped.
  const other = unmappedKanbanTasks(tasks);
  const inColumns = tasks.length - other.length;
  const columns: Array<{ id: string; label: string; hint: string; items: KanbanTask[] }> = [
    ...KANBAN_COLUMNS.map((c) => ({ ...c, items: tasks.filter((t) => t.status === c.id) })),
    {
      id: UNMAPPED_COLUMN_ID,
      label: "Other statuses",
      hint: "Not shown in the columns above",
      items: other,
    },
  ].filter((c) => c.items.length > 0 || c.id !== UNMAPPED_COLUMN_ID);

  // `move` accepts one request at a time, so every arrow on every card is
  // locked while one move saves. A per-card lock left the other cards looking
  // enabled while their clicks were silently dropped by the guard.
  const locked = busyCard !== null;

  return (
    <div className="rounded-2xl border border-border/60 bg-card p-4">
      <div className="flex items-center gap-2 mb-3">
        <p className="text-xs font-semibold flex-1">
          Work board ({tasks.length})
          {/* The count and the board used to disagree with no explanation. */}
          {other.length > 0 && (
            <span className="font-normal text-muted-foreground">
              {" "}
              — {inColumns} in the columns below, {other.length} in other statuses
            </span>
          )}
        </p>
        {locked && (
          <span className="text-xs text-muted-foreground inline-flex items-center gap-1">
            <CircleSlash className="size-3" aria-hidden="true" /> Another card's move is still
            saving; all moves are locked.
          </span>
        )}
        <Btn variant="ghost" onClick={() => void load()}>
          <RefreshCw className="size-3.5" aria-hidden="true" /> Refresh
        </Btn>
      </div>
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-2">
        {columns.map((col) => (
          <div key={col.id} className="rounded-xl bg-muted/40 p-2 space-y-1.5">
            <p className="text-xs font-bold px-1">
              {col.label} ({col.items.length})
            </p>
            <p className="text-xs text-muted-foreground px-1 -mt-1">{col.hint}</p>
            {col.items.slice(0, expandedColumns[col.id] ? col.items.length : 12).map((t) => {
              const back = nextKanbanStatus(t.status, -1);
              const fwd = nextKanbanStatus(t.status, 1);
              const busy = busyCard === t.id;
              const label = t.title || t.id || "(untitled card)";
              // Another card's save holds the single-move guard; an arrow that
              // looked enabled here would drop its click, so it says why.
              const lockedReason = locked && !busy ? "Another card's move is still saving" : null;
              return (
                <div key={t.id} className="rounded-lg bg-card border border-border/60 p-2">
                  <p className="text-xs font-medium leading-snug">{label}</p>
                  {/* The server's stage, named — including when this build has
                      no column for it, which is why it is in this column. */}
                  <p className="text-xs text-muted-foreground mt-0.5">
                    stage:{" "}
                    {t.status
                      ? (kanbanStatusLabel(t.status) ?? `unrecognised ("${t.status}")`)
                      : "not reported by the server"}
                  </p>
                  {t.assignee && (
                    <p className="text-xs text-muted-foreground mt-0.5 inline-flex items-center gap-1">
                      <User className="size-3" aria-hidden="true" /> {t.assignee}
                    </p>
                  )}
                  {t.updatedAt && (
                    <p className="text-xs text-muted-foreground mt-0.5">
                      server updated {clockTime(t.updatedAt * 1000) ?? "at an unreadable time"}
                    </p>
                  )}
                  <div className="flex gap-1 mt-1.5">
                    <button
                      type="button"
                      onClick={() => void move(t, -1)}
                      disabled={!back || locked}
                      className="p-0.5 rounded bg-muted hover:bg-muted/70 disabled:opacity-30"
                      title={
                        lockedReason ??
                        (back
                          ? `Move "${label}" back to ${kanbanStatusLabel(back) ?? back}`
                          : "This card is in the first column the board shows")
                      }
                      aria-label={
                        lockedReason
                          ? `Move ${label} back — ${lockedReason}`
                          : back
                            ? `Move ${label} back to ${kanbanStatusLabel(back) ?? back}`
                            : `Move ${label} back — not available`
                      }
                    >
                      <ChevronLeft className="size-3.5" aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      onClick={() => void move(t, 1)}
                      disabled={!fwd || locked}
                      className="p-0.5 rounded bg-muted hover:bg-muted/70 disabled:opacity-30"
                      title={
                        lockedReason ??
                        (fwd
                          ? `Move "${label}" forward to ${kanbanStatusLabel(fwd) ?? fwd}`
                          : "This card is in the last column the board shows, or its stage is not one the board can move")
                      }
                      aria-label={
                        lockedReason
                          ? `Move ${label} forward — ${lockedReason}`
                          : fwd
                            ? `Move ${label} forward to ${kanbanStatusLabel(fwd) ?? fwd}`
                            : `Move ${label} forward — not available`
                      }
                    >
                      <ChevronRight className="size-3.5" aria-hidden="true" />
                    </button>
                    {busy && (
                      <span className="text-xs text-muted-foreground inline-flex items-center gap-1">
                        <CircleSlash className="size-3" aria-hidden="true" /> saving…
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
            {col.items.length === 0 && (
              <p className="text-xs text-muted-foreground px-1 py-2">No cards in this column</p>
            )}
            {col.items.length > 12 && (
              <button
                type="button"
                onClick={() =>
                  setExpandedColumns((current) => ({ ...current, [col.id]: !current[col.id] }))
                }
                className="w-full rounded bg-muted px-1 py-1 text-xs text-muted-foreground hover:bg-muted/70"
              >
                {expandedColumns[col.id]
                  ? "Show the first 12"
                  : `Show all ${col.items.length} cards (12 shown)`}
              </button>
            )}
          </div>
        ))}
      </div>
    </div>
  );
}
