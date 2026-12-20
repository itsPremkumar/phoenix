"use client";

import type React from "react";
import { CheckCheck, RefreshCw, UserPlus, Users, X } from "lucide-react";
import type { Project, ProjectMember } from "@/lib/projects";
import { Badge, Btn, LoadingRows, UnavailableNotice, inputCls } from "@/components/ui";
import { ProjectCard } from "@/components/projects/ProjectCard";
import { initials } from "@/components/projects/project-presentation";
import type { ProjectBot } from "@/components/projects/project-types";
import Link from "@/components/Link";

export interface ProjectStaffingPanelProps {
  project: Project;
  bots: ProjectBot[];
  members: ProjectMember[];
  membersKnown: boolean;
  teamLoading: Record<string, boolean>;
  teamError: string | null | undefined;
  refreshTeam: (projectId: string, options?: { background?: boolean }) => Promise<void>;
  botLabel: (botName: string | null) => string;
  removeBot: (projectId: string, botName: string) => Promise<void>;
  memberBusy: string | null;
  addAgentOpen: boolean;
  setAddAgentOpen: React.Dispatch<React.SetStateAction<boolean>>;
  selectedCount: number;
  attachSelectedBots: (projectId: string) => Promise<void>;
  memberRole: string;
  setMemberRole: React.Dispatch<React.SetStateAction<string>>;
  staffQuery: string;
  setStaffQuery: React.Dispatch<React.SetStateAction<string>>;
  selectedBots: Record<string, string[]>;
  setSelectedBots: React.Dispatch<React.SetStateAction<Record<string, string[]>>>;
  addable: ProjectBot[];
}

export function ProjectStaffingPanel(props: ProjectStaffingPanelProps) {
  const {
    project: p,
    members,
    membersKnown,
    teamLoading,
    teamError,
    refreshTeam,
    botLabel,
    removeBot,
    memberBusy,
    addAgentOpen,
    setAddAgentOpen,
    selectedCount,
    attachSelectedBots,
    memberRole,
    setMemberRole,
    staffQuery,
    setStaffQuery,
    selectedBots,
    setSelectedBots,
    addable,
  } = props;
  return (
                            <ProjectCard title="Crew" icon={<Users className="size-4 text-agent-ink-secondary" />}>
                              <p className="text-xs text-agent-ink-secondary">
                                Attach the agents this project works with. Two or more open a shared room.
                              </p>
                              <div className="flex flex-wrap items-center justify-between gap-2">
                                <p className="inline-flex items-center gap-1.5 text-xs font-semibold text-agent-ink-primary">
                                  <Users className="size-3.5 text-agent-ink-secondary" /> Staff &amp; agents{" "}
                                  {teamLoading[p.id] ? "(loading…)" : membersKnown ? `(${members.length})` : "(not reported)"}
                                </p>
                                <Btn variant="ghost" onClick={() => void refreshTeam(p.id)} disabled={teamLoading[p.id]}>
                                  <RefreshCw className="size-3.5" /> {teamLoading[p.id] ? "Loading…" : "Refresh team"}
                                </Btn>
                              </div>

                              {teamError ? (
                                <UnavailableNotice
                                  what="the project team"
                                  reason={teamError}
                                  onRetry={() => void refreshTeam(p.id)}
                                  retrying={Boolean(teamLoading[p.id])}
                                />
                              ) : null}

                              {teamLoading[p.id] ? (
                                <LoadingRows what="the project team" rows={2} />
                              ) : !membersKnown ? (
                                <p className="text-xs text-agent-ink-secondary">
                                  The project team is not reported
                                  {teamError ? " — the reason is above." : "."}
                                </p>
                              ) : members.length === 0 ? (
                                <p className="text-xs text-agent-ink-secondary">
                                  No agents are attached yet — open <strong>Add agent</strong> to pick some.
                                </p>
                              ) : (
                                <ul className="flex flex-wrap gap-1.5">
                                  {members.map((member) => (
                                    <li
                                      key={member.bot_name}
                                      className="inline-flex items-center gap-1.5 rounded-lg border border-agent-line-subtle bg-agent-surface-canvas px-2 py-1 text-xs"
                                    >
                                      {/*
                                        A staff chip is a project UI, so picking an agent
                                        here has to reach that agent's full record. The name
                                        is the link; the remove control stays a separate
                                        target so the two can never be confused.
                                      */}
                                      <span
                                        aria-hidden="true"
                                        className="inline-flex size-5 shrink-0 items-center justify-center rounded-full bg-agent-surface-raised text-xs font-semibold text-agent-ink-secondary"
                                      >
                                        {initials(botLabel(member.bot_name))}
                                      </span>
                                      <Link
                                        href={`/bots/${encodeURIComponent(member.bot_name)}`}
                                        className="font-semibold hover:text-agent-ink-primary hover:underline"
                                        title={`Open ${botLabel(member.bot_name)}'s full profile: soul, capabilities, skills, model and performance`}
                                      >
                                        {botLabel(member.bot_name)}
                                      </Link>
                                      <span className="text-agent-ink-tertiary">{member.role_in_project}</span>
                                      <Badge tone={member.status === "active" ? "green" : "gray"}>{member.status}</Badge>
                                      <button
                                        type="button"
                                        onClick={() => void removeBot(p.id, member.bot_name)}
                                        disabled={Boolean(memberBusy)}
                                        className="text-agent-ink-tertiary hover:text-agent-status-error disabled:opacity-40"
                                        title={`Remove ${botLabel(member.bot_name)} from this project`}
                                        aria-label={`Remove ${botLabel(member.bot_name)} from this project`}
                                      >
                                        <X className="size-3" />
                                      </button>
                                    </li>
                                  ))}
                                </ul>
                              )}

                              {props.bots.length > 0 && (
                                <div className="space-y-2 border-t border-agent-line-subtle pt-3">
                                  {/*
                                    The roster shows only where it is needed: adding an
                                    agent, or choosing the role one is added under. The
                                    chips above already answer "who is on this project";
                                    this is every agent who is NOT on it, and it sat open
                                    under them by default. The line beside the button keeps
                                    a staged selection from vanishing with the list it was
                                    staged from.
                                  */}
                                  <div className="flex flex-wrap items-center gap-2">
                                    <Btn
                                      variant="ghost"
                                      onClick={() => setAddAgentOpen((previous) => !previous)}
                                      title={
                                        addAgentOpen
                                          ? "Hide the agent roster"
                                          : "Show the agent roster to add someone to this project"
                                      }
                                    >
                                      {addAgentOpen ? <X className="size-3.5" /> : <UserPlus className="size-3.5" />}
                                      {addAgentOpen ? "Hide roster" : "Add agent"}
                                    </Btn>
                                    {selectedCount > 0 && (
                                      <span className="text-xs text-agent-ink-tertiary">
                                        {selectedCount} staged, not added yet
                                      </span>
                                    )}
                                    {!addAgentOpen && selectedCount > 0 && (
                                      <Btn onClick={() => void attachSelectedBots(p.id)} disabled={memberBusy === p.id}>
                                        <UserPlus className="size-3.5" /> Add {selectedCount} selected bot{selectedCount === 1 ? "" : "s"}
                                      </Btn>
                                    )}
                                  </div>

                                  {addAgentOpen && (
                                    <div className="space-y-2">
                                      <div className="flex flex-wrap items-center gap-2">
                                        <label className="text-xs font-semibold text-agent-ink-secondary" htmlFor={`role-${p.id}`}>
                                          New bot role
                                        </label>
                                        <input
                                          id={`role-${p.id}`}
                                          value={memberRole}
                                          onChange={(event) => setMemberRole(event.target.value)}
                                          maxLength={64}
                                          className="min-w-32 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2 py-1 text-xs text-agent-ink-primary"
                                          placeholder="worker"
                                        />
                                      </div>
                                      <div className="flex flex-wrap items-center gap-1.5">
                                        <input
                                          value={staffQuery}
                                          onChange={(event) => setStaffQuery(event.target.value)}
                                          placeholder="Search agents not on this project…"
                                          className={`${inputCls} !w-auto min-w-40 flex-1`}
                                          aria-label={`Search agents to add to ${p.name}`}
                                        />
                                        <Btn
                                          variant="ghost"
                                          onClick={() =>
                                            setSelectedBots((previous) => ({
                                              ...previous,
                                              [p.id]: Array.from(new Set([...(previous[p.id] || []), ...addable.map((bot) => bot.name)])),
                                            }))
                                          }
                                          disabled={addable.length === 0}
                                          title="Stage every agent this search currently shows"
                                        >
                                          <CheckCheck className="size-3.5" /> Select shown
                                        </Btn>
                                        <Btn
                                          variant="ghost"
                                          onClick={() => setSelectedBots((previous) => ({ ...previous, [p.id]: [] }))}
                                          disabled={selectedCount === 0}
                                        >
                                          <X className="size-3.5" /> Clear
                                        </Btn>
                                      </div>
                                      <div className="grid gap-1.5 sm:grid-cols-2">
                                        {addable.map((bot) => {
                                          const checked = (selectedBots[p.id] || []).includes(bot.name);
                                          return (
                                            <label key={bot.name} aria-label={`${bot.display_name || bot.name} @${bot.name}`} className="flex cursor-pointer items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-card px-2.5 py-2 hover:border-agent-line-strong">
                                              <input
                                                type="checkbox"
                                                checked={checked}
                                                onChange={(event) =>
                                                  setSelectedBots((previous) => {
                                                    const current = previous[p.id] || [];
                                                    return {
                                                      ...previous,
                                                      [p.id]: event.target.checked
                                                        ? [...current, bot.name]
                                                        : current.filter((name) => name !== bot.name),
                                                    };
                                                  })
                                                }
                                                className="accent-primary"
                                              />
                                              <span className="min-w-0">
                                                <span className="block truncate text-xs font-medium">{bot.display_name || bot.name}</span>
                                                <span className="block truncate font-mono text-xs text-agent-ink-tertiary">@{bot.name}</span>
                                              </span>
                                            </label>
                                          );
                                        })}
                                      </div>
                                      {addable.length === 0 && (
                                        <p className="text-xs text-agent-ink-tertiary">
                                          {staffQuery.trim()
                                            ? `No agent outside this project matches “${staffQuery.trim()}”.`
                                            : "Every agent on the roster is already on this project."}
                                        </p>
                                      )}
                                      <Btn
                                        onClick={() => void attachSelectedBots(p.id)}
                                        disabled={memberBusy === p.id || selectedCount === 0}
                                      >
                                        <UserPlus className="size-3.5" /> {selectedCount > 0 ? `Add ${selectedCount} selected bot${selectedCount === 1 ? "" : "s"}` : "Select bots to add"}
                                      </Btn>
                                    </div>
                                  )}
                                </div>
                              )}
                            </ProjectCard>
  );
}
