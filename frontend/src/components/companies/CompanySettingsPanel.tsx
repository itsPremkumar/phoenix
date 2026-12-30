import { CheckCircle2, Loader2, Play, Trash2, XCircle } from "lucide-react";
import { type ReactElement, useCallback, useEffect, useState } from "react";
import { ConfirmDialog } from "@/components/primitives/overlays/ConfirmDialog";
import { Field, inputCls } from "@/components/ui";
import { text } from "@/lib/api-envelope";
import type { Overview, TickRecord } from "@/lib/company";
import * as api from "@/lib/company";
import { type AsyncRead, settleRead } from "@/lib/use-async-read";

import { reasonOf } from "./company-reasons";
import {
  ActionButton,
  Chip,
  CompanyCard,
  CompanyReadState,
  MeasuredCount,
  Tile,
} from "./company-state";
import { CompanyTabPanel, CompanyTabs } from "./company-tabs";

async function runBusyAction(
  setBusy: (value: boolean) => void,
  setErr: (value: string | null) => void,
  action: () => Promise<void>,
): Promise<void> {
  setBusy(true);
  setErr(null);
  try {
    await action();
  } catch (failure) {
    setErr(reasonOf(failure));
  } finally {
    setBusy(false);
  }
}

/** The charter form. It sends exactly the patch the old Overview panel sent. */
function CharterForm({
  data,
  onReload,
}: {
  data: Overview;
  onReload: () => Promise<void>;
}): ReactElement {
  const company = data.company;
  const [tier, setTier] = useState(company.charter.autonomy_tier);
  const [daily, setDaily] = useState(
    company.charter.budget_daily_usd === null ? "" : String(company.charter.budget_daily_usd),
  );
  const [name, setName] = useState(company.name);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const save = () =>
    void runBusyAction(setBusy, setErr, async () => {
      const patch: Record<string, unknown> = { autonomy_tier: tier };
      if (daily.trim() !== "") patch["budget_daily_usd"] = Number(daily);
      if (name.trim() !== "" && name.trim() !== company.name) patch["name"] = name.trim();
      await api.setLoopPolicy(company.company_id, {});
      await api.patchCompany(company.company_id, patch);
      await onReload();
    });

  return (
    <CompanyCard
      title="Charter"
      hint="The display name and the bounds the loop operates inside. The slug and archetype stay as they were founded."
    >
      <div className="grid gap-3 sm:grid-cols-2">
        <Field
          label="Company name"
          hint="The display name; the slug and archetype stay as they were founded."
        >
          <input
            value={name}
            onChange={(event) => setName(event.target.value)}
            className={inputCls}
          />
        </Field>
        <Field
          label="Autonomy tier"
          hint="Bounds what the loop may do without asking. T0 reads only; T4 restructures the org."
        >
          <select
            value={tier}
            onChange={(event) => setTier(event.target.value)}
            className={inputCls}
          >
            {[
              "T0_observe",
              "T1_advise",
              "T2_execute_routine",
              "T3_self_direct",
              "T4_autonomous",
            ].map((value) => (
              <option key={value} value={value}>
                {value}
              </option>
            ))}
          </select>
        </Field>
        <Field
          label="Daily spend ceiling (USD)"
          hint="The loop refuses to spend when this is unset - it never invents an allowance."
        >
          <input
            value={daily}
            onChange={(event) => setDaily(event.target.value)}
            inputMode="decimal"
            placeholder="e.g. 5.00"
            className={inputCls}
          />
        </Field>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <ActionButton tone="primary" onClick={() => void save()} disabled={busy}>
          {busy ? (
            <Loader2 aria-hidden="true" className="size-3.5 motion-safe:animate-spin" />
          ) : (
            <CheckCircle2 aria-hidden="true" className="size-3.5" />
          )}
          Save charter
        </ActionButton>
      </div>
      {err ? (
        <CompanyReadState
          what="the charter change"
          errorTitle="The charter change was refused."
          error={err}
        />
      ) : null}
    </CompanyCard>
  );
}

/** Spend, kept exactly as measured: an unmeasured figure is never $0.0000. */
function BudgetCard({ data }: { data: Overview }): ReactElement {
  const cost = data.cost;
  return (
    <CompanyCard
      title="Budget"
      hint="Spend is only advanced by a real reading from a run's token usage; it is never estimated from task counts."
    >
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <Tile label="Spend today" value={api.usd(cost.spent_today_usd)} sub={cost.basis} />
        <Tile
          label="Daily ceiling"
          value={cost.budget_daily_usd === null ? "not set" : api.usd(cost.budget_daily_usd)}
        />
        <Tile
          label="Total budget"
          value={cost.budget_total_usd === null ? "not set" : api.usd(cost.budget_total_usd)}
        />
        <Tile
          label="Utilisation"
          value={
            cost.utilization_percent === null ? "not measured" : `${cost.utilization_percent}%`
          }
        />
      </div>
      <p className="text-xs text-agent-ink-tertiary">
        Measured from {cost.measured_run_count} run(s)
        {cost.last_measured_at
          ? ` · last at ${new Date(cost.last_measured_at * 1000).toISOString()}`
          : " · never measured"}
      </p>
    </CompanyCard>
  );
}

/** The client's tick tone, translated into this section's semantic chip tones. */
function tickChipTone(outcome: string): "online" | "error" | "attention" | "neutral" {
  switch (api.tickTone(outcome)) {
    case "green":
      return "online";
    case "red":
      return "error";
    case "amber":
      return "attention";
    default:
      return "neutral";
  }
}

/**
 * A failure row's reason as text: the first reported field, read through the
 * shared scalar reader so a nested object never renders as "[object Object]".
 */
function failureReason(entry: Record<string, unknown>): string {
  const value = entry["error"] ?? entry["reason"];
  if (value === undefined || value === null) return "";
  return text(value, JSON.stringify(value));
}

/** The perpetual loop: policy, one manual tick, and the tick ledger. */
function LoopCard({
  data,
  onReload,
}: {
  data: Overview;
  onReload: () => Promise<void>;
}): ReactElement {
  const [ticks, setTicks] = useState<TickRecord[] | null>(null);
  const [tickErr, setTickErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const companyId = data.company.company_id;

  const landTicks = useCallback((read: AsyncRead<TickRecord[]>) => {
    if (read.state === "ok") setTicks(read.value);
    else if (read.state === "error") setTickErr(read.reason);
  }, []);

  // Action-driven re-read: clearing the previous failure belongs to the event
  // that asks for a fresh read, not to the mount effect.
  const reloadTicks = useCallback(async () => {
    setTickErr(null);
    await settleRead(
      () => api.listTicks(companyId, 25),
      () => false,
      landTicks,
    );
  }, [companyId, landTicks]);

  useEffect(() => {
    let live = true;
    void settleRead(
      () => api.listTicks(companyId, 25),
      () => !live,
      landTicks,
    );
    return () => {
      live = false;
    };
  }, [companyId, landTicks]);

  const toggle = () =>
    void runBusyAction(setBusy, setErr, async () => {
      await api.setLoopPolicy(companyId, { enabled: !data.loop.enabled });
      await onReload();
    });

  const runTick = () =>
    void runBusyAction(setBusy, setErr, async () => {
      await api.runTick(companyId);
      await reloadTicks();
      await onReload();
    });

  return (
    <CompanyCard
      title="Perpetual loop"
      hint="The supervisor that turns the charter, the board and the budget into action."
    >
      <div className="flex flex-wrap items-center gap-3 rounded-xl border border-agent-line-subtle p-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5 text-xs font-semibold text-agent-ink-primary">
            Perpetual loop
            <Chip tone={data.loop.enabled ? "online" : "neutral"}>
              {data.loop.enabled ? "enabled" : "disabled"}
            </Chip>
          </div>
          <p className="text-xs text-agent-ink-secondary">
            {data.loop.enabled
              ? `Runs every ${text(data.company.loop_policy["interval_seconds"], "?")}s, at most ${text(data.company.loop_policy["max_actions_per_tick"], "?")} action(s) per tick.`
              : "Disabled - the loop will not run until you enable it here or in config."}
          </p>
          {data.loop.consecutive_no_progress_ticks > 0 ? (
            <p className="mt-1 text-xs text-agent-status-attention">
              {data.loop.consecutive_no_progress_ticks} consecutive tick(s) with no verified
              outcome.
            </p>
          ) : null}
        </div>
        <ActionButton onClick={() => void toggle()} disabled={busy}>
          {data.loop.enabled ? (
            <XCircle aria-hidden="true" className="size-3.5" />
          ) : (
            <Play aria-hidden="true" className="size-3.5" />
          )}
          {data.loop.enabled ? "Disable" : "Enable"}
        </ActionButton>
        <ActionButton onClick={() => void runTick()} disabled={busy}>
          <Play aria-hidden="true" className="size-3.5" /> Run one tick
        </ActionButton>
      </div>

      {err ? (
        <CompanyReadState
          what="the loop change"
          errorTitle="The loop change was refused."
          error={err}
        />
      ) : null}

      <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
        <Tile
          label="Rituals due"
          value={data.rituals.due.length === 0 ? "none" : data.rituals.due.join(", ")}
        />
        <Tile
          label="Recent outcomes"
          value={<MeasuredCount value={data.loop.recent_outcomes.length} />}
          sub="in the storm window"
        />
        <Tile
          label="Standup cadence"
          value={String(data.rituals.cadence["standup"] ?? "not reported")}
        />
        <Tile
          label="Review cadence"
          value={String(data.rituals.cadence["review"] ?? "not reported")}
        />
      </div>

      <CompanyReadState
        what="the tick ledger"
        loading={ticks === null && !tickErr}
        error={tickErr}
        onRetry={() => void reloadTicks()}
        empty={
          ticks && ticks.length === 0 ? (
            <p className="text-xs text-agent-ink-tertiary">
              The loop has never run. Enable it and run one tick, or let the supervisor sweep pick
              it up.
            </p>
          ) : null
        }
      >
        <ul className="space-y-1.5">
          {ticks?.map((tick) => (
            <li key={tick.tick_id} className="rounded-xl border border-agent-line-subtle p-3">
              <div className="flex flex-wrap items-center gap-2">
                <Chip tone={tickChipTone(tick.outcome)}>{tick.outcome.replace("_", " ")}</Chip>
                <span className="text-xs text-agent-ink-primary">{tick.reason}</span>
                <span className="ml-auto text-xs text-agent-ink-tertiary">
                  {tick.duration_ms === null
                    ? "duration not measured"
                    : `${tick.duration_ms.toFixed(1)}ms`}{" "}
                  · cost {api.usd(tick.cost_usd)} ({tick.cost_basis})
                </span>
              </div>
              {tick.dispatched.length > 0 ? (
                <ul className="mt-1 text-xs text-agent-ink-secondary">
                  {tick.dispatched.map((entry) => (
                    <li key={`${String(entry["kind"])}:${String(entry["reason"])}`}>
                      → {String(entry["kind"])}: {String(entry["reason"])}
                    </li>
                  ))}
                </ul>
              ) : null}
              {tick.failures.length > 0 ? (
                <ul className="mt-1 text-xs text-agent-status-error">
                  {tick.failures.map((entry) => {
                    const kind = text(entry["kind"], "failure");
                    const reason = failureReason(entry);
                    return (
                      <li key={`${kind}:${reason}`}>
                        ✗ {kind}: {reason}
                      </li>
                    );
                  })}
                </ul>
              ) : null}
              {tick.deferred.length > 0 ? (
                <p className="mt-1 text-xs text-agent-ink-tertiary">
                  {tick.deferred.length} deferred by policy
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      </CompanyReadState>
    </CompanyCard>
  );
}

/**
 * The Settings tab: charter, budget, loop, and the danger zone.
 *
 * Both destructive actions are confirmed through the shared `ConfirmDialog` -
 * archive marks the company archived and keeps its history, delete removes the
 * document. Neither is a one-click accident.
 */
export function CompanySettingsPanel({
  data,
  onReload,
  onDeleted,
  onArchiveRequest,
}: {
  data: Overview;
  onReload: () => Promise<void>;
  onDeleted: () => void;
  onArchiveRequest: () => void;
}): ReactElement {
  const company = data.company;
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [view, setView] = useState<"charter" | "budget" | "loop" | "danger">("charter");

  const deleteCompanyForever = async () => {
    await api.deleteCompany(company.company_id);
    setDeleteOpen(false);
    onDeleted();
  };

  return (
    <div className="space-y-3">
      <CompanyTabs
        label="Settings views"
        tabs={[
          { id: "charter", label: "Charter" },
          { id: "budget", label: "Budget" },
          { id: "loop", label: "Loop" },
          { id: "danger", label: "Danger zone" },
        ]}
        value={view}
        onChange={(id) =>
          setView(
            id === "budget"
              ? "budget"
              : id === "loop"
                ? "loop"
                : id === "danger"
                  ? "danger"
                  : "charter",
          )
        }
      />
      <CompanyTabPanel label="Charter" active={view === "charter"}>
        <CharterForm key={company.company_id} data={data} onReload={onReload} />
      </CompanyTabPanel>
      <CompanyTabPanel label="Budget" active={view === "budget"}>
        <BudgetCard data={data} />
      </CompanyTabPanel>
      <CompanyTabPanel label="Loop" active={view === "loop"}>
        <LoopCard data={data} onReload={onReload} />
      </CompanyTabPanel>
      <CompanyTabPanel label="Danger zone" active={view === "danger"}>
        <CompanyCard
          title="Danger zone"
          hint="Archive keeps the company and its history. Delete removes the company document; linked projects, rooms and boards stay."
        >
          <div className="flex flex-wrap gap-2">
            <ActionButton onClick={onArchiveRequest}>
              <Trash2 aria-hidden="true" className="size-3.5" /> Archive company
            </ActionButton>
            <ActionButton tone="danger" onClick={() => setDeleteOpen(true)}>
              <Trash2 aria-hidden="true" className="size-3.5" /> Delete company
            </ActionButton>
          </div>
        </CompanyCard>
      </CompanyTabPanel>
      <ConfirmDialog
        open={deleteOpen}
        onCancel={() => setDeleteOpen(false)}
        onConfirm={deleteCompanyForever}
        title="Delete this company?"
        description="This removes the company document permanently. Linked projects, rooms and boards stay, but the company cannot be restored."
        confirmLabel="Delete company"
        destructive
      />
    </div>
  );
}
