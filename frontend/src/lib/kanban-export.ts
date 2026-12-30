import { text } from "./api-envelope";

/** Minimal shape needed for CSV export — both Card and KanbanTask satisfy it. */
export interface KanbanCsvRow {
  id: string;
  title: string;
  status: string;
  priority: string | null;
  assignee: string | null;
  companyId?: string | null;
  projectId?: string | null;
  projectName?: string | null;
  estimateHours?: number | null;
  timeSpentSeconds?: number;
  dependencies?: string[];
}

/** Escape one CSV field: quote it when it contains a comma, quote or newline. */
function csvField(value: unknown): string {
  const cell = value == null ? "" : text(value);
  return /[",\n\r]/.test(cell) ? `"${cell.replace(/"/g, '""')}"` : cell;
}

/** Export the board's time/mapping data as CSV (no server dependency). */
export function kanbanCardsToCsv(cards: readonly KanbanCsvRow[]): string {
  const header = [
    "id",
    "title",
    "status",
    "priority",
    "assignee",
    "company_id",
    "project_id",
    "project_name",
    "estimate_hours",
    "time_spent_minutes",
    "dependencies",
  ];
  const rows = cards.map((card) =>
    [
      card.id,
      card.title,
      card.status,
      card.priority ?? "",
      card.assignee ?? "",
      card.companyId ?? "",
      card.projectId ?? "",
      card.projectName ?? "",
      card.estimateHours ?? "",
      Math.round((card.timeSpentSeconds ?? 0) / 60),
      (card.dependencies ?? []).join(";"),
    ]
      .map(csvField)
      .join(","),
  );
  return [header.join(","), ...rows].join("\r\n");
}
