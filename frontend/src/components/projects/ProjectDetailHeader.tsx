import { Building2, Hash } from "lucide-react";
import type * as React from "react";
import { Badge } from "@/components/ui";
import { projectStatusText, projectStatusTone } from "@/lib/chat-shell";

export interface ProjectDetailHeaderProps {
  name: string;
  projectId: string;
  shapeLabel: string;
  shapeTitle: string;
  shapeTone: "purple" | "cyan" | "gray" | "amber";
  status: string;
  /** First company name or id, when attribution answered. */
  companyLabel: string | null;
  /** What to say when there is no company label: a real absence or a failed read. */
  companyNote: string;
  actions: React.ReactNode;
}

/**
 * The selected project's title block: what it is, who it is, and what can be
 * done to it. Status and crew type are the server's strings, never a guess.
 */
export function ProjectDetailHeader(props: ProjectDetailHeaderProps): React.ReactElement {
  return (
    <header
      data-slot="project-detail-header"
      className="rounded-2xl border border-agent-line-subtle bg-agent-surface-card p-4"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 space-y-1.5">
          <h2 className="truncate text-base font-semibold text-agent-ink-primary">{props.name}</h2>
          <div className="flex flex-wrap items-center gap-1.5">
            <span
              className="inline-flex items-center gap-0.5 font-mono text-xs text-agent-ink-tertiary"
              title={`Project id: ${props.projectId}`}
            >
              <Hash aria-hidden="true" className="size-3" />
              {props.projectId.length <= 20 ? props.projectId : `${props.projectId.slice(0, 8)}…`}
            </span>
            <Badge tone={props.shapeTone} title={props.shapeTitle}>
              {props.shapeLabel}
            </Badge>
            <Badge
              tone={projectStatusTone(props.status)}
              title={`status: ${projectStatusText(props.status)}`}
            >
              {projectStatusText(props.status)}
            </Badge>
            {props.companyLabel ? (
              <span className="inline-flex items-center gap-1 rounded-full border border-agent-line-subtle px-2 py-0.5 text-xs font-medium text-agent-ink-secondary">
                <Building2 aria-hidden="true" className="size-3" />
                {props.companyLabel}
              </span>
            ) : (
              <span className="text-xs text-agent-ink-tertiary">{props.companyNote}</span>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">{props.actions}</div>
      </div>
    </header>
  );
}
