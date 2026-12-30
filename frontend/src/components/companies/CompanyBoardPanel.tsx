import { CheckCircle2, LayoutGrid, Plus, XCircle } from "lucide-react";
import { type ReactElement, useState } from "react";
import { reasonOf } from "@/components/companies/company-reasons";
import { Field, inputCls } from "@/components/ui";
import type { Overview } from "@/lib/company";
import * as api from "@/lib/company";

import {
  ActionButton,
  Chip,
  CompanyCard,
  CompanyReadState,
  MeasuredCount,
  Tile,
} from "./company-state";
import { CompanyTabPanel, CompanyTabs } from "./company-tabs";

const COLUMNS = ["todo", "in_progress", "in_review", "done", "blocked"];

function columnTone(column: string): "attention" | "online" | "error" | "neutral" {
  if (column === "blocked") return "error";
  if (column === "done") return "online";
  if (column === "in_review") return "attention";
  return "neutral";
}

/**
 * The company's work board: counts, the new-card form, and each card's moves.
 *
 * The board summary is the overview's own `work` read. When that read failed
 * the card renders the reason and Retry - never six zero tiles, which would
 * claim the board was measured and empty.
 */
function WorkBoard({
  data,
  onReload,
}: {
  data: Overview;
  onReload: () => Promise<void>;
}): ReactElement {
  const [title, setTitle] = useState("");
  const [dod, setDod] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const work = data.work;

  if (!work.reachable) {
    return (
      <CompanyReadState
        what="the work board"
        error={work.error ?? "The Gateway gave no reason."}
        onRetry={() => void onReload()}
      />
    );
  }

  const add = async () => {
    setErr(null);
    try {
      await api.createWorkItem(data.company.company_id, {
        title,
        definition_of_done: dod
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
      });
      setTitle("");
      setDod("");
      await onReload();
    } catch (failure) {
      setErr(reasonOf(failure));
    }
  };

  return (
    <div className="space-y-3">
      <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
        <Tile label="Total" value={<MeasuredCount value={work.total_items ?? null} />} />
        <Tile label="Ready" value={<MeasuredCount value={work.ready_items ?? null} />} />
        <Tile label="In review" value={<MeasuredCount value={work.in_review_items ?? null} />} />
        <Tile label="Blocked" value={<MeasuredCount value={work.blocked_items ?? null} />} />
        <Tile label="Done" value={<MeasuredCount value={work.done_items ?? null} />} />
        <Tile
          label="Missing DoD"
          value={<MeasuredCount value={work.items_missing_dod ?? null} />}
          sub="cannot be verified"
        />
      </div>

      {(work.items_missing_dod ?? 0) > 0 ? (
        <p className="text-xs text-agent-status-attention">
          Cards without a Definition of Done cannot be verified, so the loop flags them instead of
          dispatching them.
        </p>
      ) : null}

      {err ? (
        <CompanyReadState
          what="the card write"
          errorTitle="The card write was refused."
          error={err}
        />
      ) : null}

      <div className="space-y-2 rounded-xl border border-agent-line-subtle p-3">
        <p className="text-xs font-semibold text-agent-ink-secondary">New card</p>
        <Field label="Title">
          <input
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            placeholder="What needs doing?"
            className={inputCls}
          />
        </Field>
        <Field
          label="Definition of Done"
          hint="One per line. Without at least one, the loop will not dispatch this card."
        >
          <textarea
            value={dod}
            onChange={(event) => setDod(event.target.value)}
            rows={3}
            className={inputCls}
          />
        </Field>
        <ActionButton tone="primary" onClick={() => void add()} disabled={!title}>
          <Plus aria-hidden="true" className="size-3.5" /> Create card
        </ActionButton>
      </div>

      {data.company.work_items.length === 0 ? (
        <p className="rounded-xl border border-dashed border-agent-line-subtle px-4 py-6 text-center text-xs text-agent-ink-tertiary">
          The board is empty. Create the first card above; the loop picks up ready work
          automatically.
        </p>
      ) : (
        <ul className="space-y-1.5">
          {data.company.work_items.map((item) => (
            <li
              key={`${item.board_id}:${item.task_id}`}
              className="rounded-xl border border-agent-line-subtle p-3"
            >
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-xs font-semibold text-agent-ink-primary">{item.title}</span>
                <Chip tone={columnTone(item.column)}>{item.column}</Chip>
                <Chip>{item.priority}</Chip>
                {item.assignee_agent_handle ? <Chip>@{item.assignee_agent_handle}</Chip> : null}
                {item.definition_of_done.length === 0 ? <Chip tone="attention">no DoD</Chip> : null}
              </div>
              {item.definition_of_done.length > 0 ? (
                <ul className="mt-1 space-y-0.5 text-xs text-agent-ink-secondary">
                  {item.definition_of_done.map((entry) => (
                    <li key={`${item.task_id}-dod-${entry}`}>• {entry}</li>
                  ))}
                </ul>
              ) : null}
              <div className="mt-2 flex flex-wrap gap-1.5">
                {COLUMNS.map((column) => (
                  <ActionButton
                    key={column}
                    disabled={column === item.column}
                    onClick={() => {
                      setErr(null);
                      void api
                        .moveWorkItem(data.company.company_id, item.task_id, column)
                        .then(() => onReload())
                        .catch((failure: unknown) => setErr(reasonOf(failure)));
                    }}
                  >
                    {column.replace("_", " ")}
                  </ActionButton>
                ))}
              </div>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** Pending proposals and the record of decided ones; a proposal is never an action. */
function ApprovalsCard({
  data,
  onReload,
}: {
  data: Overview;
  onReload: () => Promise<void>;
}): ReactElement {
  const [busy, setBusy] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const pending = data.approvals.filter((approval) => approval.status === "pending");
  const decided = data.approvals.filter((approval) => approval.status !== "pending");

  const decide = async (id: string, decision: "approve" | "reject") => {
    setBusy(id);
    setErr(null);
    try {
      await api.decideApproval(data.company.company_id, id, decision);
      await onReload();
    } catch (failure) {
      setErr(reasonOf(failure));
    } finally {
      setBusy(null);
    }
  };

  return (
    <CompanyCard
      title="Approvals"
      hint="The loop proposes here when its autonomy tier does not let it act alone."
    >
      {err ? (
        <CompanyReadState
          what="the approval decision"
          errorTitle="The approval decision was refused."
          error={err}
        />
      ) : null}
      {pending.length === 0 ? (
        <p className="text-xs text-agent-ink-tertiary">
          Nothing is awaiting approval. The loop proposes here when its autonomy tier allows
          something it may not do itself.
        </p>
      ) : (
        <ul className="space-y-1.5">
          {pending.map((approval) => (
            <li
              key={approval.approval_id}
              className="rounded-xl border border-agent-line-subtle p-3"
            >
              <div className="flex flex-wrap items-center gap-2">
                <Chip tone="attention">{approval.kind}</Chip>
                <span className="text-xs font-semibold text-agent-ink-primary">
                  {approval.title}
                </span>
              </div>
              {approval.rationale ? (
                <p className="mt-1 text-xs text-agent-ink-secondary">{approval.rationale}</p>
              ) : null}
              <div className="mt-2 flex gap-1.5">
                <ActionButton
                  tone="primary"
                  onClick={() => void decide(approval.approval_id, "approve")}
                  disabled={busy === approval.approval_id}
                >
                  <CheckCircle2 aria-hidden="true" className="size-3.5" /> Approve
                </ActionButton>
                <ActionButton
                  tone="danger"
                  onClick={() => void decide(approval.approval_id, "reject")}
                  disabled={busy === approval.approval_id}
                >
                  <XCircle aria-hidden="true" className="size-3.5" /> Reject
                </ActionButton>
              </div>
            </li>
          ))}
        </ul>
      )}
      {decided.length > 0 ? (
        <details className="rounded-xl border border-agent-line-subtle p-3">
          <summary className="cursor-pointer text-xs font-semibold text-agent-ink-secondary">
            {decided.length} decided
          </summary>
          <ul className="mt-2 space-y-1">
            {decided.map((approval) => (
              <li
                key={approval.approval_id}
                className="flex flex-wrap items-center gap-2 text-xs text-agent-ink-secondary"
              >
                <Chip tone={approval.status === "approved" ? "online" : "neutral"}>
                  {approval.status}
                </Chip>
                <span className="text-agent-ink-primary">{approval.title}</span>
                {approval.decision_note ? <span>— {approval.decision_note}</span> : null}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </CompanyCard>
  );
}

/**
 * The Board tab.
 *
 * It keeps the company's own work board and approval queue, and offers the
 * existing Kanban client as the full-board destination instead of growing a
 * second kanban implementation here.
 */
export function CompanyBoardPanel({
  data,
  onReload,
  onOpenBoard,
}: {
  data: Overview;
  onReload: () => Promise<void>;
  onOpenBoard?: (() => void) | undefined;
}): ReactElement {
  const [view, setView] = useState<"board" | "approvals">("board");
  const pendingApprovals = data.approvals.filter(
    (approval) => approval.status === "pending",
  ).length;
  return (
    <div className="space-y-3">
      <CompanyTabs
        label="Board views"
        tabs={[
          {
            id: "board",
            label: "Work board",
            count: data.work.reachable ? (data.work.total_items ?? null) : null,
          },
          { id: "approvals", label: "Approvals", count: pendingApprovals },
        ]}
        value={view}
        onChange={(id) => setView(id === "approvals" ? "approvals" : "board")}
      />
      <CompanyTabPanel label="Work board" active={view === "board"}>
        <CompanyCard
          title="Work board"
          hint="This company's cards, their Definition of Done and their columns."
          actions={
            onOpenBoard ? (
              <ActionButton onClick={onOpenBoard}>
                <LayoutGrid aria-hidden="true" className="size-3.5" /> Open full board
              </ActionButton>
            ) : null
          }
        >
          <WorkBoard data={data} onReload={onReload} />
        </CompanyCard>
      </CompanyTabPanel>
      <CompanyTabPanel label="Approvals" active={view === "approvals"}>
        <ApprovalsCard data={data} onReload={onReload} />
      </CompanyTabPanel>
    </div>
  );
}
