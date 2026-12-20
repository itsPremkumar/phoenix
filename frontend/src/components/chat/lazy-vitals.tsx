"use client";

/**
 * The workspace vitals strip, loaded after the first paint.
 *
 * `WorkspaceVitals` is a live status strip: it renders its busy row
 * immediately and only fills in numbers once its probes answer. The probes
 * (`lib/system.ts`) fan out into the memory, skills, scheduler, channels,
 * supervision, MCP and voice readers, plus the host monitor - none of that is
 * needed to paint the chat shell, and a modulepreload of it delays the
 * first paint for a strip that is still showing "Checking backend…" anyway.
 *
 * The placeholder below is the exact busy row `WorkspaceVitals` renders
 * while loading, so deferring the module changes when the probes start, not
 * what the operator sees first.
 */

import { Activity } from "lucide-react";
import dynamic from "@/lib/dynamic";

function VitalsPlaceholder() {
  return (
    <div className="flex items-center gap-3 text-[11px] text-muted-foreground">
      <Activity className="size-3.5 animate-pulse" />
      <span>Checking backend…</span>
    </div>
  );
}

export const WorkspaceVitals = dynamic(
  () =>
    import("@/components/WorkspaceVitals").then((m) => ({
      default: m.WorkspaceVitals,
    })),
  { loading: () => <VitalsPlaceholder /> },
);
