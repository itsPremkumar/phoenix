"use client";

import type React from "react";
import {
  Archive,
  ArchiveRestore,
  Brain,
  ChevronRight,
  FileText,
  Folder,
  LayoutGrid,
  MessagesSquare,
  Pencil,
  RefreshCw,
} from "lucide-react";
import {
  updateProject,
  archiveProject,
  restoreProject,
  type Project,
  type ProjectMember,
  type ProjectThread,
} from "@/lib/projects";
import { projectStatusText } from "@/lib/chat-shell";
import { absoluteStamp, relTime } from "@/lib/time";
import { boardViewUrl, roomViewUrl } from "@/lib/workspace-view";
import {
  PROJECT_CONVERSATION_SCOPE_NOTE,
  type ProjectRoomsView,
} from "@/lib/project-hub";
import {
  Badge,
  Btn,
  Field,
  LoadingRows,
  inputCls,
} from "@/components/ui";
import {
  SettingsCard,
  SettingsRow,
  StateBoundary,
} from "@/components/patterns";
import { FolderPicker } from "@/components/common/FolderPicker";
import { ProjectCard } from "@/components/projects/ProjectCard";
import { ProjectConversationRows } from "@/components/projects/project-conversations";
import { ProjectStaffingPanel } from "@/components/projects/project-staffing-panel";
import { ProjectCrewPanel } from "@/components/projects/ProjectCrewPanel";
import { ProjectOverviewPanel } from "@/components/projects/project-overview-panel";
import { presentationRows } from "@/components/projects/project-presentation";
import type { ProjectBot, ProjectConversationListRow } from "@/components/projects/project-types";
import Link from "@/components/Link";
import type { Thread } from "@/types/chat";

/**
 * The domains inside one project's detail pane.
 *
 * The pane used to be one uninterrupted column of seven cards; each domain is
 * now one tab over the same cards, in the order they were already read.
 */
export type DetailTab = "overview" | "crew" | "details" | "work" | "messages" | "operations";

export const DETAIL_TABS: ReadonlyArray<{ id: DetailTab; label: string }> = [
  { id: "overview", label: "Overview" },
  { id: "crew", label: "Crew" },
  { id: "details", label: "Details" },
  { id: "work", label: "Work" },
  { id: "messages", label: "Messages" },
  { id: "operations", label: "Operations" },
];

const detailTabLabel = (id: DetailTab): string =>
  DETAIL_TABS.find((entry) => entry.id === id)?.label ?? id;

/**
 * One rendered detail tab panel.
 *
 * `PageTabs` owns the tablist and emits no DOM ids, so each panel is named by
 * the same label table the tabs read from instead of a duplicated string.
 */
function DetailPanel(props: { tab: DetailTab; active: DetailTab; children: React.ReactNode }) {
  if (props.tab !== props.active) return null;
  return (
    <div role="tabpanel" aria-label={detailTabLabel(props.tab)} className="space-y-3">
      {props.children}
    </div>
  );
}

export interface ProjectDetailPanelProps {
  project: Project;
  detailTab: DetailTab;
  total: number;
  companyLabel: string | null;
  companyNote: string;
  members: ProjectMember[];
  membersKnown: boolean;
  teamLoading: Record<string, boolean>;
  teamError: string | null | undefined;
  refreshTeam: (projectId: string, options?: { background?: boolean }) => Promise<void>;
  botLabel: (botName: string | null) => string;
  removeBot: (projectId: string, botName: string) => Promise<void>;
  memberBusy: string | null;
  bots: ProjectBot[];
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
  editing: { id: string; name: string; instructions: string } | null;
  setEditing: React.Dispatch<
    React.SetStateAction<{ id: string; name: string; instructions: string } | null>
  >;
  editMeta: { company_id: string; folder: string };
  setEditMeta: React.Dispatch<React.SetStateAction<{ company_id: string; folder: string }>>;
  folderDraft: Record<string, string>;
  setFolderDraft: React.Dispatch<React.SetStateAction<Record<string, string>>>;
  folderPickerFor: "create" | "edit" | "inline" | null;
  setFolderPickerFor: React.Dispatch<React.SetStateAction<"create" | "edit" | "inline" | null>>;
  saveProjectFolder: (project: Project) => Promise<void>;
  folderSaving: string | null;
  setDefaultProjectFolder: (project: Project) => Promise<void>;
  presentationCount: number;
  act: (fn: () => Promise<void>, ok: string) => Promise<boolean>;
  threadLoading: boolean;
  threadError: string | null | undefined;
  refreshThreads: (projectId: string) => Promise<void>;
  recentThreads: ProjectThread[];
  conversationRows: ProjectConversationListRow[];
  shareExistingThread: (
    project: Project,
    thread: Pick<Thread, "thread_id" | "title">,
  ) => Promise<void>;
  setThreads: React.Dispatch<React.SetStateAction<Record<string, ProjectThread[]>>>;
  onThreadsChanged: (() => void) | undefined;
  onOpenThread: (id: string) => void;
  room: ProjectRoomsView["rooms"][number] | undefined;
  roomLoading: boolean;
  roomError: string | null | undefined;
  refreshRooms: (projectId: string) => Promise<void>;
  roomsView: ProjectRoomsView | undefined;
  openProjectRoom: (project: Project) => Promise<void>;
  onOpenRoom: ((name: string) => void) | undefined;
  filesFor: string | null;
  setFilesFor: React.Dispatch<React.SetStateAction<string | null>>;
  readProjectFiles: (projectId: string, folder: string) => void;
  fileLoading: boolean;
  fileError: string | null | undefined;
  fileEntries: Array<{ name: string; kind: string }>;
  setDetailTab: React.Dispatch<React.SetStateAction<DetailTab>>;
  onOpenLiveProject: ((projectId: string) => void) | undefined;
}

export function ProjectDetailPanel(props: ProjectDetailPanelProps) {
  const {
    project: p,
    detailTab,
    total,
    companyLabel,
    companyNote,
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
    editing,
    setEditing,
    editMeta,
    setEditMeta,
    folderDraft,
    setFolderDraft,
    folderPickerFor,
    setFolderPickerFor,
    saveProjectFolder,
    folderSaving,
    setDefaultProjectFolder,
    presentationCount,
    act,
    threadLoading,
    threadError,
    refreshThreads,
    recentThreads,
    conversationRows,
    shareExistingThread,
    setThreads,
    room,
    roomLoading,
    roomError,
    refreshRooms,
    roomsView,
    openProjectRoom,
    filesFor,
    setFilesFor,
    readProjectFiles,
    fileLoading,
    fileError,
    fileEntries,
    setDetailTab,
  } = props;
  return (
    <>
                            <DetailPanel tab="overview" active={detailTab}>
                            <ProjectCard title="Overview" icon={<Folder className="size-4 text-agent-ink-secondary" />}>
                              <dl className="space-y-0">
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Name</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{p.name}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Project id</dt>
                                  <dd className="min-w-0 break-all text-right font-mono text-xs font-medium text-agent-ink-primary">{p.id}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Status</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{projectStatusText(p.status)}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Company</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{companyLabel ?? companyNote}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Folder</dt>
                                  <dd className="min-w-0 break-all text-right font-mono text-xs font-medium text-agent-ink-primary">{p.folder ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Created</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{absoluteStamp(p.created_at) ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Updated</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{absoluteStamp(p.updated_at) ?? "not reported"}</dd>
                                </div>
                                <div className="flex items-baseline justify-between gap-3 py-1">
                                  <dt className="shrink-0 text-xs text-agent-ink-tertiary">Conversations</dt>
                                  <dd className="min-w-0 text-right text-xs font-medium text-agent-ink-primary">{total} chat{total === 1 ? "" : "s"}</dd>
                                </div>
                              </dl>
                              {!p.folder && (
                                <div className="space-y-2 rounded-xl border border-agent-status-attention/40 bg-agent-status-attention/5 p-2.5">
                                  <p className="text-xs font-semibold text-agent-status-attention">No project folder</p>
                                  <p className="text-xs text-agent-ink-secondary">
                                    A conversation is bound to a project through its folder: the folder is the
                                    project workspace and the agent&apos;s filesystem jail. Without one, chats cannot
                                    be scoped to this project.
                                  </p>
                                  <div className="flex flex-wrap gap-2">
                                    <input
                                      value={folderDraft[p.id] ?? ""}
                                      onChange={(event) =>
                                        setFolderDraft((previous) => ({ ...previous, [p.id]: event.target.value }))
                                      }
                                      placeholder="Path inside your workspace roots…"
                                      className={`${inputCls} min-w-52 flex-1`}
                                      aria-label={`Project folder for ${p.name}`}
                                    />
                                    <Btn variant="ghost" onClick={() => setFolderPickerFor("inline")}>
                                      Browse…
                                    </Btn>
                                    <Btn
                                      onClick={() => void saveProjectFolder(p)}
                                      disabled={!(folderDraft[p.id] ?? "").trim() || folderSaving === p.id}
                                    >
                                      {folderSaving === p.id ? "Saving…" : "Set folder"}
                                    </Btn>
                                    <Btn
                                      variant="ghost"
                                      onClick={() => void setDefaultProjectFolder(p)}
                                      disabled={folderSaving === p.id}
                                      title="Create the default folder under your workspace root"
                                    >
                                      Use default
                                    </Btn>
                                  </div>
                                  {folderPickerFor === "inline" && (
                                    <FolderPicker
                                      open
                                      startPath={(folderDraft[p.id] ?? "").trim() || null}
                                      onClose={() => setFolderPickerFor(null)}
                                      onPick={(path) => {
                                        setFolderDraft((previous) => ({ ...previous, [p.id]: path }));
                                        setFolderPickerFor(null);
                                      }}
                                    />
                                  )}
                                </div>
                              )}
                              <div className="space-y-1">
                                <p className="text-xs font-semibold text-agent-ink-secondary">Instructions</p>
                                <p className="whitespace-pre-wrap text-xs text-agent-ink-primary">{p.instructions || "No instructions yet."}</p>
                              </div>
                              {presentationCount > 0 ? (
                                <details className="rounded-xl border border-agent-line-subtle p-2.5">
                                  <summary className="cursor-pointer text-xs font-semibold text-agent-ink-secondary">
                                    Presentation ({presentationCount} field{presentationCount === 1 ? "" : "s"})
                                  </summary>
                                  <dl className="mt-2 space-y-1">
                                    {presentationRows(p.presentation).map((row) => (
                                      <div key={row.label} className="flex items-baseline justify-between gap-3 border-b border-agent-line-subtle py-1 last:border-0">
                                        <dt className="shrink-0 font-mono text-xs text-agent-ink-tertiary">{row.label}</dt>
                                        <dd className="min-w-0 break-words text-right text-xs font-medium text-agent-ink-primary">{row.value}</dd>
                                      </div>
                                    ))}
                                  </dl>
                                </details>
                              ) : null}
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="crew" active={detailTab}>
                            <ProjectStaffingPanel
                              project={p}
                              bots={props.bots}
                              members={members}
                              membersKnown={membersKnown}
                              teamLoading={teamLoading}
                              teamError={teamError}
                              refreshTeam={refreshTeam}
                              botLabel={botLabel}
                              removeBot={removeBot}
                              memberBusy={memberBusy}
                              addAgentOpen={addAgentOpen}
                              setAddAgentOpen={setAddAgentOpen}
                              selectedCount={selectedCount}
                              attachSelectedBots={attachSelectedBots}
                              memberRole={memberRole}
                              setMemberRole={setMemberRole}
                              staffQuery={staffQuery}
                              setStaffQuery={setStaffQuery}
                              selectedBots={selectedBots}
                              setSelectedBots={setSelectedBots}
                              addable={addable}
                            />
                            </DetailPanel>

                            <DetailPanel tab="details" active={detailTab}>
                            <ProjectCard title="Project details" icon={<Pencil className="size-4 text-agent-ink-secondary" />}>
                              <div className="flex flex-wrap items-center justify-between gap-2">
                                <p className="text-xs text-agent-ink-secondary">
                                  Rename, retarget or rewrite what every conversation in this project follows.
                                </p>
                                {editing?.id !== p.id && (
                                  <Btn
                                    variant="ghost"
                                    onClick={() => {
                                      setEditing({ id: p.id, name: p.name, instructions: p.instructions });
                                      setEditMeta({ company_id: p.company_id ?? "", folder: p.folder ?? "" });
                                    }}
                                  >
                                    <Pencil className="size-3.5" /> Edit
                                  </Btn>
                                )}
                              </div>
                              {editing?.id === p.id ? (
                                <div className="space-y-2">
                                  <Field label="Project name" hint="Shown everywhere this project is listed.">
                                    <input
                                      value={editing.name}
                                      onChange={(e) => setEditing({ ...editing, name: e.target.value })}
                                      className={inputCls}
                                      aria-label="Project name"
                                    />
                                  </Field>
                                  <Field label="Project instructions" hint="The agent follows these in every conversation inside this project.">
                                    <textarea
                                      value={editing.instructions}
                                      onChange={(e) => setEditing({ ...editing, instructions: e.target.value })}
                                      rows={3}
                                      className={inputCls}
                                      aria-label="Project instructions to save"
                                    />
                                  </Field>
                                  <div className="grid gap-2 sm:grid-cols-2">
                                    <Field label="Project folder" hint="Optional local directory. Browse picks one inside your allowed workspace roots.">
                                      <div className="flex gap-2">
                                        <input
                                          value={editMeta.folder}
                                          onChange={(e) => setEditMeta({ ...editMeta, folder: e.target.value })}
                                          className={inputCls}
                                          placeholder="/path/to/my-project"
                                          aria-label="Project folder"
                                        />
                                        <Btn variant="ghost" onClick={() => setFolderPickerFor("edit")}>
                                          Browse…
                                        </Btn>
                                      </div>
                                      {folderPickerFor === "edit" && (
                                        <FolderPicker
                                          open
                                          startPath={editMeta.folder || null}
                                          onClose={() => setFolderPickerFor(null)}
                                          onPick={(path) => {
                                            setEditMeta({ ...editMeta, folder: path });
                                            setFolderPickerFor(null);
                                          }}
                                        />
                                      )}
                                    </Field>
                                    <Field label="Company ID" hint="Optional company scope.">
                                      <input
                                        value={editMeta.company_id}
                                        onChange={(e) => setEditMeta({ ...editMeta, company_id: e.target.value })}
                                        className={inputCls}
                                        placeholder="northwind-robotics"
                                        aria-label="Company ID"
                                      />
                                    </Field>
                                  </div>
                                  <div className="flex gap-2">
                                    <Btn
                                      onClick={() =>
                                        void act(
                                          () =>
                                            updateProject(p.id, {
                                              name: editing.name.trim() || p.name,
                                              instructions: editing.instructions,
                                              folder: editMeta.folder.trim() || null,
                                              company_id: editMeta.company_id.trim() || null,
                                            }).then(() => setEditing(null)),
                                          "Project updated.",
                                        )
                                      }
                                      disabled={!editing.name.trim() || (editing.name === p.name && editing.instructions === p.instructions && editMeta.folder === (p.folder ?? "") && editMeta.company_id === (p.company_id ?? ""))}
                                    >
                                      Save changes
                                    </Btn>
                                    <Btn variant="ghost" onClick={() => setEditing(null)}>Cancel</Btn>
                                  </div>
                                </div>
                              ) : (
                                <div className="space-y-1.5">
                                  <p className="text-xs font-semibold text-agent-ink-primary">{p.name}</p>
                                  <p className="whitespace-pre-wrap text-xs text-agent-ink-secondary">{p.instructions || "No instructions yet."}</p>
                                </div>
                              )}
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="work" active={detailTab}>
                            <ProjectCard
                              title="Work"
                              icon={<LayoutGrid className="size-4 text-agent-ink-secondary" />}
                              actions={
                                <Link
                                  href={boardViewUrl(p.id)}
                                  className="inline-flex items-center gap-1 rounded-lg border border-agent-line-subtle px-2 py-1 text-xs font-semibold text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
                                >
                                  Open board <ChevronRight aria-hidden="true" className="size-3" />
                                </Link>
                              }
                            >
                              <p className="text-xs text-agent-ink-tertiary">{PROJECT_CONVERSATION_SCOPE_NOTE}</p>
                              <StateBoundary
                                loading={threadLoading}
                                error={threadError ? `This project's conversations could not be read: ${threadError}` : null}
                                onRetry={() => void refreshThreads(p.id)}
                                skeleton={<LoadingRows what="this project's conversations" rows={2} />}
                              >
                                {conversationRows.length === 0 ? (
                                  <p className="text-xs text-agent-ink-secondary">
                                    Empty — Start conversation above, or move a chat here from the sidebar menu.
                                  </p>
                                ) : (
                                  <ProjectConversationRows
                                    project={p}
                                    conversationRows={conversationRows}
                                    onOpenThread={props.onOpenThread}
                                    shareExistingThread={shareExistingThread}
                                    act={act}
                                    setThreads={setThreads}
                                    onThreadsChanged={props.onThreadsChanged}
                                  />
                                )}
                              </StateBoundary>
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="messages" active={detailTab}>
                            <ProjectCard
                              title="Messages"
                              icon={<MessagesSquare className="size-4 text-agent-ink-secondary" />}
                              actions={
                                room ? (
                                  <Link
                                    href={roomViewUrl(room.name)}
                                    className="inline-flex items-center gap-1 rounded-lg border border-agent-line-subtle px-2 py-1 text-xs font-semibold text-agent-ink-primary hover:bg-agent-surface-raised focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-agent-line-focus"
                                  >
                                    Open room <ChevronRight aria-hidden="true" className="size-3" />
                                  </Link>
                                ) : (
                                  <Btn variant="ghost" onClick={() => void openProjectRoom(p)} disabled={!props.onOpenRoom}>
                                    <MessagesSquare className="size-3.5" /> Find room
                                  </Btn>
                                )
                              }
                            >
                              <StateBoundary
                                loading={roomLoading}
                                error={roomError ? `This project's rooms could not be read: ${roomError}` : null}
                                onRetry={() => void refreshRooms(p.id)}
                                skeleton={<LoadingRows what="this project's rooms" rows={1} />}
                                empty={!roomsView || roomsView.rooms.length === 0}
                                emptyState={
                                  <p className="text-xs text-agent-ink-secondary">
                                    {membersKnown && members.length >= 2
                                      ? "No room is bound to this project yet. Find room creates one for the crew."
                                      : membersKnown
                                        ? `No room yet — a shared room opens once this project has 2 agents. It has ${members.length}.`
                                        : "No room is bound to this project. The crew roster has not been read, so whether one is due is unknown."}
                                  </p>
                                }
                              >
                                <ul className="space-y-1">
                                  {(roomsView?.rooms ?? []).map((row) => (
                                    <li
                                      key={row.name}
                                      className="flex flex-wrap items-center gap-2 rounded-lg border border-agent-line-subtle bg-agent-surface-canvas px-2.5 py-1.5 text-xs"
                                    >
                                      <span className="font-medium text-agent-ink-primary">{row.name}</span>
                                      <Badge tone={row.status === "active" ? "green" : "gray"}>{row.status}</Badge>
                                      <span className="text-agent-ink-tertiary">
                                        {row.memberCount} member{row.memberCount === 1 ? "" : "s"}
                                      </span>
                                      <Link
                                        href={roomViewUrl(row.name)}
                                        className="ml-auto font-semibold text-agent-ink-primary hover:underline"
                                      >
                                        Open
                                      </Link>
                                    </li>
                                  ))}
                                </ul>
                              </StateBoundary>
                              <div className="space-y-1 border-t border-agent-line-subtle pt-2">
                                <p className="text-xs font-semibold text-agent-ink-secondary">Recent activity</p>
                                <StateBoundary
                                  loading={threadLoading}
                                  error={threadError ? `Recent activity could not be read: ${threadError}` : null}
                                  empty={recentThreads.length === 0}
                                  emptyState={
                                    <p className="text-xs text-agent-ink-tertiary">No recent activity reported.</p>
                                  }
                                  skeleton={<LoadingRows what="recent activity" rows={1} />}
                                >
                                  <ul className="space-y-0.5">
                                    {recentThreads.map((t) => (
                                      <li key={t.thread_id} className="flex items-center justify-between gap-2 text-xs">
                                        <button
                                          type="button"
                                          onClick={() => props.onOpenThread(t.thread_id)}
                                          className="truncate text-left text-agent-ink-secondary hover:text-agent-ink-primary"
                                        >
                                          {t.display_name || t.thread_id}
                                        </button>
                                        <span className="shrink-0 text-agent-ink-tertiary">
                                          {relTime(t.updated_at) ?? "no date"}
                                        </span>
                                      </li>
                                    ))}
                                  </ul>
                                </StateBoundary>
                              </div>
                            </ProjectCard>
                            </DetailPanel>

                            <DetailPanel tab="operations" active={detailTab}>
                            <SettingsCard title="Project controls">
                              <SettingsRow
                                label="Project lifecycle"
                                description={
                                  p.status === "archived"
                                    ? "This project is archived; restoring returns it to the active list."
                                    : "Archiving keeps its conversations and takes it out of the active list."
                                }
                              >
                                {p.status === "archived" ? (
                                  <Btn variant="ghost" onClick={() => void act(() => restoreProject(p.id), "Restored.")}>
                                    <ArchiveRestore className="size-3.5" /> Restore
                                  </Btn>
                                ) : (
                                  <Btn variant="ghost" onClick={() => void act(() => archiveProject(p.id), "Archived.")}>
                                    <Archive className="size-3.5" /> Archive
                                  </Btn>
                                )}
                              </SettingsRow>
                              {p.folder && (
                                <SettingsRow label="Project files" description={p.folder}>
                                  <Btn
                                    variant="ghost"
                                    onClick={() => {
                                      const folder = p.folder;
                                      if (!folder) return;
                                      if (filesFor === p.id) {
                                        setFilesFor(null);
                                        return;
                                      }
                                      setFilesFor(p.id);
                                      readProjectFiles(p.id, folder);
                                    }}
                                  >
                                    <Folder className="size-3.5" /> Files{filesFor === p.id ? " (open)" : ""}
                                  </Btn>
                                </SettingsRow>
                              )}
                              {filesFor === p.id && (
                                <div className="space-y-1 rounded-xl border border-agent-line-subtle bg-agent-surface-canvas p-2.5 my-3">
                                  <p className="break-all text-xs text-agent-ink-tertiary">{p.folder}</p>
                                  {fileLoading ? (
                                    <LoadingRows what="the project folder" rows={1} />
                                  ) : fileError ? (
                                    <div className="flex flex-wrap items-center gap-2">
                                      <p className="text-xs text-agent-status-error" role="alert">{fileError}</p>
                                      <Btn
                                        variant="ghost"
                                        onClick={() => {
                                          const folder = p.folder;
                                          if (folder) readProjectFiles(p.id, folder);
                                        }}
                                      >
                                        <RefreshCw className="size-3.5" /> Retry
                                      </Btn>
                                    </div>
                                  ) : fileEntries.length === 0 ? (
                                    <p className="text-xs text-agent-ink-tertiary">
                                      The folder is empty — the agent&apos;s work products will appear here.
                                    </p>
                                  ) : (
                                    <ul className="space-y-0.5">
                                      {fileEntries.map((entry) => (
                                        <li key={entry.name} className="flex items-center gap-2 text-xs">
                                          {entry.kind === "dir" ? (
                                            <Folder aria-hidden="true" className="size-3 text-agent-ink-tertiary" />
                                          ) : (
                                            <FileText aria-hidden="true" className="size-3 text-agent-ink-tertiary" />
                                          )}
                                          <span className="truncate">{entry.name}</span>
                                        </li>
                                      ))}
                                    </ul>
                                  )}
                                </div>
                              )}
                            </SettingsCard>

                            <ProjectCard title="Live project state" icon={<Brain className="size-4 text-agent-ink-secondary" />}>
                              <ProjectOverviewPanel projectId={p.id} onOpenLive={props.onOpenLiveProject} />
                              <ProjectCrewPanel
                                projectId={p.id}
                                projectName={p.name}
                                onAddAgent={() => {
                                  setDetailTab("crew");
                                  setAddAgentOpen(true);
                                }}
                              />
                            </ProjectCard>
                            </DetailPanel>
    </>
  );
}
