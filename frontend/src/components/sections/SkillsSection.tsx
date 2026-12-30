"use client";
import { Download, RefreshCw, Search } from "lucide-react";
import type React from "react";
import { useCallback, useId, useState } from "react";
import { useInitialLoad } from "@/components/hooks/use-initial-load";
import { usePendingFeedback } from "@/components/hooks/use-pending-feedback";
import { PageHeader, PageTabs, pageTabIds, SettingsCard, SettingsRow } from "@/components/patterns";
import { Badge, Btn, EmptyState, ErrorBox, Field, inputCls, Notice } from "@/components/ui";
import { errMsg } from "@/lib/http";
import {
  approveProposal,
  installSkill,
  listProposals,
  listSkills,
  rejectProposal,
  reloadSkills,
  type Skill,
  type SkillProposal,
  setSkillEnabled,
} from "@/lib/skills";
import { useNoticeTimer } from "@/lib/use-notice";
import { SectionReadBoundary } from "./SectionReadBoundary";
import { buildSectionTabItems, runLoad, selectSectionTab } from "./section-helpers";
import { SectionTabPanel } from "./section-tabs";

/**
 * A skill row as the server sends it.
 *
 * `missing` is set on a row the Gateway still has recorded as installed but
 * whose files it could not find. The shared `Skill` type does not declare it
 * yet; reading it structurally keeps this page honest without reshaping the
 * row or casting anything.
 */
type SkillRow = Skill & { missing?: boolean };

/** True when the server said the skill's files are missing. */
function isMissing(skill: Skill): boolean {
  const row: SkillRow = skill;
  return row.missing === true;
}

/** The page's real domains: the installed skill roster and the proposals awaiting review. */
type SkillsTab = "library" | "proposals";

const SKILLS_TABS: ReadonlyArray<{ id: SkillsTab; label: string }> = [
  { id: "library", label: "Skill library" },
  { id: "proposals", label: "Proposals" },
];

export function SkillsSection() {
  const [skills, setSkills] = useState<Skill[]>([]);
  const [proposals, setProposals] = useState<SkillProposal[]>([]);
  const [loading, setLoading, error, setError, notice, setNotice] = usePendingFeedback(true);
  const [search, setSearch] = useState("");
  const [installName, setInstallName] = useState("");
  // The page's domains, navigated by PageTabs. The library opens first because
  // it is the one read that says what this install already has.
  const [tab, setTab] = useState<SkillsTab>("library");
  // One id base for the strip and its panels, so every tab controls the panel
  // it really renders and every panel is named by its tab.
  const tabsBaseId = useId();

  const load = useCallback(async () => {
    await runLoad(
      setLoading,
      setError,
      () => Promise.all([listSkills(), listProposals()]),
      ([s, p]) => {
        setSkills(s);
        setProposals(p);
      },
    );
  }, [setError, setLoading]);

  useInitialLoad(load);

  const { flash } = useNoticeTimer(setNotice, 4000);

  const toggle = async (s: Skill) => {
    try {
      const next = !s.enabled;
      await setSkillEnabled(s.name, next);
      // The backend currently returns only {name, updated}; patch the local row
      // instead of replacing it with that partial object (which blanked the
      // description and lost the enabled state until reload).
      setSkills((prev) => prev.map((x) => (x.name === s.name ? { ...x, enabled: next } : x)));
      flash(`${s.name} ${next ? "enabled" : "disabled"}.`);
    } catch (e) {
      setError(errMsg(e));
    }
  };

  const filtered = skills.filter((s) =>
    `${s.name} ${s.description}`.toLowerCase().includes(search.toLowerCase()),
  );
  // A missing skill cannot be enabled: its files are gone, so counting the
  // server's `enabled: true` row as enabled would overstate the roster.
  const enabledCount = skills.filter((s) => s.enabled && !isMissing(s)).length;
  const missingCount = skills.filter(isMissing).length;

  /** Narrow a PageTabs selection back to the section's own tab union. */
  const selectTab = (id: string) => selectSectionTab(SKILLS_TABS, id, setTab);

  const retry = () => {
    void load();
  };

  /*
   * One read feeds both domains, so each domain gets the same four honest
   * states rather than one page-wide early return. A panel whose data already
   * arrived keeps showing it when a later refresh fails; the page-level error
   * box carries that failure, and the boundary shows it in place of an empty
   * state only when this domain has nothing to show.
   */
  const readBoundary = (opts: {
    hasData: boolean;
    empty?: boolean;
    emptyState?: React.ReactNode;
    skeletonRows?: number;
    children: React.ReactNode;
  }) => (
    <SectionReadBoundary
      loading={loading}
      hasData={opts.hasData}
      error={error}
      empty={opts.empty}
      emptyState={opts.emptyState}
      skeletonRows={opts.skeletonRows}
      onRetry={retry}
    >
      {opts.children}
    </SectionReadBoundary>
  );

  /* A count appears only when its read actually answered: an absent list is not
     a count of zero, and a stale count beside a failed read is not one either. */
  const readAnswered = !loading && error === null;
  const tabItems = buildSectionTabItems(SKILLS_TABS, {
    library: readAnswered ? skills.length : null,
    proposals: readAnswered ? proposals.length : null,
  });

  return (
    <div className="workspace-section flex-1 min-h-0 overflow-y-auto w-full">
      <div className="mx-auto max-w-6xl space-y-4 px-4 py-5 sm:px-6">
        <PageHeader
          title="Skills"
          description="Skills are abilities the agent can use — web research, presentations, spreadsheets and more. Switch off anything you don't need."
          actions={
            <Btn
              variant="ghost"
              onClick={() =>
                void reloadSkills()
                  .then((m) => flash(m))
                  .catch((e) => setError(errMsg(e)))
              }
            >
              <RefreshCw className="size-3.5" /> Reload
            </Btn>
          }
          tabs={
            <PageTabs
              id={tabsBaseId}
              aria-label="Skills domains"
              items={tabItems}
              value={tab}
              onChange={selectTab}
              getPanelId={(tabId) => pageTabIds(tabsBaseId, tabId).panel}
            />
          }
        />

        {error && <ErrorBox message={error} onRetry={() => void load()} />}
        {notice && <Notice message={notice} />}

        {/*  Skill library  */}
        <SectionTabPanel id="library" active={tab === "library"} baseId={tabsBaseId}>
          <SettingsCard
            title="Skill library"
            description="Every installed skill, with the source and version the server reports."
          >
            <div className="py-3 space-y-3">
              <div className="flex flex-col sm:flex-row gap-2">
                <div className="relative flex-1">
                  <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-agent-ink-secondary" />
                  <input
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    placeholder="Search skills…"
                    className={`${inputCls} pl-8`}
                    aria-label="Search skills"
                  />
                </div>
                <span className="text-xs text-agent-ink-secondary self-center">
                  {enabledCount} of {skills.length} enabled
                  {missingCount > 0 ? ` ┬╖ ${missingCount} missing from disk` : ""}
                </span>
              </div>

              {readBoundary({
                hasData: skills.length > 0,
                empty: filtered.length === 0,
                emptyState: (
                  <EmptyState
                    title="No skills found"
                    hint={
                      skills.length === 0
                        ? "The server reported no skills."
                        : "Try a different search."
                    }
                  />
                ),
                skeletonRows: 5,
                children: (
                  <div className="divide-y divide-agent-line-subtle">
                    {filtered.map((s) => {
                      const missing = isMissing(s);
                      return (
                        <SettingsRow
                          key={s.name}
                          label={s.name}
                          {...(missing
                            ? {
                                description: `Recorded as installed, but its skill files are missing from this deployment${s.description ? ` - ${s.description}` : ""}.`,
                              }
                            : s.description
                              ? { description: s.description }
                              : {})}
                        >
                          <div className="flex items-center gap-2 flex-wrap justify-end">
                            {s.source && <Badge tone="gray">{s.source}</Badge>}
                            {s.version && <Badge tone="gray">v{s.version}</Badge>}
                            {missing ? (
                              // The server said the files are gone. A green
                              // switch would claim there is something to turn
                              // off, so the row shows the missing state instead.
                              <Badge
                                tone="amber"
                                title="The server still lists this skill as installed, but its files are missing, so there is nothing to enable."
                              >
                                missing
                              </Badge>
                            ) : (
                              <button
                                type="button"
                                role="switch"
                                aria-checked={s.enabled}
                                aria-label={`${s.enabled ? "Disable" : "Enable"} skill ${s.name}`}
                                onClick={() => void toggle(s)}
                                className={`relative w-10 h-6 rounded-full transition-colors shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus focus-visible:ring-offset-2 focus-visible:ring-offset-agent-surface-canvas ${s.enabled ? "bg-agent-accent-1" : "bg-agent-surface-raised"}`}
                              >
                                <span
                                  className={`absolute top-0.5 size-5 rounded-full bg-agent-surface-card shadow transition-all ${s.enabled ? "left-[18px]" : "left-0.5"}`}
                                />
                              </button>
                            )}
                          </div>
                        </SettingsRow>
                      );
                    })}
                  </div>
                ),
              })}
            </div>
          </SettingsCard>

          <SettingsCard title="Install">
            <div className="py-3">
              <Field
                label="Install a skill by name"
                hint="The name of a skill pack, e.g. a team-shared skill."
              >
                <div className="flex gap-2">
                  <input
                    value={installName}
                    onChange={(e) => setInstallName(e.target.value)}
                    placeholder="skill-name…"
                    className={inputCls}
                    aria-label="Skill name to install"
                  />
                  <Btn
                    onClick={() =>
                      void installSkill(installName.trim())
                        .then((m) => {
                          flash(m);
                          setInstallName("");
                          void load();
                        })
                        .catch((e) => setError(errMsg(e)))
                    }
                    disabled={!installName.trim()}
                  >
                    <Download className="size-3.5" /> Install
                  </Btn>
                </div>
              </Field>
            </div>
          </SettingsCard>
        </SectionTabPanel>

        {/*  Proposals  */}
        <SectionTabPanel id="proposals" active={tab === "proposals"} baseId={tabsBaseId}>
          <SettingsCard title="Proposals">
            <div className="py-3 space-y-2">
              <p className="text-xs font-semibold">
                Review requested ({readAnswered ? proposals.length : "not read"}) — the agent
                proposes new skills, you approve them.
              </p>
              {readBoundary({
                hasData: proposals.length > 0,
                empty: proposals.length === 0,
                emptyState: (
                  <EmptyState
                    title="No proposals waiting"
                    hint="The agent has not proposed any new skills."
                  />
                ),
                skeletonRows: 2,
                children: (
                  <div className="divide-y divide-agent-line-subtle">
                    {proposals.map((p) => (
                      <SettingsRow
                        key={p.id}
                        label={p.name}
                        {...(p.description ? { description: p.description } : {})}
                      >
                        <div className="flex items-center gap-2 flex-wrap justify-end">
                          <Badge tone="amber">{p.status}</Badge>
                          <Btn
                            onClick={() =>
                              void approveProposal(p.id)
                                .then(load)
                                .catch((e) => setError(errMsg(e)))
                            }
                          >
                            Approve
                          </Btn>
                          <Btn
                            variant="ghost"
                            onClick={() =>
                              void rejectProposal(p.id)
                                .then(load)
                                .catch((e) => setError(errMsg(e)))
                            }
                          >
                            Reject
                          </Btn>
                        </div>
                      </SettingsRow>
                    ))}
                  </div>
                ),
              })}
            </div>
          </SettingsCard>
        </SectionTabPanel>
      </div>
    </div>
  );
}
