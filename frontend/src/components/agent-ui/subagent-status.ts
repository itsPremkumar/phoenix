import {
  CheckCircle2,
  CircleDashed,
  CircleSlash,
  Clock,
  type LucideIcon,
  XCircle,
} from "lucide-react";
import type { SubagentTask, SubagentTaskStatus } from "@/lib/sse-reducer";

export interface SubagentTaskListProps {
  tasks: SubagentTask[];
}

interface SubagentStatusView {
  label: string;
  className: string;
  Icon: LucideIcon;
}

const STATUS_VIEW: Record<SubagentTaskStatus, SubagentStatusView> = {
  running: { label: "running", className: "text-sky-500", Icon: CircleDashed },
  completed: { label: "completed", className: "text-emerald-500", Icon: CheckCircle2 },
  failed: { label: "failed", className: "text-red-500", Icon: XCircle },
  cancelled: { label: "cancelled", className: "text-muted-foreground", Icon: CircleSlash },
  timed_out: { label: "timed out", className: "text-amber-500", Icon: Clock },
};

export function subagentStatusView(
  status: SubagentTaskStatus,
  completedLabel: "completed" | "done" = "completed",
): SubagentStatusView {
  const view = STATUS_VIEW[status];
  return status === "completed" && completedLabel !== view.label
    ? { ...view, label: completedLabel }
    : view;
}
