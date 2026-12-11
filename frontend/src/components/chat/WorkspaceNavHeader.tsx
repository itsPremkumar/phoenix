"use client";

/**
 * The workspace navigation header for non-chat views, moved out of
 * `ChatView` unchanged.
 *
 * It carries the section tabs with their own measured badges, the live backend
 * vitals and the keyless free-model catalog menu. Every value is read by the
 * shell and passed in; this module owns no state.
 */

import { Settings } from "lucide-react";
import { NavTabs } from "@/components/NavTabs";
import { WorkspaceVitals } from "@/components/WorkspaceVitals";
import { FreeCatalogMenu } from "@/components/FreeCatalogMenu";
import type { FreeProviderHealth } from "@/lib/freeModels";
import type { FreeCatalogTone } from "@/lib/freeCatalogTone";
import type { WorkspaceView } from "@/lib/workspace-view";
import type { BotProfile } from "@/types/bots";
import type { Project } from "@/lib/projects";

export interface WorkspaceNavHeaderProps {
  view: WorkspaceView;
  handleViewChange: (nextView: WorkspaceView) => void;
  bots: BotProfile[];
  projects: Project[];
  setView: (next: WorkspaceView, explicit?: Readonly<Record<string, string>>) => void;
  selectedModelName: string;
  freeProviders: FreeProviderHealth[];
  freeNote: string | null;
  freeTone: FreeCatalogTone;
  freeRefreshing: boolean;
  refreshFreeCatalog: () => Promise<void>;
  freeReadError: string | null;
  freeSelectionMethod: string | null;
  freeDisclaimer: string | null;
}

export function WorkspaceNavHeader({
  view,
  handleViewChange,
  bots,
  projects,
  setView,
  selectedModelName,
  freeProviders,
  freeNote,
  freeTone,
  freeRefreshing,
  refreshFreeCatalog,
  freeReadError,
  freeSelectionMethod,
  freeDisclaimer,
}: WorkspaceNavHeaderProps) {
  return (
            <header data-lion-pet-keepout="" className="border-b border-border/60 px-3 pt-2 pb-1.5 bg-card/20 shrink-0 space-y-1.5">
              <div className="overflow-x-auto">
                {/* Each badge is that tab's own measured count. The Projects tab must
                  read the project list, not inherit the bot roster: an
                  installation with 42 bots and 2 projects would otherwise show
                  "42" next to Projects. */}
                <NavTabs
                  view={view}
                  onChange={handleViewChange}
                  badge={{ bots: bots.length, projects: projects.length }}
                />
              </div>

              {/* Live backend vitals: connectivity, usage and subsystem readiness.
                Update state moved to `WorkspaceTopBar`, which renders in every
                view — here it was a second instance of a control the chat view
                never showed at all. */}
              <div className="flex items-start justify-between gap-3 flex-wrap">
                <WorkspaceVitals onOpenVitals={() => setView("vitals")} />
                <div className="flex items-center gap-1.5 ml-auto">
                  {/*
                  Clicking the control now opens the provider list rather than
                  re-probing on every click, and the refresh moved inside the
                  panel. Opening a list of what the router currently sees costs
                  no network call, so the old behaviour — a probe triggered by
                  someone reading the numbers — is strictly worse: it was slow,
                  and it mutated the very health state it was reporting. The
                  dot, the sentence and the per-provider rows behind them all
                  read the same state via `freeCatalogTone`.
                */}
                  <FreeCatalogMenu
                    providers={freeProviders}
                    note={freeNote}
                    tone={freeTone}
                    refreshing={freeRefreshing}
                    onRefresh={() => void refreshFreeCatalog()}
                    error={freeReadError}
                    selectionMethod={freeSelectionMethod}
                    disclaimer={freeDisclaimer}
                  />
                  <button
                    type="button"
                    onClick={() => setView("settings")}
                    className="inline-flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground px-2 py-1 rounded-lg hover:bg-muted/70 motion-safe:transition-colors motion-reduce:transition-none"
                    title="Open Settings"
                    aria-label="Open Settings — model selection, theme and API diagnostics"
                  >
                    <Settings className="size-3.5" />
                    {/*
                    This control used to collapse to a bare 30px gear below the
                    `lg` breakpoint, because its only label was behind
                    `hidden lg:inline` and it carried no `aria-label`. A gear
                    glyph next to a model name is guesswork, so the word "Settings"
                    now stays at every width and the selected model is a separate,
                    explicitly-labelled line underneath.
                  */}
                    <span className="whitespace-nowrap">Settings</span>
                    <span className="sr-only">
                      {` — selected model: ${selectedModelName}`}
                    </span>
                    {selectedModelName ? (
                      <span className="hidden lg:inline text-muted-foreground/80 font-normal">
                        · {selectedModelName}
                      </span>
                    ) : null}
                  </button>
                </div>
              </div>
            </header>
  );
}
