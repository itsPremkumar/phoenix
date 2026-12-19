"use client";

/**
 * The file-write / file-edit block.
 *
 * A card carrying the touched path (with a one-click copy),
 * the `+N / −N` stat computed from the diff body the run
 * actually reported, and a line-by-line diff view — additions
 * on green, deletions on red, hunk headers dimmed. An output
 * that is not a diff renders its raw text instead of an empty
 * diff, so a write that reported a plain message never looks
 * like a silent no-op.
 */

import { useState, type ReactNode } from "react";
import {
  ChevronDown,
  FileCode2,
  FilePlus2,
  FilePenLine,
  FileText,
  type LucideIcon,
} from "lucide-react";
import type { ToolCall } from "@/types/chat";
import { extractFilePath, parseDiff } from "@/lib/agent-ui";
import { toolStatusView } from "@/components/ToolPill";
import { CopyButton } from "./shared";
import { DiffView } from "./DiffView";

interface FileWriteBlockProps {
  toolCall: ToolCall;
  /** `file-write` or `file-edit` — picks the header icon and label. */
  variant: "file-write" | "file-edit";
  /** Only a live run may describe an unreported call as in flight. */
  inFlight?: boolean;
  /** Start expanded; otherwise the receipt is collapsed. */
  defaultOpen?: boolean;
  /** Client-observed duration, pre-formatted. Empty renders nothing. */
  duration?: string;
}

const VARIANT_META: Record<
  FileWriteBlockProps["variant"],
  { label: string; completedLabel: string; Icon: LucideIcon }
> = {
  "file-write": { label: "File write", completedLabel: "Wrote file", Icon: FilePlus2 },
  "file-edit": { label: "File edit", completedLabel: "Edited file", Icon: FilePenLine },
};

/** A tiny file-type icon from the extension. Decorative only. */
function fileIconFor(path: string): LucideIcon {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  if (["ts", "tsx", "js", "jsx", "mjs", "cjs"].includes(ext)) return FileCode2;
  if (ext === "md" || ext === "txt") return FileText;
  return FileText;
}

/**
 * Renders the file icon. A plain function, not a component chosen during
 * render: the icon is a lookup result, and wrapping the element keeps its
 * identity stable for the compiler.
 */
function renderFileIcon(path: string, className: string): ReactNode {
  const Icon = fileIconFor(path);
  return <Icon className={className} aria-hidden="true" />;
}

export function FileWriteBlock({
  toolCall,
  variant,
  inFlight = false,
  defaultOpen = false,
  duration,
}: FileWriteBlockProps) {
  const [open, setOpen] = useState(defaultOpen);
  const path = extractFilePath(toolCall.args);
  const output = typeof toolCall.output === "string" ? toolCall.output : "";
  const status = toolStatusView(toolCall.status === undefined && inFlight ? "running" : toolCall.status);
  // A proposed or rejected patch is not evidence that any lines were applied.
  // Keep its raw output visible, but do not count or colour it as a landed diff.
  const diff = parseDiff(status.isSuccess ? output : "");
  const isDiff = diff.lines.length > 0;
  const Meta = VARIANT_META[variant];
  const running = status.state === "running";

  return (
    <div
      className={`my-2 overflow-hidden rounded-lg border bg-muted/30 ${
        status.isSuccess ? "border-emerald-500/25"
          : status.state === "error" || status.state === "failed" ? "border-red-500/25" : "border-border/60"
      }`}
      data-file-block
      data-tool-id={toolCall.id}
      data-tool-status={status.state}
    >
      <div className="flex items-center gap-1 px-1.5 py-1">
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          title={status.title}
          className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-0.5 text-left hover:bg-muted/60 transition-colors"
        >
        <Meta.Icon
          className={`size-3.5 shrink-0 ${status.className}`}
          aria-hidden="true"
        />
        <span className="text-[11px] font-semibold text-foreground/90">
          {status.isSuccess ? Meta.completedLabel : Meta.label}
        </span>
        {renderFileIcon(path, "size-3.5 shrink-0 text-muted-foreground")}
        <code
          className="min-w-0 flex-1 truncate font-mono text-[11px] text-foreground/80"
          title={path || "No path reported"}
        >
          {path || (
            <span className="text-muted-foreground">no path reported</span>
          )}
        </code>
        {isDiff && (
          <span className="shrink-0 font-mono text-[11px] tabular-nums">
            <span className="text-emerald-500">+{diff.added}</span>
            <span className="text-muted-foreground"> </span>
            <span className="text-red-500">−{diff.removed}</span>
          </span>
        )}
        {duration && (
          <span className="shrink-0 font-mono text-[11px] tabular-nums text-muted-foreground">
            {duration}
          </span>
        )}
        <span className={`shrink-0 text-[11px] font-medium ${status.className}`}>
          {status.label}
        </span>
        <ChevronDown
          className={`size-3.5 shrink-0 text-muted-foreground transition-transform ${open ? "" : "-rotate-90"}`}
          aria-hidden="true"
        />
        </button>
        <CopyButton text={path} label="Copy file path" />
      </div>

      {open && (
        <div className="border-t border-border/50">
          {isDiff ? (
            <div>
              {/* Codex-style diff header: the stat travels with the
                  diff itself, plus a one-click copy of the raw patch. */}
              <div className="flex items-center gap-2 border-b border-border/40 px-3 py-1">
                <span className="font-mono text-[11px] tabular-nums">
                  <span className="text-emerald-500">+{diff.added}</span>
                  <span className="text-muted-foreground"> </span>
                  <span className="text-red-500">−{diff.removed}</span>
                </span>
                <span className="flex-1" />
                <CopyButton text={output} label="Copy diff" />
              </div>
              <DiffView diff={diff} />
            </div>
          ) : output ? (
            <div>
              <div className={`px-3 pt-2 text-[11px] font-semibold ${status.className}`}>
                {status.outputHeading ?? "Unverified output"}
              </div>
              <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-words px-3 py-2 font-mono text-[11px] text-foreground/70">
                {output}
              </pre>
            </div>
          ) : (
            <div className="px-3 py-2 text-[11px] text-muted-foreground">
              {running ? (variant === "file-edit" ? "Editing file…" : "Writing file…") : "No output reported"}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
