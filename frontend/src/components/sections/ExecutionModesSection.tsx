"use client";

// ExecutionModesSection - one catalogue of the execution and delegation modes
// this system has, where each is used, and whether its value is MEASURED.
//
// It exists because Arena and the dynamic workflow were not findable: both were
// already implemented (`ArenaPanel` in Team Ops, the council strategy picker in
// Messages, `WorkflowsSection`) but nothing collected them, so each was only
// reachable if you already knew which surface owned it.
//
// What makes this a reference rather than a control panel is deliberate. Most of
// these settings are NOT readable from the Gateway - there is no GET route for
// council strategies, execution tiers, or the effective subagent ceilings, and
// no PUT/PATCH for any of them. So a row either shows what the Gateway measured
// (Arena, staged deliberation) or states its own state and links to the surface
// that owns it. No row invents a value, and no row offers a write the Gateway
// would reject.
//
// `ModeReadiness` is the whole contract:
//   live         the Gateway answered; these numbers are measured
//   auto-routed  the engine decides per prompt; observable on the run it chose
//   not-exposed  reachable, but the Gateway has no read route this catalogue
//                could use - so the row links instead of inventing a value
//
// The page is grouped by that contract: one `PageTabs` domain per readiness, so
// "what can the Gateway actually tell me" is one click instead of a scan of six
// cards. Every panel stays mounted and is only hidden when inactive.

import { ArrowUpRight, RefreshCw } from "lucide-react";
import type React from "react";
import { useCallback, useEffect, useState } from "react";
import { PageHeader, PageTabs, SettingsCard, StateBoundary } from "@/components/patterns";
import { Badge, Btn, ErrorBox, SkeletonList } from "@/components/ui";
import {
  type ArenaCatalogue,
  type ArenaCeiling,
  getArenaCatalogue,
  getArenaConfig,
} from "@/lib/arena";
import {
  buildModeFamilies,
  type ModeFamily,
  type ModeReadiness,
  summarySentence,
} from "@/lib/execution-modes-view";
import { errMsg } from "@/lib/http";

const READINESS_META: Record<ModeReadiness, { label: string; tone: "green" | "blue" | "gray" }> = {
  live: { label: "Live from Gateway", tone: "green" },
  "auto-routed": { label: "Auto-routed", tone: "blue" },
  "not-exposed": { label: "No read route", tone: "gray" },
};

/**
 * The page's domains, in the order the tab strip shows them: the three states
 * the catalogue exists to distinguish.
 *
 * The labels here are the tab labels *and* each panel's accessible name, so the
 * strip and its panels cannot drift apart.
 */
const READINESS_TABS: ReadonlyArray<{ id: ModeReadiness; label: string }> = [
  { id: "live", label: "Measured" },
  { id: "auto-routed", label: "Auto-routed" },
  { id: "not-exposed", label: "No read route" },
];

/** The shared tab/panel label for one readiness state. */
function readinessLabel(id: ModeReadiness): string {
  return READINESS_TABS.find((entry) => entry.id === id)?.label ?? id;
}

/**
 * One rendered tab panel. `PageTabs` owns the tablist; the page owns the panel.
 *
 * `PageTabs` emits no DOM ids, so the panel is named by its tab label. Panels
 * stay mounted and are only hidden when inactive.
 */
function ExecutionModesPanel(props: {
  id: ModeReadiness;
  active: boolean;
  children: React.ReactNode;
}) {
  return (
    <div
      role="tabpanel"
      aria-label={readinessLabel(props.id)}
      hidden={!props.active}
      className="space-y-4 focus-visible:outline-none"
    >
      {props.children}
    </div>
  );
}

/**
 * A ceiling the Gateway did not send.
 *
 * `null` renders as an em dash, never as `0`. Zero would not read as unknown;
 * it would read as an instruction ("you may run zero competitors"), which is a
 * claim about the deployment that nothing measured.
 */
function factValue(value: string | number | null): string {
  if (value === null) return "—";
  if (typeof value === "number") return value.toLocaleString();
  return value;
}

/** One mode family: what it is, whether its value is measured, and where it lives. */
function FamilyCard(props: { family: ModeFamily; onOpenView: (view: string) => void }) {
  const { family, onOpenView } = props;
  const meta = READINESS_META[family.readiness];
  return (
    /* The readiness travels in the DOM, not only in the badge's colour. */
    <div data-execution-mode={family.id} data-readiness={family.readiness}>
      <SettingsCard title={family.name} description={family.blurb}>
        <div className="space-y-2 py-3">
          <Badge tone={meta.tone} title={family.readinessNote || undefined}>
            {meta.label}
          </Badge>

          {/*
            The reason a row is not live sits under the badge rather than replacing
            it. A grey chip alone would be indistinguishable from "this feature is
            off", which is a different and much more actionable claim.
          */}
          {family.readinessNote && (
            <p className="border-l-2 border-agent-line-subtle pl-2 text-xs text-agent-ink-secondary">
              {family.readinessNote}
            </p>
          )}
        </div>

        {family.facts.length > 0 && (
          <dl className="grid grid-cols-2 gap-x-4 gap-y-1.5 py-3 text-xs">
            {family.facts.map((f) => (
              <div key={f.label} className="flex min-w-0 justify-between gap-2">
                {/*
                  The label wraps rather than truncating. `truncate` here rendered
                  "Profile · stand..." - an ambiguous name, because the value beside
                  it ("5 competitors, wave 4") does not identify which profile.
                  The value still shrinks first, so a long value cannot push the
                  label out of the row.
                */}
                <dt className="text-agent-ink-secondary">{f.label}</dt>
                <dd
                  className={`shrink-0 text-right tabular-nums ${f.value === null ? "text-agent-ink-tertiary" : "text-agent-ink-primary"}`}
                  title={f.value === null ? "The Gateway did not report this value" : undefined}
                >
                  {factValue(f.value)}
                </dd>
              </div>
            ))}
          </dl>
        )}

        <div className="py-3">
          <Btn variant="ghost" onClick={() => onOpenView(family.view)} ariaLabel={family.action}>
            {family.action}
            <ArrowUpRight className="size-3" />
          </Btn>
        </div>
      </SettingsCard>
    </div>
  );
}

export function ExecutionModesSection(props: {
  /** Navigate to the workspace view that owns a mode. */
  onOpenView?: (view: string) => void;
}) {
  const { onOpenView } = props;
  const [config, setConfig] = useState<ArenaCeiling | null>(null);
  const [catalogue, setCatalogue] = useState<ArenaCatalogue | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<ModeReadiness>("live");

  const refresh = useCallback(async () => {
    setLoading(true);
    setError(null);
    // Two independent reads, reported independently: a Gateway that answers
    // `/arena/config` but not `/arena/profiles` still shows the ceilings, and
    // `Promise.all` would have thrown that half away.
    const [configResult, catalogueResult] = await Promise.allSettled([
      getArenaConfig(),
      getArenaCatalogue(),
    ]);
    setConfig(configResult.status === "fulfilled" ? configResult.value : null);
    setCatalogue(catalogueResult.status === "fulfilled" ? catalogueResult.value : null);
    // The reason is kept so the Arena row can say WHICH read failed.
    const failure = [configResult, catalogueResult].find((r) => r.status === "rejected");
    setError(failure && failure.status === "rejected" ? errMsg(failure.reason) : null);
    setLoading(false);
  }, []);

  useEffect(() => {
    // External read: the loader updates state only after the Gateway answers.
    void (async () => {
      await refresh();
    })();
  }, [refresh]);

  const families = buildModeFamilies({ config, catalogue, arenaError: error });
  const familiesFor = (readiness: ModeReadiness) =>
    families.filter((family) => family.readiness === readiness);
  const measured = familiesFor("live");

  /* A count appears only when the reads settled: a readiness is provisional
     while loading, so a number beside it would be a guess presented as a fact. */
  const tabItems = READINESS_TABS.map((entry) => ({
    id: entry.id,
    label: entry.label,
    count: loading ? null : familiesFor(entry.id).length,
  }));

  /** Narrow a `PageTabs` selection back to this page's own readiness union. */
  const selectTab = (id: string) => {
    const next = READINESS_TABS.find((entry) => entry.id === id);
    if (next) setTab(next.id);
  };

  const renderFamilies = (readiness: ModeReadiness) => (
    <div className="grid gap-3 md:grid-cols-2">
      {familiesFor(readiness).map((family) => (
        <FamilyCard key={family.id} family={family} onOpenView={(view) => onOpenView?.(view)} />
      ))}
    </div>
  );

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Execution modes"
          description="One catalogue of the execution and delegation modes this system has, where each is used, and whether its value is measured."
          actions={
            <Btn
              variant="ghost"
              onClick={() => void refresh()}
              disabled={loading}
              ariaLabel="Refresh mode catalogue"
            >
              <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} />
            </Btn>
          }
          tabs={
            <PageTabs
              aria-label="Execution mode readiness"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              variant="underline"
            />
          }
        />

        {/* A measured claim, not a marketing one: it says how many rows below
            are backed by a real read. */}
        <p className="text-sm text-agent-ink-secondary">
          {loading ? "Reading the Gateway…" : summarySentence(families)}
        </p>

        {error && (
          <ErrorBox
            message={`Arena reads did not answer: ${error}`}
            onRetry={() => void refresh()}
          />
        )}

        <ExecutionModesPanel id="live" active={tab === "live"}>
          {/*
            The measured tab is the only read-backed domain, so it is the only
            panel that owns a read state. The failed-read sentence stays above
            the tabs rather than inside this boundary: one read can fail while
            the other still answered, and the boundary's error state would hide
            the half that did.

            A refresh with measured rows already on screen keeps them visible
            (the header's spinner is the progress); the skeleton is for a first
            read or a retry after a failure, when there is nothing to keep.
          */}
          <StateBoundary
            loading={loading && measured.length === 0}
            skeleton={<SkeletonList rows={4} />}
            empty={!loading && measured.length === 0}
            emptyState="No mode family reports a measured value right now. The other tabs list every mode with its state stated rather than a number invented."
          >
            {renderFamilies("live")}
          </StateBoundary>
        </ExecutionModesPanel>

        <ExecutionModesPanel id="auto-routed" active={tab === "auto-routed"}>
          {renderFamilies("auto-routed")}
        </ExecutionModesPanel>

        <ExecutionModesPanel id="not-exposed" active={tab === "not-exposed"}>
          {renderFamilies("not-exposed")}
        </ExecutionModesPanel>
      </div>
    </div>
  );
}
