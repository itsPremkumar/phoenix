"use client";

/**
 * The Skills tab of the bot detail page (`/bots/:name`).
 *
 * Two owners, one screen (plan 4.1 "Skills: selected + authored"):
 *   - Selected skills  - catalog picks from the bot's stored selection, with
 *                        the state the server resolved (`enabled`, `missing`,
 *                        `disabled`) and whether the catalog row is installed.
 *   - Authored skills  - skills written in the bot's own workspace, each with
 *                        its state, plus the library's pending proposals.
 *
 * The route answers `unrestricted: true` when the bot stores no selection at
 * all: every catalog skill is loadable and `selected` is `null`. That is a
 * different fact from "the selection is empty", and the panel says which one
 * it is. Counts are the rows rendered - the route sends no separate totals.
 */

import { Btn } from "@/components/ui";
import type { BotSkillRow, BotSkillsWorkspace, DetailState } from "@/lib/bot-detail";
import type { BotProfile } from "@/types/bots";

import { ListState, Notice, Section, TagList, VerbatimBadge } from "./detail-primitives";
import { SECTION_TITLES } from "./hub";

/** State chips for one skill row: the server's state plus its catalog flags. */
function SkillStateChips({ skill }: { skill: BotSkillRow }) {
  return (
    <span className="flex flex-wrap items-center gap-1.5">
      <VerbatimBadge value={skill.state} empty="state not reported" />
      {skill.installed !== null && (
        <span className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs text-muted-foreground">
          {skill.installed ? "installed" : "not installed"}
        </span>
      )}
      {skill.catalog_enabled !== null && (
        <span className="rounded-md border border-border/60 bg-muted/40 px-1.5 py-0.5 text-xs text-muted-foreground">
          catalog {skill.catalog_enabled ? "enabled" : "disabled"}
        </span>
      )}
    </span>
  );
}

function SkillRow({ skill }: { skill: BotSkillRow }) {
  return (
    <li className="rounded-lg border border-border/60 p-2 text-xs">
      <div className="flex flex-wrap items-center gap-1.5">
        <span className="font-medium">{skill.name ?? "name not reported"}</span>
        <SkillStateChips skill={skill} />
      </div>
      {skill.description && <p className="mt-1 text-muted-foreground">{skill.description}</p>}
      <p className="mt-0.5 break-words font-mono text-xs text-muted-foreground/80">
        {skill.path ?? "path not reported"}
      </p>
    </li>
  );
}

function SkillList({
  list,
  noListText,
  emptyText,
  fallbackKey,
}: {
  list: BotSkillRow[] | null;
  noListText: string;
  emptyText: string;
  fallbackKey: string;
}) {
  return (
    <ListState list={list} noListText={noListText} emptyText={emptyText}>
      {(rows) => (
        <ul className="space-y-1.5">
          {rows.map((skill) => (
            <SkillRow key={skill.path ?? skill.name ?? fallbackKey} skill={skill} />
          ))}
        </ul>
      )}
    </ListState>
  );
}

export function BotSkillsTab({
  profile,
  state,
  onRetry,
}: {
  profile: DetailState<BotProfile> | { state: "loading" };
  state: DetailState<BotSkillsWorkspace> | { state: "loading" };
  /** Re-read the page's bundle; offered only while the workspace read failed. */
  onRetry?: () => void;
}) {
  const retry =
    state.state === "error" && onRetry ? (
      <Btn variant="ghost" onClick={onRetry}>
        Retry
      </Btn>
    ) : undefined;
  return (
    <div className="space-y-6">
      {/* ---- The profile's declared surface ----------------------------- */}
      <Section title={SECTION_TITLES.skillsToolsets} state={profile}>
        {(b) => (
          <div className="space-y-3">
            <div>
              <p className="mb-1.5 text-xs text-muted-foreground">Skills declared on the profile</p>
              <TagList items={b.skills} empty="None declared." />
            </div>
            <div>
              <p className="mb-1.5 text-xs text-muted-foreground">
                Toolsets declared on the profile
              </p>
              <TagList items={b.toolsets} empty="None declared." />
            </div>
            <Notice>
              The workspace selection and the authored library below are separate reads; a failure
              in one does not blank the other, and neither is inferred from this profile list.
            </Notice>
          </div>
        )}
      </Section>

      {/* ---- Selected from the catalog ---------------------------------- */}
      <Section title={SECTION_TITLES.skillCatalog} state={state} action={retry}>
        {(workspace) => (
          <div className="space-y-3">
            <p className="text-xs text-muted-foreground">
              Bot workspace{" "}
              <span className="font-mono">{workspace.workspace ?? "not reported"}</span>
              {workspace.unrestricted === true
                ? " · the bot stores no selection, so every catalog skill is loadable."
                : workspace.unrestricted === false
                  ? " · the bot loads only the selected skills below."
                  : " · whether the selection is unrestricted was not reported."}
            </p>
            {workspace.unrestricted === true ? (
              <p className="text-sm text-muted-foreground">
                The Gateway sent no selected list because there is no stored selection - that is not
                an empty selection.
              </p>
            ) : (
              <>
                <p className="text-xs text-muted-foreground">
                  {workspace.selected === null
                    ? "The Gateway sent no selected list."
                    : `${workspace.selected.length} selected skill${workspace.selected.length === 1 ? "" : "s"}.`}
                </p>
                <SkillList
                  list={workspace.selected}
                  noListText="The Gateway sent no selected list, so the selection is unknown rather than empty."
                  emptyText="The server reported an empty selection: no catalog skill is selected."
                  fallbackKey="selected-skill"
                />
              </>
            )}
          </div>
        )}
      </Section>

      {/* ---- Authored by this bot --------------------------------------- */}
      <Section title={SECTION_TITLES.authoredSkills} state={state} action={retry}>
        {(workspace) => (
          <div className="space-y-3">
            <p className="text-xs text-muted-foreground">
              {workspace.authored === null
                ? "The Gateway sent no authored list."
                : `${workspace.authored.length} skill${workspace.authored.length === 1 ? "" : "s"} authored in this bot's workspace.`}
            </p>
            <SkillList
              list={workspace.authored}
              noListText="The Gateway sent no authored list, so the workspace library is unknown rather than empty."
              emptyText="This bot has authored no skill in its workspace."
              fallbackKey="authored-skill"
            />
          </div>
        )}
      </Section>

      {/* ---- Pending library proposals ---------------------------------- */}
      <Section title={SECTION_TITLES.skillPending} state={state} action={retry}>
        {(workspace) => (
          <div className="space-y-3">
            <p className="text-xs text-muted-foreground">
              {workspace.pending === null
                ? "The Gateway sent no pending list."
                : `${workspace.pending.length} pending proposal${workspace.pending.length === 1 ? "" : "s"} in the skill library.`}
            </p>
            <ListState
              list={workspace.pending}
              noListText="The Gateway sent no pending list, so proposals are unknown rather than none."
              emptyText="The skill library has no pending proposal."
            >
              {(rows) => (
                <ul className="space-y-1.5">
                  {rows.map((proposal, index) => (
                    <li
                      key={proposal.id ?? `pending-${index}`}
                      className="rounded-lg border border-border/60 p-2 text-xs"
                    >
                      <div className="flex flex-wrap items-center gap-1.5">
                        <VerbatimBadge value={proposal.action} empty="action not reported" />
                        <span className="font-medium">{proposal.name ?? "name not reported"}</span>
                      </div>
                      <p className="mt-1 text-muted-foreground">
                        {proposal.reason ?? "reason not reported"}
                      </p>
                      <p className="mt-0.5 text-muted-foreground/80">
                        {proposal.created_at ?? "no timestamp reported"}
                      </p>
                    </li>
                  ))}
                </ul>
              )}
            </ListState>
            <Notice>
              Approving or rejecting a proposal is a library decision, not a per-bot one; it is not
              offered here.
            </Notice>
          </div>
        )}
      </Section>
    </div>
  );
}
