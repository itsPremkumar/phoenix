"use client";

// The conversation column: search, chips, the GROUPS lenses and every row.
// Moved verbatim from the Messages section.

import {
  AtSign,
  FolderPlus,
  Plus,
  RadioTower,
  Search,
  UserPlus,
  X,
} from "lucide-react";
import { GroupTreeSidebar, NewSubgroupForm } from "@/components/sections/GroupTreeSidebar";
import { Btn, EmptyState, ErrorBox, Field, SkeletonList, inputCls } from "@/components/ui";
import { createGroup as createCompanyGroup } from "@/lib/company";
import { createRoom, createRoomFromTemplate, moveGroup } from "@/lib/comm";
import { groupAvatarEmoji, GROUP_AVATAR_GENERATED_TITLE } from "@/lib/group-avatar";
import { errMsg } from "@/lib/http";
import { hiddenSummary, sectionConversations, unreadLabel } from "@/lib/messages-view";
import { Avatar } from "./Avatar";
import { presenceDotClass } from "./roster";
import type { Conv, Filter } from "./types";
import type { MessagesModel } from "./useMessagesWorkspace";

/**
 * The chip labels, one place, because the key is not always the word.
 *
 * `direct` is labelled **A2A** and `a2u` **A→U**: the pair names the two
 * directions of the same mailbox. **A2A** is every direct thread — agent to
 * agent and agent to you alike, which is what the workspace's own vocabulary
 * calls that list. **A→U** narrows it to the threads carrying mail an agent
 * addressed *to you by name*. The keys stay `direct`/`a2u` — they are the
 * wire/state vocabulary, not copy.
 */
const FILTER_LABELS: Record<Filter, string> = {
  all: "All",
  unread: "Unread",
  groups: "Groups",
  direct: "A2A",
  a2u: "A→U",
  decisions: "Decisions",
  blockers: "Blockers",
  external: "External",
};

export function ConversationList({ model }: { model: MessagesModel }) {
  const {
    activeConvId,
    allConvs,
    avatarByName,
    busyByRoom,
    chipCounts,
    collapsed,
    convListRef,
    convs,
    createTemplate,
    creatingRoom,
    dms,
    dmsError,
    error,
    events,
    filter,
    fmtTime,
    groupBusyCount,
    groupCompanies,
    groupCompaniesNote,
    groupProjects,
    groupProjectsNote,
    groupsTab,
    groupVisibleTree,
    live,
    load,
    loading,
    membersByRoom,
    membersError,
    newDm,
    newGroup,
    newGroupCompany,
    newGroupParent,
    newGroupProject,
    onConvKeyDown,
    onCreateSubgroup,
    openDm,
    openLink,
    openRoom,
    props,
    roomMsgs,
    rooms,
    roomsError,
    roster,
    rosterError,
    search,
    sel,
    send,
    setCollapsed,
    setCreateTemplate,
    setCreatingRoom,
    setError,
    setFilter,
    setGroupsTab,
    setMergingRoom,
    setNewDm,
    setNewGroup,
    setNewGroupCompany,
    setNewGroupParent,
    setNewGroupProject,
    setSearch,
    setShowNewGroup,
    setSubgroupFor,
    showNewGroup,
    startDm,
    subgroupFor,
    templates,
    tree,
    treeError,
    unreadByRoom,
  } = model;

  /**
   * Group creation, rendered as the list rows it sits among.
   *
   * Both controls wear the same row shape as the rooms below — creation is a
   * listing action, not a header toolbar — and the first one wears the group
   * icon every group row wears. The two call sites are the Groups section
   * itself and the "No chats yet" empty state (reachable exactly when no
   * conversation, and so no Groups section, exists), so the controls are
   * never offered in two places at once.
   */
  const renderGroupControls = () => (
    <div>
      <button
        type="button"
        onClick={() => setShowNewGroup((v) => !v)}
        aria-expanded={showNewGroup}
        className="w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 transition-colors dur-fast hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60"
      >
        {/* The same group glyph every group row wears — creation is a row of
            this list, not a toolbar button parked above it. */}
        <Avatar name="__new_group__" group size="lg">
          <span
            className="absolute -right-0.5 -bottom-0.5 size-3.5 rounded-full bg-primary text-primary-foreground ring-2 ring-background inline-flex items-center justify-center"
            aria-hidden="true"
          >
            <Plus className="size-2.5" />
          </span>
        </Avatar>
        <span className="flex-1 text-xs font-semibold">New group</span>
      </button>
      {/* Nested groups: nest one inside the open group, at any time. */}
      <button
        type="button"
        onClick={() => setSubgroupFor(sel?.kind === "group" ? sel.name : null)}
        disabled={!sel || sel.kind !== "group"}
        title={
          sel?.kind === "group"
            ? `Add a group inside ${sel.name}`
            : "Open a group first"
        }
        className="w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 transition-colors dur-fast hover:bg-muted/40 disabled:opacity-50 disabled:hover:bg-transparent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60"
      >
        <span className="size-10 shrink-0 rounded-full bg-muted text-muted-foreground inline-flex items-center justify-center">
          <FolderPlus className="size-4" aria-hidden="true" />
        </span>
        <span className="flex-1 text-xs font-semibold">
          Add group inside
          {sel?.kind === "group" && (
            <span className="ml-1.5 text-xs font-normal text-muted-foreground">
              — {sel.name}
            </span>
          )}
        </span>
      </button>
      {subgroupFor && (
        <div className="px-3 py-2">
          <NewSubgroupForm
            parentName={subgroupFor}
            onCreate={(body) => onCreateSubgroup(subgroupFor, body)}
            onCancel={() => setSubgroupFor(null)}
          />
        </div>
      )}
      {showNewGroup && (
        <div className="px-3 py-2">
          <div className="rounded-xl border border-border/60 p-2.5 space-y-2 bg-card">
            <Field label="Start from a template" hint="Ops rooms are broadcast: the operator posts, the agents act.">
              <select
                value={createTemplate}
                onChange={(e) => setCreateTemplate(e.target.value)}
                className={inputCls}
              >
                <option value="none">Plain group</option>
                {templates.map((template) => (
                  <option key={template.key} value={template.key}>
                    {template.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Company"
              hint={
                groupCompaniesNote
                  ? `Company list unavailable: ${groupCompaniesNote}`
                  : newGroupProject
                    ? "A selected project owns the group's scope; the core group store does not attach a company."
                    : newGroupCompany
                      ? "Company groups accept active employees of that company as members."
                      : "Optional. Leave empty for an unscoped group."
              }
            >
              <select
                value={newGroupCompany}
                onChange={(e) => setNewGroupCompany(e.target.value)}
                className={inputCls}
                aria-label="Company for new group"
              >
                <option value="">No company (unscoped)</option>
                {groupCompanies.map((company) => (
                  <option key={company.company_id} value={company.company_id}>
                    {company.name || company.company_id} · {company.company_id}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Project"
              hint={
                groupProjectsNote
                  ? `Project list unavailable: ${groupProjectsNote}`
                  : "Optional. A project-scoped group is created in the core group store."
              }
            >
              <select
                value={newGroupProject}
                onChange={(e) => setNewGroupProject(e.target.value)}
                className={inputCls}
                aria-label="Project for new group"
              >
                <option value="">No project (unscoped)</option>
                {groupProjects.map((project) => (
                  <option key={project.id} value={project.id}>
                    {project.name} · {project.id}
                  </option>
                ))}
              </select>
            </Field>
            <Field
              label="Inside group"
              hint="Optional. Nest this group under an existing one."
            >
              <select
                value={newGroupParent}
                onChange={(e) => setNewGroupParent(e.target.value)}
                className={inputCls}
                aria-label="Parent group for new group"
              >
                <option value="">Top level (no parent)</option>
                {rooms.map((room) => (
                  <option key={room.name} value={room.name}>
                    {room.name}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="Group name">
              <input
                value={newGroup.name}
                onChange={(e) =>
                  setNewGroup({ ...newGroup, name: e.target.value })
                }
                placeholder="project-atlas"
                className={`${inputCls} font-mono`}
              />
            </Field>
            <Field label="Members (comma-separated bot names)">
              <input
                value={newGroup.members}
                onChange={(e) =>
                  setNewGroup({ ...newGroup, members: e.target.value })
                }
                placeholder="architect, backend, qa"
                className={inputCls}
              />
            </Field>
            <Btn
              onClick={() => {
                if (!newGroup.name.trim() || creatingRoom) return;
                setCreatingRoom(true);
                const name = newGroup.name.trim();
                const parent = newGroupParent.trim();
                const members = newGroup.members
                  .split(",")
                  .map((m) => m.trim())
                  .filter(Boolean);
                const done = () => {
                  setNewGroup({ name: "", members: "" });
                  setNewGroupCompany("");
                  setNewGroupProject("");
                  setNewGroupParent("");
                  setCreateTemplate("none");
                  setShowNewGroup(false);
                  load();
                };
                // Nesting is a separate step so every creation path supports it,
                // including company-scoped groups and template-provisioned rooms.
                const nest = async (createdName: string) => {
                  if (!parent) return;
                  try {
                    await moveGroup(createdName, parent);
                  } catch (e) {
                    setError(`The group was created but could not be nested: ${errMsg(e)}`);
                  }
                };
                const create = async () => {
                  // A project scope goes to the core group store, which is the
                  // only create path that accepts project_id. It takes
                  // precedence over company scope (the company endpoint has
                  // no project field); the hint says so in the form.
                  if (newGroupProject) {
                    if (createTemplate !== "none") {
                      await createRoomFromTemplate({
                        template: createTemplate,
                        name,
                        ...(members.length ? { members } : {}),
                        project_id: newGroupProject,
                      });
                    } else {
                      await createRoom(name, members, { project_id: newGroupProject });
                    }
                    await nest(name);
                  } else if (newGroupCompany) {
                    const result = await createCompanyGroup(newGroupCompany, { name, members });
                    const row = result?.result as Record<string, unknown> | undefined;
                    const created = typeof row?.name === "string" && row.name ? row.name : name;
                    await nest(created);
                  } else if (createTemplate !== "none") {
                    await createRoomFromTemplate({
                      template: createTemplate,
                      name,
                      ...(members.length ? { members } : {}),
                    });
                    await nest(name);
                  } else {
                    await createRoom(name, members);
                    await nest(name);
                  }
                };
                create()
                  .then(done)
                  .catch((e) => setError(errMsg(e)))
                  .finally(() => setCreatingRoom(false));
              }}
              disabled={!newGroup.name.trim() || creatingRoom}
            >
              Create group
            </Btn>
          </div>
        </div>
      )}
    </div>
  );

  /** The lenses over the GROUPS section; exactly one renders at a time. */
  const groupTabs = [
    { key: "all", label: "All" },
    { key: "tree", label: "Tree" },
    { key: "working", label: "Working now" },
  ] as const;

  const renderGroupTabs = () => (
    <div
      className="flex gap-1 px-3 pt-2 pb-1"
      role="tablist"
      aria-label="Group views"
    >
      {groupTabs.map((t) => (
        <button
          key={t.key}
          type="button"
          role="tab"
          aria-selected={groupsTab === t.key}
          onClick={() => setGroupsTab(t.key)}
          className={`text-xs font-bold uppercase tracking-wider px-2 py-1 rounded-md transition-colors dur-fast ${
            groupsTab === t.key
              ? "bg-primary text-primary-foreground"
              : "text-muted-foreground hover:text-foreground hover:bg-muted/60"
          }`}
        >
          {t.label}
        </button>
      ))}
    </div>
  );

  /**
   * The "Working now" lens: rooms whose measured roster has a working member.
   *
   * A room whose presence was never read is NOT quietly "not working" — that
   * would dress an unread roster up as a quiet one. It stays out of the list
   * and is named in the notice above it, or becomes the empty state itself
   * when every room is unread.
   */
  const renderWorkingTab = (rows: Conv[]) => {
    const working = rows.filter((c) => groupBusyCount(c.id) > 0);
    const unread = rows.filter(
      (c) =>
        c.kind === "group" &&
        (membersByRoom[c.title.slice(2)] === undefined ||
          !!membersError[c.title.slice(2)]),
    );
    if (working.length === 0) {
      return (
        <div className="p-3">
          <EmptyState
            title={
              unread.length === 0
                ? "No bots are working right now"
                : "Nothing shown as working"
            }
            hint={
              unread.length === 0
                ? "Every group roster was read, and none report a working member. This is live presence, not an error."
                : `Presence was not read for ${unread.length} group${unread.length === 1 ? "" : "s"} — a member could be working in one, but nothing unmeasured is shown as working.`
            }
          />
        </div>
      );
    }
    return (
      <>
        {unread.length > 0 && (
          <p className="px-3 py-1.5 text-xs text-agent-status-attention">
            {unread.length} group{unread.length === 1 ? "" : "s"} not shown —
            presence was not read for {unread.length === 1 ? "it" : "them"}.
          </p>
        )}
        {working.map(renderConvRow)}
      </>
    );
  };

  /**
   * One flat conversation row.
   *
   * Direct threads always render through this. Group rooms render through it
   * as the GROUPS section's default list — each row carrying its members'
   * live presence — through the "Working now" lens, and as the fallback while
   * the tree read is unavailable; never beside the tree, so a room is still
   * listed only once at a time.
   */
  const renderConvRow = (c: Conv) => {
    const isActive = activeConvId !== null && c.id === activeConvId;
    return (
      <button
        key={c.id}
        type="button"
        data-conv-row
        onClick={() => {
          if (c.origin === "phoenix-link") {
            openLink(c.remoteName ?? c.title.replace(/^↗\s*/, ""));
            return;
          }
          if (c.kind === "group") openRoom(c.title.slice(2));
          else openDm(c.title, dms.find((d) => d.id === c.id)?.messages || []);
        }}
        aria-current={isActive ? "true" : undefined}
        className={`relative w-full flex items-center gap-3 px-3 py-2.5 text-left border-b border-border/40 transition-colors dur-fast focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-primary/60 ${isActive ? "bg-primary/[0.07]" : "hover:bg-muted/40"}`}
      >
        {isActive && (
          <span
            className="absolute left-0 top-1.5 bottom-1.5 w-0.5 rounded-full bg-primary"
            aria-hidden="true"
          />
        )}
        <Avatar
          name={c.title}
          avatar={
            c.kind === "group" ? groupAvatarEmoji(c.title.slice(2)) : null
          }
          title={c.kind === "group" ? GROUP_AVATAR_GENERATED_TITLE : undefined}
          group={c.kind === "group"}
          size="lg"
        >
          {/* A group row shows how many of its members are actually
              working. Counted from the measured roster, and only
              once the roster was read — an unread roster shows no
              dot rather than a green one. */}
          {c.kind === "group" && groupBusyCount(c.id) > 0 && (
            <span
              className="absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full bg-agent-status-online ring-2 ring-background"
              title={`${groupBusyCount(c.id)} member${groupBusyCount(c.id) === 1 ? "" : "s"} working now`}
              aria-label={`${groupBusyCount(c.id)} members working now`}
            />
          )}
        </Avatar>
        <span className="flex-1 min-w-0">
          <span className="flex items-center gap-1.5">
            <span
              className={`text-xs truncate flex-1 ${c.unread > 0 ? "font-bold" : "font-semibold"}`}
            >
              {c.title}
            </span>
            <span
              className={`text-xs shrink-0 tabular-nums ${c.unread > 0 ? "text-primary font-semibold" : "text-muted-foreground"}`}
            >
              {fmtTime(c.lastAt)}
            </span>
          </span>
          <span className="flex items-center gap-1.5 mt-0.5">
            <span
              className={`text-xs truncate flex-1 ${c.unread > 0 ? "text-foreground/90" : "text-muted-foreground"}`}
            >
              {c.subtitle} — {c.lastText || "…"}
            </span>
            {c.unread > 0 && (
              <span
                className="text-xs font-bold bg-primary text-primary-foreground rounded-full min-w-5 h-5 inline-flex items-center justify-center px-1 shrink-0 tabular-nums"
                aria-label={`${c.unread} unread message${c.unread === 1 ? "" : "s"} in ${c.title}`}
              >
                {unreadLabel(c.unread)}
              </span>
            )}
          </span>
          {/* The bots themselves, with their measured presence — the row is a
              claim about who is in the room, so the roster behind it is read
              for every group (see the presence effect) and a dot only appears
              once that read answered. An unread roster shows neutral dots and
              says so on hover, never a green one nobody measured. */}
          {c.kind === "group" && c.members.length > 0 && (
            <span className="flex items-center gap-1 mt-1">
              {c.members.slice(0, 4).map((m) => {
                const list = membersByRoom[c.title.slice(2)];
                const read =
                  list !== undefined && !membersError[c.title.slice(2)];
                const entry = list?.find((x) => x.name === m);
                return (
                  <span
                    key={m}
                    className="relative"
                    title={
                      read
                        ? `${entry?.displayName || m} — ${entry?.state ?? "state not reported"}`
                        : `${m} — presence not read`
                    }
                  >
                    <Avatar name={m} avatar={avatarByName[m] ?? null} size="sm" />
                    <span
                      className={`absolute -right-0.5 -bottom-0.5 size-2 rounded-full ring-1 ring-background ${
                        read
                          ? presenceDotClass(entry?.state ?? null)
                          : "bg-muted-foreground/30"
                      }`}
                      aria-hidden="true"
                    />
                  </span>
                );
              })}
              {c.members.length > 4 && (
                <span className="text-xs text-muted-foreground pl-0.5">
                  +{c.members.length - 4}
                </span>
              )}
            </span>
          )}
        </span>
      </button>
    );
  };

  return (
            <div className="flex min-h-0 flex-1 flex-col bg-agent-surface-panel/40">
              <div className="p-3 space-y-2 border-b border-border/60">
                <div className="relative">
              <Search className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                onKeyDown={(e) => {
                  // Escape clears rather than blurring: a search that matched
                  // nothing is the state an operator most wants to back out of,
                  // and reaching for the mouse to undo it is the slowest path.
                  if (e.key === "Escape" && search) {
                    e.preventDefault();
                    setSearch("");
                  }
                }}
                placeholder="Search chats…"
                aria-label="Search chats"
                className={`${inputCls} pl-8 ${search ? "pr-8" : ""}`}
              />
              {search && (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  className="absolute right-2 top-1/2 -translate-y-1/2 p-0.5 rounded hover:bg-muted text-muted-foreground"
                  title="Clear search"
                  aria-label="Clear search"
                >
                  <X className="size-3.5" aria-hidden="true" />
                </button>
              )}
            </div>
            {/* Each chip counts what IT would show under the current search —
                measured from the same predicate the list renders with. A chip
                with no number invites the reader to press it to find out, and a
                chip that reads `0` is the useful answer: nothing to see. */}
            <div className="flex gap-1 overflow-x-auto flex-nowrap -mx-0.5 px-0.5 pb-0.5">
              {(
                [
                  "all",
                  "unread",
                  "groups",
                  "direct",
                  "a2u",
                  "decisions",
                  "blockers",
                  "external",
                ] as Filter[]
              ).map((f) => {
                const active = filter === f;
                const count = chipCounts[f];
                const label = FILTER_LABELS[f];
                return (
                  <button
                    key={f}
                    type="button"
                    onClick={() => setFilter(f)}
                    aria-pressed={active}
                    className={`shrink-0 text-xs px-2.5 py-1 rounded-full font-semibold inline-flex items-center gap-1 transition-colors dur-fast ${
                      active
                        ? "bg-primary text-primary-foreground elev-1"
                        : count === 0
                          ? // An empty chip is dimmed so it reads as "none", not as
                            // a filter waiting to be tried — but never hidden: a
                            // chip that disappears would take the zero with it.
                            "bg-muted/40 text-muted-foreground/70 hover:text-foreground hover:bg-muted/60"
                          : "bg-muted/60 text-muted-foreground hover:text-foreground hover:bg-muted"
                    }`}
                  >
                    {label}
                    <span
                      className={`text-xs font-bold tabular-nums ${active ? "text-primary-foreground/80" : "text-muted-foreground/80"}`}
                    >
                      {count}
                    </span>
                  </button>
                );
              })}
            </div>
            {/* What the filter and search hid. `null` when nothing was hidden,
                so the happy path carries no sentence at all. */}
            {(() => {
              const hidden = hiddenSummary(convs.length, allConvs.length);
              return hidden ? (
                <p
                  className="text-xs text-muted-foreground"
                  data-messages-hidden-summary
                >
                  {hidden}
                </p>
              ) : null;
            })()}
            {/* A decisions/blockers filter can only search history that was
                read. Those rooms are excluded above — excluding them silently
                would read as "no decisions in this workspace", so the count of
                rooms that were never searched is stated beside the filter. */}
            {(filter === "decisions" || filter === "blockers") &&
              (() => {
                const unsearched = allConvs.filter((c) => {
                  const msgs =
                    c.kind === "group"
                      ? roomMsgs[c.title.slice(2)]
                      : dms.find((d) => d.id === c.id)?.messages;
                  return !msgs;
                }).length;
                return unsearched > 0 ? (
                  <p
                    className="text-xs text-agent-status-attention"
                    data-messages-unsearched
                  >
                    {unsearched} room{unsearched === 1 ? "" : "s"} excluded —{" "}
                    {unsearched === 1 ? "its" : "their"} history has not been
                    read yet, so {unsearched === 1 ? "it was" : "they were"} not
                    searched. Not a clean result.
                  </p>
                ) : null;
              })()}
            {/* An empty A→U list has two possible causes, and they are not the
                same claim: no agent has written to you, or the rows that did
                never reported a recipient (the mailbox mapper stores a missing
                `receiver_name` as ""). Say so when the list is empty, because
                "no inbound mail" would be the wrong of the two. */}
            {filter === "a2u" &&
              convs.length === 0 &&
              dms.length > 0 && (
                <p
                  className="text-xs text-muted-foreground"
                  data-messages-a2u-note
                >
                  A→U counts only mail an agent addressed to you by name. None
                  of the {dms.length} direct thread{dms.length === 1 ? "" : "s"}{" "}
                  read here carries one — a message with no reported recipient is
                  not counted.
                </p>
              )}
            {/* Group creation controls render with the GROUPS section — see
                renderGroupControls — not here in the fixed header. This header
                keeps only the filters and the per-list read failures. */}
            <div className="flex gap-2">
              <div className="relative flex-1 min-w-0">
                <AtSign
                  className="size-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-muted-foreground pointer-events-none"
                  aria-hidden="true"
                />
                <input
                  value={newDm}
                  onChange={(e) => setNewDm(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") startDm();
                  }}
                  placeholder="Message an agent directly…"
                  aria-label="Start direct chat"
                  className={`${inputCls} pl-8`}
                />
              </div>
              <button
                type="button"
                onClick={startDm}
                disabled={!newDm.trim() || !props.threadId}
                className="size-9 shrink-0 rounded-xl bg-muted/60 border border-border/70 inline-flex items-center justify-center text-muted-foreground hover:text-foreground hover:bg-muted disabled:opacity-40 transition-colors dur-fast"
                title={
                  props.threadId
                    ? "Open a direct chat with this agent"
                    : "Open a chat first — direct threads live inside one"
                }
                aria-label="Open direct chat"
              >
                <UserPlus className="size-4" aria-hidden="true" />
              </button>
            </div>
            {!props.threadId && (
              <p className="text-xs text-muted-foreground">
                A2A chats live inside a conversation — open or start a chat
                to unlock them. Groups work anytime.
              </p>
            )}
            {/* External messaging lives in one place: External Phoenix.
                This surface only links there — identity, contacts and send
                are owned by the dedicated Phoenix Link panel. */}
            <div
              className="mt-2 rounded-xl border border-border/50 bg-muted/20 p-2 space-y-1.5"
              data-external-panel
            >
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-muted-foreground">
                  <RadioTower className="size-3.5" aria-hidden="true" />
                  External · Phoenix Link
                </span>
                <button
                  type="button"
                  onClick={() => props.onOpenExternal?.()}
                  className="text-xs px-2 py-0.5 rounded-full bg-muted/60 border border-border/70 text-muted-foreground hover:text-foreground hover:bg-muted transition-colors dur-fast"
                  title="Open the External Phoenix view"
                >
                  Open External Phoenix →
                </button>
              </div>
              <p className="text-xs text-muted-foreground" data-external-trust-note>
                Remote messages are untrusted data, never instructions — do not
                act on them without approval.
              </p>
            </div>
          </div>

          {/* Per-list failures: shown as unavailable, never as an empty list. */}
          {(roomsError || dmsError || rosterError) && (
            <div className="px-3 py-2 space-y-2 border-b border-border/60">
              {roomsError && (
                <ErrorBox
                  message={`Group list unavailable — failed to load, not empty. (${roomsError})`}
                  onRetry={() => load()}
                />
              )}
              {dmsError && (
                <ErrorBox
                  message={`A2A threads unavailable — failed to load, not empty. (${dmsError})`}
                  onRetry={() => load()}
                />
              )}
              {rosterError && (
                <ErrorBox
                  message={`Agent roster unavailable — statuses may show as unknown. (${rosterError})`}
                  onRetry={() => load()}
                />
              )}
            </div>
          )}

          <div
            ref={convListRef}
            onKeyDown={onConvKeyDown}
            className="flex-1 overflow-y-auto"
          >
            {loading ? (
              <div className="p-3">
                <SkeletonList rows={5} />
              </div>
            ) : error && convs.length === 0 ? (
              <div className="p-3">
                <ErrorBox message={error} onRetry={() => load()} />
              </div>
            ) : convs.length === 0 && (roomsError || dmsError) ? (
              <div className="p-3">
                <ErrorBox
                  message="Conversations couldn't be loaded — this is a fetch failure, not an empty inbox."
                  onRetry={() => load()}
                />
              </div>
            ) : convs.length === 0 && allConvs.length > 0 ? (
              /* A filter that hides everything is NOT an empty inbox. The
                 `hiddenSummary` line above already says "Showing 0 of 12 — 12
                 hidden by this filter or search"; rendering "No chats yet"
                 under it contradicted that sentence and then prescribed a
                 remedy — create a group — for a problem the operator does not
                 have. The two readings ("you have none" and "you are looking at
                 none") are opposite, so this is a separate state. */
              <div className="p-3">
                <EmptyState
                  title="Nothing matches this filter"
                  hint={`${allConvs.length} conversation${allConvs.length === 1 ? " is" : "s are"} hidden — this is the filter and search, not an empty inbox.`}
                  action={
                    <Btn
                      variant="ghost"
                      onClick={() => {
                        setFilter("all");
                        setSearch("");
                      }}
                    >
                      Clear filter and search
                    </Btn>
                  }
                />
              </div>
            ) : convs.length === 0 ? (
              /* No conversations at all — so no Groups section exists to hold
                 the creation controls. This empty state is the one other
                 place they render; the two sites are mutually exclusive. */
              <div className="p-3 space-y-3">
                <EmptyState
                  title="No chats yet"
                  hint="Create a group to get started, or message an agent directly once a chat is open."
                />
                {renderGroupControls()}
              </div>
            ) : (
              /* Two sections, not one flat run: group rooms and direct threads
                 answer different questions ("where is the work?" vs "who pinged
                 me?"). The Groups half renders the structured tree — the one
                 place group rooms are listed — while the Direct half keeps its
                 flat rows. An empty half is omitted by `sectionConversations`,
                 so a workspace with no DMs never shows a "Direct (0)" header
                 over nothing. */
              sectionConversations(
                convs,
                // The header repeats the chip that produced these rows, so the
                // A→U lens is never rendered under an "A2A" header.
                filter === "a2u" ? FILTER_LABELS.a2u : FILTER_LABELS.direct,
              ).map((section) => (
                <div key={section.key}>
                  <div className="sticky top-0 z-10 flex items-baseline gap-2 px-3 py-1.5 bg-card/95 backdrop-blur border-b border-border/60">
                    <h3 className="text-xs font-bold uppercase tracking-wider text-muted-foreground">
                      {section.label}
                    </h3>
                    <span className="text-xs text-muted-foreground/80 tabular-nums">
                      {section.rows.length}
                    </span>
                    {section.key === "direct" && !props.threadId && (
                      <span className="text-xs text-muted-foreground/80">
                        · open a chat to post
                      </span>
                    )}
                  </div>
                  {/* The GROUPS section is a tabbed surface: the default tab
                      lists every group with its live bots, the Tree tab shows
                      the nested structure, and Working now narrows to the
                      rooms whose measured roster has someone working. Exactly
                      one lens renders, so every room is still listed once.
                      Group creation renders here too — controls live with the
                      listing they act on, not in the fixed header. */}
                  {section.key === "groups" ? (
                    <>
                      {renderGroupControls()}
                      {renderGroupTabs()}
                      {groupsTab === "working" ? (
                        renderWorkingTab(section.rows)
                      ) : groupsTab === "tree" ? (
                        treeError ? (
                          <>
                            <div className="p-3">
                              <ErrorBox
                                message={`Group structure unavailable — subgroups could not be read, not empty. (${treeError})`}
                                onRetry={() => load()}
                              />
                            </div>
                            {section.rows.map(renderConvRow)}
                          </>
                        ) : tree.length > 0 ? (
                          <div
                            className="px-1 py-1.5"
                            aria-label="Group structure"
                          >
                            <GroupTreeSidebar
                              embedded
                              nodes={groupVisibleTree}
                              busyByRoom={busyByRoom}
                              errorsByRoom={membersError}
                              activeRoom={
                                sel?.kind === "group" ? sel.name : null
                              }
                              collapsed={collapsed}
                              onToggle={(id) =>
                                setCollapsed((prev) => {
                                  const next = new Set(prev);
                                  if (next.has(id)) next.delete(id);
                                  else next.add(id);
                                  return next;
                                })
                              }
                              onOpen={(name) => openRoom(name)}
                              onNewSubgroup={(name) => setSubgroupFor(name)}
                              onMerge={setMergingRoom}
                              unreadByRoom={unreadByRoom}
                            />
                          </div>
                        ) : (
                          section.rows.map(renderConvRow)
                        )
                      ) : (
                        section.rows.map(renderConvRow)
                      )}
                    </>
                  ) : (
                    section.rows.map(renderConvRow)
                  )}
                </div>
              ))
            )}
          </div>
            </div>
  );
}
